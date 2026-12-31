//! Exact row counts (docs/PROJECT.md 26.2), run only on request. A table is counted on the pool;
//! a statement is run again inside a subquery, on a session prepared like the export's (3.3).

mod clock;
mod errors;

#[cfg(test)]
mod tests;

use dbased_commands::CoreSentence;
use std::sync::Arc;

use dbased_commands::{CountOutcome, DatabaseKind, Event, RequestId, RowCount, Value};
use dbased_sql::{Dialect, is_countable, split_statements};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::error_info::error_info;
use super::export::{PendingContext, check_temporary_objects, tab_context};
use crate::browse::TableShape;
use crate::user_sql::execute_typed;
use crate::{
    CoreError, Driver, RowSink, RowSinkMessage, Session, StatementOutcome, StatementStatus, UserSql,
};

const SINK_CAPACITY: usize = 4;

/// One accepted `CountRows` of a statement.
pub(super) struct StatementCount {
    pub(super) statement: UserSql,
    pub(super) kind: DatabaseKind,
    /// `None` when the count was not started from a tab.
    pub(super) context: Option<PendingContext>,
}

pub(super) enum CountJob {
    Table(Arc<TableShape>),
    Statement(StatementCount),
}

/// The only place a statement to count becomes `UserSql`: one query that only reads.
pub(super) fn countable_statement(sql: &str, dialect: Dialect) -> Result<UserSql, CoreError> {
    let statements = split_statements(sql, dialect);
    let Some(first) = statements.first() else {
        return Err(CoreError::EmptyScript);
    };
    if !is_countable(sql, dialect) {
        return Err(CoreError::Unsupported(CoreSentence::NotCountable.english()));
    }
    Ok(UserSql::new(first.text(sql)))
}

/// Runs the count and returns its single terminal event: `RowsCounted` or `RequestFailed`.
pub(super) async fn run_count(
    driver: Arc<dyn Driver>,
    request: RequestId,
    job: CountJob,
    token: CancellationToken,
) -> Event {
    let counted = match job {
        CountJob::Table(shape) => driver.count_table(&shape, &token).await,
        CountJob::Statement(count) => count_statement(driver.as_ref(), count, token).await,
    };
    match outcome_of(counted).await {
        Ok(outcome) => Event::RowsCounted { request, outcome },
        Err(error) => Event::RequestFailed {
            request,
            error: error_info(&error),
        },
    }
}

async fn outcome_of(counted: Result<Option<u64>, CoreError>) -> Result<CountOutcome, CoreError> {
    let Some(rows) = counted? else {
        return Ok(CountOutcome::Cancelled);
    };
    let counted_at = clock::local_now().await?;
    Ok(CountOutcome::Counted(RowCount { rows, counted_at }))
}

/// `None` when the user stopped it.
async fn count_statement(
    driver: &dyn Driver,
    count: StatementCount,
    token: CancellationToken,
) -> Result<Option<u64>, CoreError> {
    let context = tokio::select! {
        context = tab_context(count.context) => context?,
        () = token.cancelled() => return Ok(None),
    };
    check_temporary_objects(&context, count.statement.as_str())?;
    let mut session = driver.open_export_session().await?;
    let counted = match session.adopt_context(&context).await {
        Ok(()) => execute(session.as_mut(), &count.statement, token).await,
        Err(error) => Err(error),
    };
    // @NOTE: a dedicated session is never reused, and callers always close (3.2.4).
    session.close().await;
    counted.map_err(|error| errors::explain(error, count.kind))
}

async fn execute(
    session: &mut dyn Session,
    statement: &UserSql,
    token: CancellationToken,
) -> Result<Option<u64>, CoreError> {
    let (sink, receiver) = RowSink::channel(SINK_CAPACITY);
    // @NOTE: join, never select: the execute future runs to its terminal result (3.2).
    let (executed, rows) = tokio::join!(
        execute_typed(session, UserSql::counting(statement), sink, token),
        first_value(receiver),
    );
    counted_from(executed?, rows)
}

async fn first_value(mut receiver: mpsc::Receiver<RowSinkMessage>) -> Option<u64> {
    let mut counted = None;
    while let Some(message) = receiver.recv().await {
        if let RowSinkMessage::Row(values) = message
            && let Some(Value::Int(rows)) = values.first()
        {
            counted = u64::try_from(*rows).ok();
        }
    }
    counted
}

fn counted_from(outcome: StatementOutcome, rows: Option<u64>) -> Result<Option<u64>, CoreError> {
    match outcome.status {
        StatementStatus::Cancelled => Ok(None),
        StatementStatus::Completed => rows
            .map(Some)
            .ok_or_else(|| CoreError::Protocol("the count returned no number".into())),
        StatementStatus::Failed => Err(match outcome.server_error {
            Some(info) => CoreError::Database(info),
            None => CoreError::Protocol("the statement failed without an error".into()),
        }),
        StatementStatus::Truncated | StatementStatus::MoreRows => Err(CoreError::Internal(
            "a count session applied a result cap".into(),
        )),
    }
}
