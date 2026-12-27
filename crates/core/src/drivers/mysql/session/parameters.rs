//! A statement with values, run as `SET`, `PREPARE` and `EXECUTE` (docs/PROJECT.md 29.2). Only
//! the `SET` is binary, so the rows arrive as they do without values.

use secrecy::ExposeSecret as _;
use sqlx::mysql::MySqlArguments;
use sqlx::query::Query;
use sqlx::{AssertSqlSafe, MySql, MySqlConnection};
use tokio::time::{sleep_until, timeout};
use tokio_util::sync::CancellationToken;

use super::super::errors::{database_error_info, error_number, is_interruption, map_sqlx_error};
use super::RunReport;
use crate::CancelReason;
use crate::bound_sql::{BoundSql, BoundValue};
use crate::drivers::session_support::{CancelContext, CancelState};

// @NOTE: the server parses a list of assignments by recursion: some 21,000 overrun its default
// thread stack, and smaller servers have a smaller one.
const VALUES_PER_SET: usize = 1_000;
const PREPARE: &str = "PREPARE dbased_statement FROM @dbased_sql";
const DEALLOCATE: &str = "DEALLOCATE PREPARE dbased_statement";
/// `DEALLOCATE` of a statement that was never prepared.
const UNKNOWN_STATEMENT: u16 = 1243;

/// Leaves the statement prepared with its values set. What stopped it is in `report`.
pub(super) async fn prepare(
    connection: &mut MySqlConnection,
    bound: &BoundSql,
    token: &CancellationToken,
    cancel: &mut CancelState,
    cancellation: &CancelContext<'_>,
    report: &mut RunReport,
) {
    for (start, values) in value_chunks(bound) {
        let text = (start == 0).then_some(bound.sql.as_str());
        let setting = set_values(text, start, values).execute(&mut *connection);
        let set = stoppable(setting, token, cancel, cancellation).await;
        if !record(set, report) || cancel.reason.is_some() {
            return;
        }
    }
    let preparing = sqlx::raw_sql(PREPARE).execute(&mut *connection);
    let prepared = stoppable(preparing, token, cancel, cancellation).await;
    record(prepared, report);
}

/// The values of one `SET`, with the index of the first; there is always one, for the text.
fn value_chunks(bound: &BoundSql) -> impl Iterator<Item = (usize, &[BoundValue])> {
    let empty: (usize, &[BoundValue]) = (0, &[]);
    let chunks = bound.values.chunks(VALUES_PER_SET).enumerate();
    let without = bound.values.is_empty().then_some(empty);
    chunks
        .map(|(index, values)| (index * VALUES_PER_SET, values))
        .chain(without)
}

/// `SET @dbased_sql = ?, @dbased_1 = ?, ...`, which binds the text too.
fn set_values<'q>(
    sql: Option<&'q str>,
    start: usize,
    values: &'q [BoundValue],
) -> Query<'q, MySql, MySqlArguments> {
    let mut assignments: Vec<String> = Vec::with_capacity(values.len() + 1);
    assignments.extend(sql.map(|_| "@dbased_sql = ?".to_owned()));
    for (offset, value) in values.iter().enumerate() {
        let placed = match value {
            // @NOTE: the sizes are validated integers, the only thing written into the text.
            BoundValue::Decimal {
                precision, scale, ..
            } => format!("CAST(? AS DECIMAL({precision},{scale}))"),
            _ => "?".to_owned(),
        };
        assignments.push(format!("{} = {placed}", variable(start + offset)));
    }
    let text = format!("SET {}", assignments.join(", "));
    let mut query = sqlx::query(AssertSqlSafe(text)).persistent(false);
    if let Some(sql) = sql {
        query = query.bind(sql);
    }
    for value in values {
        query = match value {
            BoundValue::Null => query.bind(None::<String>),
            BoundValue::Text(text) | BoundValue::Decimal { text, .. } => {
                query.bind(text.expose_secret())
            }
            BoundValue::Integer(number) => query.bind(*number),
            BoundValue::Unsigned(number) => query.bind(*number),
            BoundValue::Float(number) => query.bind(*number),
        };
    }
    query
}

fn variable(index: usize) -> String {
    format!("@dbased_{}", index + 1)
}

pub(super) fn execute_text(bound: &BoundSql) -> AssertSqlSafe<String> {
    let variables: Vec<String> = (0..bound.values.len()).map(variable).collect();
    let mut text = String::from("EXECUTE dbased_statement");
    if !variables.is_empty() {
        text.push_str(" USING ");
        text.push_str(&variables.join(", "));
    }
    AssertSqlSafe(text)
}

/// Runs one step to its end, sending the cancel when the token asks for it.
async fn stoppable<T>(
    running: impl Future<Output = Result<T, sqlx::Error>>,
    token: &CancellationToken,
    cancel: &mut CancelState,
    cancellation: &CancelContext<'_>,
) -> Option<Result<T, sqlx::Error>> {
    tokio::pin!(running);
    loop {
        let Some(deadline) = cancel.drain_deadline else {
            tokio::select! {
                biased;
                () = token.cancelled() => {
                    cancel.request(cancellation, CancelReason::User).await;
                }
                done = &mut running => return Some(done),
            }
            // @NOTE: a cancel that could not be sent starts no drain either.
            if cancel.drain_deadline.is_none() {
                return Some(running.await);
            }
            continue;
        };
        tokio::select! {
            done = &mut running => return Some(done),
            () = sleep_until(deadline) => return None,
            () = sleep_until(cancel.next_resend) => cancel.resend(cancellation).await,
        }
    }
}

/// Whether the step worked. `None` is a step that did not end after its cancel.
fn record<T>(done: Option<Result<T, sqlx::Error>>, report: &mut RunReport) -> bool {
    match done {
        Some(Ok(_)) => return true,
        Some(Err(sqlx::Error::Database(error))) => {
            report.server_error = Some(database_error_info(error.as_ref()));
            report.server_error_number = error_number(error.as_ref());
        }
        Some(Err(error)) => report.fatal = Some(map_sqlx_error(error)),
        None => report.drain_timed_out = true,
    }
    false
}

/// Empties the variables, which held the values, and drops the prepared statement. A session
/// that is going to be closed loses both anyway; one that cannot be cleared is closed.
pub(super) async fn clear(
    context: &super::RunContext<'_>,
    connection: &mut MySqlConnection,
    bound: &BoundSql,
    report: &mut RunReport,
) {
    if report.fatal.is_some() || report.drain_timed_out || report.describe_timed_out {
        return;
    }
    let variables: Vec<String> = (0..bound.values.len()).map(variable).collect();
    let mut emptying = vec!["SET @dbased_sql = NULL".to_owned()];
    emptying.extend(variables.chunks(VALUES_PER_SET).map(|chunk| {
        let emptied: Vec<String> = chunk.iter().map(|name| format!("{name} = NULL")).collect();
        format!("SET {}", emptied.join(", "))
    }));
    emptying.push(DEALLOCATE.to_owned());
    let clearing = async {
        // @NOTE: the describe of an empty result leaves the statement in the driver's cache.
        sqlx::Connection::clear_cached_statements(connection).await?;
        for statement in &emptying {
            run_cleanup(connection, statement).await?;
        }
        Ok::<_, sqlx::Error>(())
    };
    match timeout(context.settings.health_check_timeout, clearing).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => report.fatal = Some(map_sqlx_error(error)),
        Err(_) => report.drain_timed_out = true,
    }
}

/// One statement of the cleanup, again if a late cancel took it.
async fn run_cleanup(connection: &mut MySqlConnection, sql: &str) -> Result<(), sqlx::Error> {
    let mut retried = false;
    loop {
        let sent = sqlx::raw_sql(AssertSqlSafe(sql.to_owned()))
            .execute(&mut *connection)
            .await;
        let Err(sqlx::Error::Database(error)) = sent else {
            return sent.map(drop);
        };
        let number = error_number(error.as_ref());
        if number == Some(UNKNOWN_STATEMENT) {
            return Ok(());
        }
        if retried || !is_interruption(number) {
            return Err(sqlx::Error::Database(error));
        }
        retried = true;
    }
}
