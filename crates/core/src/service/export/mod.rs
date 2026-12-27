//! Export (docs/PROJECT.md 3.3, 25.2): a fresh run of one statement on its own dedicated session,
//! streamed to disk without ever holding the result. Rows go in small batches to a
//! blocking task that encodes them into a temporary file next to the target; the file only
//! takes the target's name once the statement completed, so a failed or cancelled export never
//! leaves a partial file behind.

mod encode;
mod streamer;
mod writer;

#[cfg(test)]
mod encoder_tests;
#[cfg(test)]
mod write_failure_tests;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_channel::Sender;
use dbased_commands::{
    DatabaseKind, Event, ExportFormat, ExportNote, ExportStatus, Parameters, RequestId,
};
use dbased_sql::{Dialect, is_clearly_read_only, split_statements};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use self::encode::{SqlForms, check_format};
use self::streamer::{Counts, Streamer, TableLookup};
use self::writer::FileWriter;
use super::error_info::error_info;
use crate::user_sql::execute_typed;
use crate::{
    CoreError, Driver, RowSink, SessionContext, StatementOutcome, StatementStatus, UserSql,
};

const SINK_CAPACITY: usize = 1_024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// The answer of the tab the export was started from.
pub(super) type PendingContext = oneshot::Receiver<Result<SessionContext, CoreError>>;

/// One accepted `Export` request.
pub(super) struct ExportJob {
    pub(super) request: RequestId,
    pub(super) sql: String,
    pub(super) path: PathBuf,
    pub(super) format: ExportFormat,
    pub(super) kind: DatabaseKind,
    pub(super) dialect: Dialect,
    pub(super) parameters: Parameters,
    /// `None` when the export was not started from a tab.
    pub(super) context: Option<PendingContext>,
    /// Cancelled by `CancelExport`, a disconnect or shutdown.
    pub(super) token: CancellationToken,
    pub(super) events: Sender<Event>,
}

impl ExportJob {
    fn forms(&self, driver: &dyn Driver) -> SqlForms {
        SqlForms {
            kind: self.kind,
            dialect: driver.edit_dialect(),
        }
    }
}

/// Runs the export and returns its single terminal event: `ExportFinished` or `RequestFailed`.
pub(super) async fn run_export(driver: Arc<dyn Driver>, mut job: ExportJob) -> Event {
    let request = job.request;
    let pending = job.context.take();
    match export(&driver, &job, pending).await {
        Ok(finished) => Event::ExportFinished {
            request,
            status: finished.status,
            rows_written: finished.rows_written,
            bytes_written: finished.bytes_written,
            notes: finished.notes,
        },
        Err(error) => Event::RequestFailed {
            request,
            error: error_info(&error),
        },
    }
}

struct Finished {
    status: ExportStatus,
    rows_written: u64,
    bytes_written: u64,
    notes: Vec<ExportNote>,
}

async fn export(
    driver: &Arc<dyn Driver>,
    job: &ExportJob,
    pending: Option<PendingContext>,
) -> Result<Finished, CoreError> {
    let statement = single_statement(&job.sql, job.dialect)?;
    let statement = UserSql::for_run(statement.as_str(), job.dialect, &job.parameters)?;
    let context = tokio::select! {
        context = tab_context(pending) => context?,
        () = job.token.cancelled() => return Ok(Finished::cancelled_before_start()),
    };
    check_temporary_objects(&context, statement.as_str())?;
    let forms = job.forms(driver.as_ref());
    check_format(&job.format, forms)?;
    let temporary = temporary_path(&job.path, job.request)?;

    // @NOTE: the file is created before the query starts, so a bad path fails fast.
    let file = blocking(storage_context("create", {
        let temporary = temporary.clone();
        move || std::fs::File::create(temporary)
    }))
    .await?;
    let _unwind_guard = RemoveOnPanic(temporary.clone());

    let result = match FileWriter::start(file, &job.format, forms) {
        Ok(writer) => stream_to_file(driver, job, &context, statement, writer).await,
        Err(error) => Err(error),
    };
    let finished = match result.and_then(finished_from) {
        Ok(finished) => finished,
        Err(error) => {
            remove_file(&temporary).await;
            return Err(error);
        }
    };
    if finished.status == ExportStatus::Cancelled {
        remove_file(&temporary).await;
        return Ok(finished);
    }
    let renamed = blocking(storage_context("finalize", {
        let (temporary, target) = (temporary.clone(), job.path.clone());
        move || std::fs::rename(temporary, target)
    }))
    .await;
    if let Err(error) = renamed {
        remove_file(&temporary).await;
        return Err(error);
    }
    Ok(finished)
}

impl Finished {
    fn cancelled_before_start() -> Self {
        Self {
            status: ExportStatus::Cancelled,
            rows_written: 0,
            bytes_written: 0,
            notes: Vec::new(),
        }
    }
}

fn finished_from((status, counts): (ExportStatus, Counts)) -> Result<Finished, CoreError> {
    if status == ExportStatus::Completed && !counts.has_columns {
        return Err(CoreError::Unsupported("the statement returns no rows"));
    }
    Ok(Finished {
        status,
        rows_written: counts.rows,
        bytes_written: counts.bytes,
        notes: counts.notes,
    })
}

pub(super) async fn tab_context(
    pending: Option<PendingContext>,
) -> Result<SessionContext, CoreError> {
    let Some(pending) = pending else {
        return Ok(SessionContext::default());
    };
    pending.await.map_err(|_| CoreError::UnknownTab)?
}

/// A temporary table is invisible to the export's session, where its name may even belong to a
/// permanent one, so a statement that names it is refused.
// @NOTE: by name only, so a string that happens to spell it is refused too.
pub(super) fn check_temporary_objects(
    context: &SessionContext,
    sql: &str,
) -> Result<(), CoreError> {
    let sql = sql.to_lowercase();
    let is_name_character = |character: char| character.is_alphanumeric() || character == '_';
    let named = context.temporary_objects.iter().any(|object| {
        let object = object.to_lowercase();
        sql.match_indices(&object).any(|(start, _)| {
            let before = sql.get(..start).and_then(|text| text.chars().next_back());
            let after = sql
                .get(start + object.len()..)
                .and_then(|text| text.chars().next());
            // @NOTE: a schema in front names another table, unless it is a temporary schema.
            let elsewhere = sql
                .get(..start)
                .and_then(|text| text.strip_suffix('.'))
                .is_some_and(|qualifier| {
                    !qualifier
                        .trim_end_matches(char::is_numeric)
                        .trim_end_matches('_')
                        .ends_with("temp")
                });
            !elsewhere
                && !before.is_some_and(is_name_character)
                && !after.is_some_and(is_name_character)
        })
    });
    if named {
        return Err(CoreError::Unsupported(
            "the statement reads a temporary table, which only the tab's own session can see",
        ));
    }
    Ok(())
}

/// Removes the partial file when the export unwinds; the other paths remove or rename it
/// themselves.
struct RemoveOnPanic(PathBuf);

impl Drop for RemoveOnPanic {
    fn drop(&mut self) {
        if std::thread::panicking() {
            // @NOTE: blocking on purpose: nothing can be awaited while unwinding.
            std::fs::remove_file(&self.0).ok();
        }
    }
}

/// The only place a user-typed export statement becomes `UserSql`: exactly one statement.
fn single_statement(sql: &str, dialect: Dialect) -> Result<UserSql, CoreError> {
    let statements = split_statements(sql, dialect);
    let mut spans = statements.iter().map(|statement| statement.span);
    let (Some(span), None) = (spans.next(), spans.next()) else {
        return Err(if statements.is_empty() {
            CoreError::EmptyScript
        } else {
            CoreError::Unsupported("an export runs exactly one statement")
        });
    };
    let text = sql
        .get(span.start..span.end)
        .ok_or_else(|| CoreError::Internal("the statement is outside the script".into()))?;
    Ok(UserSql::new(text))
}

fn temporary_path(target: &Path, request: RequestId) -> Result<PathBuf, CoreError> {
    let name = target
        .file_name()
        .ok_or_else(|| CoreError::Configuration("the export path has no file name".into()))?;
    let mut temporary_name = std::ffi::OsString::from(".");
    temporary_name.push(name);
    temporary_name.push(format!(".{}.part", request.0));
    Ok(target.with_file_name(temporary_name))
}

async fn stream_to_file(
    driver: &Arc<dyn Driver>,
    job: &ExportJob,
    context: &SessionContext,
    statement: UserSql,
    writer: FileWriter,
) -> Result<(ExportStatus, Counts), CoreError> {
    let mut session = match driver.open_export_session().await {
        Ok(session) => session,
        Err(error) => {
            writer.abandon().await;
            return Err(error);
        }
    };
    if let Err(error) = session.adopt_context(context).await {
        session.close().await;
        writer.abandon().await;
        return Err(error);
    }
    // @NOTE: a write failure cancels the statement through this child; the user's token stays
    // the only thing that means "cancelled by the user".
    let stop = job.token.child_token();
    let (sink, mut receiver) = RowSink::channel(SINK_CAPACITY);
    // @NOTE: a write failure must not undo what a writing statement did, so only a plain read
    // is cancelled for it; anything else is read to its end while its rows are discarded.
    let cancellable = is_clearly_read_only(statement.as_str(), job.dialect);
    let on_write_failure = cancellable.then(|| stop.clone());
    let lookup = TableLookup {
        statement: Arc::from(statement.as_str()),
        forms: job.forms(driver.as_ref()),
        driver: Arc::downgrade(driver),
    };
    let mut streamer = Streamer::new(job.request, job.events.clone(), writer, on_write_failure)
        .looking_up_the_table(&job.format, lookup);
    // @NOTE: join, never select: the execute future runs to its terminal result (3.2).
    let (executed, ()) = tokio::join!(
        execute_typed(session.as_mut(), statement, sink, stop),
        streamer.run(&mut receiver),
    );
    // @NOTE: a dedicated session is never reused, and callers always close (3.2.4).
    session.close().await;

    let completed = executed.as_ref().is_ok_and(|outcome| {
        outcome.status == StatementStatus::Completed && !outcome.extra_statements_discarded
    });
    let streamed = streamer.finish(completed).await;
    let status = export_status(executed?)?;
    Ok((status, streamed?))
}

fn export_status(outcome: StatementOutcome) -> Result<ExportStatus, CoreError> {
    if outcome.extra_statements_discarded {
        return Err(CoreError::Internal(
            "an export statement carried more than one statement".into(),
        ));
    }
    match outcome.status {
        StatementStatus::Completed => Ok(ExportStatus::Completed),
        StatementStatus::Cancelled => Ok(ExportStatus::Cancelled),
        StatementStatus::Failed => Err(match outcome.server_error {
            Some(info) => CoreError::Database(info),
            None => CoreError::Protocol("the statement failed without an error".into()),
        }),
        StatementStatus::Truncated | StatementStatus::MoreRows => Err(CoreError::Internal(
            "an export session applied a result cap".into(),
        )),
    }
}

fn storage_context<T: Send + 'static>(
    action: &'static str,
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> impl FnOnce() -> Result<T, CoreError> + Send + 'static {
    move || {
        work().map_err(|error| {
            CoreError::Storage(format!("could not {action} the export file: {error}"))
        })
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, CoreError> + Send + 'static,
) -> Result<T, CoreError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| CoreError::Internal(format!("blocking task failed: {error}")))?
}

/// Best effort: the partial file is garbage either way.
async fn remove_file(path: &Path) {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || std::fs::remove_file(path))
        .await
        .ok();
}
