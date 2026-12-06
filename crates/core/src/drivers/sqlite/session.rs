use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::StreamExt as _;
use sqlx::sqlite::SqliteRow;
use sqlx::{
    Connection as _, Either, Executor as _, SqlSafeStr as _, SqliteConnection, Statement as _,
};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use super::SqliteConfig;
use super::errors::{database_error_info, map_sqlx_error, needs_health_check};
use super::sql::{Refusal, assert_user_sql, refusal, reports_rows_affected};
use super::values::{column_metadata, convert_row};
use crate::{
    CancelHandle, Canceller, CloseReason, CoreError, DatabaseErrorInfo, RowSink, RowSinkMessage,
    Session, SessionHealth, SessionId, StatementOutcome, StatementStatus, UserSql,
};

/// Bound for messages that must not block forever once the caller stopped listening.
const FINAL_SEND_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub(super) struct SessionSettings {
    health_check_timeout: Duration,
}

impl SessionSettings {
    /// The same settings without result caps, for exports (docs/PROJECT.md 3.3).
    pub(super) fn unlimited(&self) -> Self {
        self.clone()
    }

    pub(super) fn from_config(config: &SqliteConfig) -> Self {
        Self {
            health_check_timeout: config.health_check_timeout,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lifecycle {
    Open,
    /// An operation is in flight. If a future is dropped mid-operation the state stays `Busy`,
    /// which the next call reads as "protocol state unknown" and closes the session.
    Busy,
    Closed(CloseReason),
}

struct NoCanceller;

#[async_trait]
impl Canceller for NoCanceller {
    async fn cancel_backend(&self, _session: SessionId) -> Result<(), CoreError> {
        Err(CoreError::NotImplemented("cancelling a SQLite statement"))
    }
}

pub(super) struct SqliteSession {
    id: SessionId,
    connection: Option<SqliteConnection>,
    lifecycle: Lifecycle,
    cancel_handle: CancelHandle,
    settings: SessionSettings,
}

impl SqliteSession {
    pub(super) async fn open(
        id: SessionId,
        connection: SqliteConnection,
        settings: SessionSettings,
    ) -> Result<Self, CoreError> {
        Ok(Self {
            id,
            connection: Some(connection),
            lifecycle: Lifecycle::Open,
            cancel_handle: CancelHandle::new(id, Arc::new(NoCanceller)),
            settings,
        })
    }

    async fn release_connection(&mut self, reason: CloseReason) {
        if matches!(self.lifecycle, Lifecycle::Open | Lifecycle::Busy) {
            self.lifecycle = Lifecycle::Closed(reason);
        }
        let Some(connection) = self.connection.take() else {
            return;
        };
        self.cancel_handle.mark_released().await;
        timeout(self.settings.health_check_timeout, connection.close())
            .await
            .ok();
    }

    async fn ensure_open(&mut self) -> Result<(), CoreError> {
        if self.lifecycle == Lifecycle::Busy {
            self.lifecycle = Lifecycle::Closed(CloseReason::FutureDropped);
        }
        match self.lifecycle {
            Lifecycle::Open if self.connection.is_some() => Ok(()),
            Lifecycle::Open | Lifecycle::Busy => {
                Err(CoreError::SessionClosed(CloseReason::ConnectionError))
            }
            Lifecycle::Closed(reason) => {
                self.release_connection(reason).await;
                Err(CoreError::SessionClosed(reason))
            }
        }
    }

    /// Ends an operation that finished without closing the session.
    fn finish_operation(&mut self) {
        if self.lifecycle == Lifecycle::Busy {
            self.lifecycle = Lifecycle::Open;
        }
    }

    async fn probe(&mut self) -> SessionHealth {
        let Some(connection) = self.connection.as_mut() else {
            return SessionHealth::Closed(CloseReason::ConnectionError);
        };
        let probe = sqlx::raw_sql("SELECT 1").execute(connection);
        match timeout(self.settings.health_check_timeout, probe).await {
            Ok(Ok(_)) => SessionHealth::Healthy,
            Ok(Err(_)) | Err(_) => {
                self.release_connection(CloseReason::HealthCheckFailed)
                    .await;
                SessionHealth::Closed(CloseReason::HealthCheckFailed)
            }
        }
    }
}

#[async_trait]
impl Session for SqliteSession {
    fn session_id(&self) -> SessionId {
        self.id
    }

    fn cancel_handle(&self) -> CancelHandle {
        self.cancel_handle.clone()
    }

    async fn execute(
        &mut self,
        sql: UserSql,
        sink: RowSink,
        token: CancellationToken,
    ) -> Result<StatementOutcome, CoreError> {
        self.ensure_open().await?;
        if token.is_cancelled() {
            // @NOTE: a cancel that fired before the first poll would otherwise be lost.
            let report = RunReport {
                cancelled: true,
                ..RunReport::default()
            };
            return Ok(finish_without_running(&sink, report).await);
        }
        if let Some(refusal) = refusal(sql.as_str()) {
            return Ok(finish_without_running(&sink, RunReport::refused(refusal)).await);
        }
        self.lifecycle = Lifecycle::Busy;
        let Some(connection) = self.connection.as_mut() else {
            self.lifecycle = Lifecycle::Closed(CloseReason::ConnectionError);
            return Err(CoreError::SessionClosed(CloseReason::ConnectionError));
        };
        let mut report = run_statement(connection, &sql, &sink).await;

        if let Some(error) = report.fatal.take() {
            self.release_connection(CloseReason::ConnectionError).await;
            report.session_failed = true;
            let outcome = report.into_outcome(SessionHealth::Closed(CloseReason::ConnectionError));
            send_best_effort(&sink, RowSinkMessage::Outcome(outcome)).await;
            return Err(error);
        }
        let health = if report.server_error.as_ref().is_some_and(needs_health_check) {
            self.probe().await
        } else {
            SessionHealth::Healthy
        };
        self.finish_operation();
        let outcome = report.into_outcome(health);
        send_best_effort(&sink, RowSinkMessage::Outcome(outcome.clone())).await;
        Ok(outcome)
    }

    async fn health_check(&mut self) -> Result<SessionHealth, CoreError> {
        if self.lifecycle == Lifecycle::Busy {
            self.lifecycle = Lifecycle::Closed(CloseReason::FutureDropped);
        }
        if let Lifecycle::Closed(reason) = self.lifecycle {
            self.release_connection(reason).await;
            return Ok(SessionHealth::Closed(reason));
        }
        self.lifecycle = Lifecycle::Busy;
        let health = self.probe().await;
        self.finish_operation();
        Ok(health)
    }

    async fn close(mut self: Box<Self>) {
        self.release_connection(CloseReason::ClosedByCaller).await;
    }
}

#[derive(Default)]
struct RunReport {
    rows_received: u64,
    rows_affected: Option<u64>,
    cancelled: bool,
    server_error: Option<DatabaseErrorInfo>,
    extra_statements: bool,
    /// A failure of the session itself (not a database error); the session must close.
    fatal: Option<CoreError>,
    session_failed: bool,
}

impl RunReport {
    fn refused(refusal: Refusal) -> Self {
        Self {
            server_error: Some(DatabaseErrorInfo {
                sqlstate: String::new(),
                message: refusal.message().to_owned(),
                detail: None,
                hint: None,
                position: None,
            }),
            // @NOTE: reaching the driver with a script is a splitter bug the Core reports.
            extra_statements: refusal == Refusal::SeveralStatements,
            ..Self::default()
        }
    }

    fn into_outcome(self, session: SessionHealth) -> StatementOutcome {
        let status = if self.cancelled {
            StatementStatus::Cancelled
        } else if self.server_error.is_some() || self.session_failed {
            StatementStatus::Failed
        } else {
            StatementStatus::Completed
        };
        StatementOutcome {
            status,
            rows_received: self.rows_received,
            rows_affected: self.rows_affected,
            partial: status == StatementStatus::Cancelled,
            server_error: self.server_error,
            cancel_error: None,
            extra_statements_discarded: self.extra_statements,
            transaction_rolled_back: false,
            session,
        }
    }
}

/// Sends the two messages every execution owes the sink when nothing reached the database.
async fn finish_without_running(sink: &RowSink, report: RunReport) -> StatementOutcome {
    let outcome = report.into_outcome(SessionHealth::Healthy);
    send_best_effort(sink, RowSinkMessage::Columns(Vec::new())).await;
    send_best_effort(sink, RowSinkMessage::Outcome(outcome.clone())).await;
    outcome
}

/// Delivers a message unless the consumer is gone or stuck; the caller never blocks forever.
async fn send_best_effort(sink: &RowSink, message: RowSinkMessage) -> bool {
    matches!(
        timeout(FINAL_SEND_TIMEOUT, sink.send(message)).await,
        Ok(Ok(()))
    )
}

async fn run_statement(
    connection: &mut SqliteConnection,
    sql: &UserSql,
    sink: &RowSink,
) -> RunReport {
    let mut report = RunReport::default();
    // @NOTE: preparing runs nothing, so headers always precede execution (12.8).
    let prepared = (&mut *connection)
        .prepare(assert_user_sql(sql).into_sql_str())
        .await;
    let columns = match prepared {
        Ok(statement) => column_metadata(statement.columns()),
        Err(error) => {
            record_error(&mut report, error);
            send_best_effort(sink, RowSinkMessage::Columns(Vec::new())).await;
            return report;
        }
    };
    let returns_rows = !columns.is_empty();
    if sink.send(RowSinkMessage::Columns(columns)).await.is_err() {
        // Nothing has run yet and nobody is listening.
        report.cancelled = true;
        return report;
    }
    stream_rows(connection, sql, sink, &mut report).await;
    if returns_rows || report.server_error.is_some() || !reports_rows_affected(sql.as_str()) {
        report.rows_affected = None;
    }
    report
}

async fn stream_rows(
    connection: &mut SqliteConnection,
    sql: &UserSql,
    sink: &RowSink,
    report: &mut RunReport,
) {
    let mut stream = sqlx::raw_sql(assert_user_sql(sql)).fetch_many(connection);
    let mut results_seen = 0u32;
    while let Some(item) = stream.next().await {
        match item {
            Err(error) => record_error(report, error),
            Ok(Either::Left(result)) => {
                results_seen += 1;
                if results_seen == 1 {
                    report.rows_affected = Some(result.rows_affected());
                } else {
                    report.extra_statements = true;
                }
            }
            Ok(Either::Right(row)) => {
                if results_seen > 0 {
                    report.extra_statements = true;
                    continue;
                }
                forward_row(&row, sink, report).await;
            }
        }
    }
}

async fn forward_row(row: &SqliteRow, sink: &RowSink, report: &mut RunReport) {
    if report.cancelled || report.fatal.is_some() {
        return;
    }
    let values = match convert_row(row) {
        Ok(values) => values,
        Err(error) => {
            report.fatal = Some(error);
            return;
        }
    };
    if sink.send(RowSinkMessage::Row(values)).await.is_err() {
        report.cancelled = true;
        return;
    }
    report.rows_received += 1;
}

fn record_error(report: &mut RunReport, error: sqlx::Error) {
    match error {
        sqlx::Error::Database(error) => {
            let info = database_error_info(error.as_ref());
            report.server_error.get_or_insert(info);
        }
        other => report.fatal = Some(map_sqlx_error(other)),
    }
}
