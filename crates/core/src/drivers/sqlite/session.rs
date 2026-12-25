use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use dbased_commands::ColumnMeta;
use dbased_sql::{Dialect, is_clearly_read_only};
use futures_util::StreamExt as _;
use sqlx::sqlite::SqliteRow;
use sqlx::{
    Connection as _, Either, Executor as _, SqlSafeStr as _, SqliteConnection, Statement as _,
};
use tokio::time::{Instant, sleep_until, timeout};
use tokio_util::sync::CancellationToken;

use super::SqliteConfig;
use super::errors::{database_error_info, is_interruption, map_sqlx_error, needs_health_check};
use super::interrupt::Interrupt;
use super::sql::{Refusal, assert_user_sql, leading_keyword, refusal, reports_rows_affected};
use super::transaction::{
    TransactionState, can_change_state, probe_transaction_state, rolled_back_implicitly,
};
use super::values::{column_metadata, convert_row, estimated_size};
use crate::{
    CancelHandle, CancelOutcome, CancelReason, CloseReason, CoreError, DatabaseErrorInfo, RowSink,
    RowSinkMessage, Session, SessionHealth, SessionId, SessionLimits, StatementOutcome,
    StatementStatus, UserSql,
};

/// Bound for messages that must not block forever once the caller stopped listening.
const FINAL_SEND_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub(super) struct SessionSettings {
    limits: SessionLimits,
    drain_timeout: Duration,
    health_check_timeout: Duration,
}

impl SessionSettings {
    /// The same settings without result caps, for exports (docs/PROJECT.md 3.3).
    pub(super) fn unlimited(&self) -> Self {
        Self {
            limits: SessionLimits {
                max_rows: u64::MAX,
                max_bytes: usize::MAX,
            },
            ..self.clone()
        }
    }

    pub(super) fn limits(&self) -> SessionLimits {
        self.limits
    }

    pub(super) fn from_config(config: &SqliteConfig) -> Self {
        Self {
            limits: config.limits,
            drain_timeout: config.drain_timeout,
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

pub(super) struct SqliteSession {
    id: SessionId,
    connection: Option<SqliteConnection>,
    lifecycle: Lifecycle,
    interrupt: Interrupt,
    cancel_handle: CancelHandle,
    transaction: TransactionState,
    settings: SessionSettings,
}

impl SqliteSession {
    pub(super) async fn open(
        id: SessionId,
        mut connection: SqliteConnection,
        settings: SessionSettings,
    ) -> Result<Self, CoreError> {
        let interrupt = Interrupt::default();
        interrupt
            .install(&mut connection)
            .await
            .map_err(map_sqlx_error)?;
        Ok(Self {
            id,
            connection: Some(connection),
            lifecycle: Lifecycle::Open,
            cancel_handle: CancelHandle::new(id, Arc::new(interrupt.clone())),
            interrupt,
            transaction: TransactionState::Idle,
            settings,
        })
    }

    /// Drops the connection once the session is no longer usable.
    async fn release_connection(&mut self, reason: CloseReason) {
        if matches!(self.lifecycle, Lifecycle::Open | Lifecycle::Busy) {
            self.lifecycle = Lifecycle::Closed(reason);
        }
        let Some(connection) = self.connection.take() else {
            return;
        };
        self.cancel_handle.mark_released().await;
        // @NOTE: left raised, so an abandoned statement stops and its thread can exit.
        self.interrupt.raise();
        if reason == CloseReason::DrainTimeout {
            // @NOTE: the worker is stuck where the flag is not read; waiting for it would stall us
            // too.
            connection.close_hard().await.ok();
            return;
        }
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

    /// Asks SQLite whether a transaction is open; a failing connection is released.
    async fn refresh_transaction_state(&mut self) -> Option<CloseReason> {
        self.interrupt.clear();
        let connection = self.connection.as_mut()?;
        let limit = self.settings.health_check_timeout;
        match probe_transaction_state(connection, limit).await {
            Ok(state) => {
                self.transaction = state;
                None
            }
            Err(()) => {
                self.release_connection(CloseReason::HealthCheckFailed)
                    .await;
                Some(CloseReason::HealthCheckFailed)
            }
        }
    }

    async fn probe(&mut self) -> SessionHealth {
        self.interrupt.clear();
        let Some(connection) = self.connection.as_mut() else {
            return SessionHealth::Closed(CloseReason::ConnectionError);
        };
        let health = probe_connection(connection, self.settings.health_check_timeout).await;
        if let SessionHealth::Closed(reason) = health {
            self.release_connection(reason).await;
        }
        health
    }
}

// @NOTE: a session dropped without `close()` must not leave its worker thread spinning.
impl Drop for SqliteSession {
    fn drop(&mut self) {
        self.interrupt.raise();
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
        // @NOTE: clear first, then look at the token, so a cancel is never lost in between.
        self.interrupt.clear();
        if token.is_cancelled() {
            let report = RunReport {
                cancel: Some(CancelReason::User),
                ..RunReport::default()
            };
            return Ok(finish_without_running(&sink, report).await);
        }
        if let Some(refusal) = refusal(sql.as_str()) {
            return Ok(finish_without_running(&sink, RunReport::refused(refusal)).await);
        }
        self.lifecycle = Lifecycle::Busy;
        let before = self.transaction;
        let Some(connection) = self.connection.as_mut() else {
            self.lifecycle = Lifecycle::Closed(CloseReason::ConnectionError);
            return Err(CoreError::SessionClosed(CloseReason::ConnectionError));
        };
        let context = RunContext {
            cancel_handle: &self.cancel_handle,
            stops_may_discard_work: before.protects_user_work()
                || !is_clearly_read_only(sql.as_str(), Dialect::Sqlite),
            settings: &self.settings,
            token: &token,
        };
        let mut report = run_statement(&context, connection, &sql, &sink).await;

        if let Some(error) = report.fatal.take() {
            self.release_connection(CloseReason::ConnectionError).await;
            report.session_failed = true;
            let outcome = report.into_outcome(SessionHealth::Closed(CloseReason::ConnectionError));
            send_best_effort(&sink, RowSinkMessage::Outcome(outcome)).await;
            return Err(error);
        }
        let mut health = if report.drain_timed_out {
            self.release_connection(CloseReason::DrainTimeout).await;
            SessionHealth::Closed(CloseReason::DrainTimeout)
        } else if report.cancel_sent || report.server_error.as_ref().is_some_and(needs_health_check)
        {
            self.probe().await
        } else {
            SessionHealth::Healthy
        };
        if !matches!(health, SessionHealth::Closed(_)) {
            let keyword = leading_keyword(sql.as_str());
            // @NOTE: any statement that did not complete may have rolled the transaction back.
            let may_have_changed = !report.completed()
                || can_change_state(&keyword)
                || before == TransactionState::Unknown;
            if may_have_changed && let Some(reason) = self.refresh_transaction_state().await {
                health = SessionHealth::Closed(reason);
            } else {
                report.rolled_back = rolled_back_implicitly(before, self.transaction, &keyword);
            }
        }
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

/// `SELECT 1`, retried once because a cancel that arrived late may be absorbed by it.
async fn probe_connection(connection: &mut SqliteConnection, limit: Duration) -> SessionHealth {
    for attempt in 0..2 {
        let probe = sqlx::raw_sql("SELECT 1").execute(&mut *connection);
        match timeout(limit, probe).await {
            Ok(Ok(_)) => return SessionHealth::Healthy,
            Ok(Err(error)) if attempt == 0 && is_interruption(&error) => continue,
            Ok(Err(_)) | Err(_) => return SessionHealth::Closed(CloseReason::HealthCheckFailed),
        }
    }
    SessionHealth::Closed(CloseReason::HealthCheckFailed)
}

struct RunContext<'a> {
    cancel_handle: &'a CancelHandle,
    /// A stop the user did not ask for must then read to the end instead of interrupting.
    stops_may_discard_work: bool,
    settings: &'a SessionSettings,
    token: &'a CancellationToken,
}

#[derive(Default)]
struct RunReport {
    rows_received: u64,
    rows_affected: Option<u64>,
    cancel: Option<CancelReason>,
    /// The flag was raised; false when a Core-initiated stop only discarded rows.
    cancel_sent: bool,
    cancel_error: Option<String>,
    server_error: Option<DatabaseErrorInfo>,
    extra_statements: bool,
    rolled_back: bool,
    drain_timed_out: bool,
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

    fn completed(&self) -> bool {
        self.cancel.is_none() && self.server_error.is_none()
    }

    fn into_outcome(self, session: SessionHealth) -> StatementOutcome {
        let status = match (self.cancel, &self.server_error) {
            // @NOTE: nothing was cancelled, so the error is the statement's own failure.
            (Some(_), Some(_)) if !self.cancel_sent => StatementStatus::Failed,
            (Some(CancelReason::RowCap | CancelReason::MemoryCap), _) => StatementStatus::Truncated,
            (Some(CancelReason::User | CancelReason::ConsumerGone), _) => {
                StatementStatus::Cancelled
            }
            (None, Some(_)) => StatementStatus::Failed,
            (None, None) if self.session_failed => StatementStatus::Failed,
            (None, None) => StatementStatus::Completed,
        };
        let partial = matches!(
            status,
            StatementStatus::Cancelled | StatementStatus::Truncated
        );
        StatementOutcome {
            status,
            rows_received: self.rows_received,
            rows_affected: self.rows_affected,
            partial,
            server_error: self.server_error,
            cancel_error: self.cancel_error,
            extra_statements_discarded: self.extra_statements,
            transaction_rolled_back: self.rolled_back,
            session,
        }
    }
}

/// Tracks the explicit cancel of one statement (docs/PROJECT.md 3.2, rule 5).
#[derive(Default)]
struct CancelState {
    reason: Option<CancelReason>,
    /// Core-initiated stop that may not interrupt: rows are discarded, nothing is cancelled.
    discarding: bool,
    error: Option<String>,
    drain_deadline: Option<Instant>,
}

impl CancelState {
    async fn request(&mut self, context: &RunContext<'_>, reason: CancelReason) {
        if self.reason.is_some() && !(self.discarding && reason == CancelReason::User) {
            return;
        }
        self.reason = Some(reason);
        // @NOTE: a cap or a gone consumer must not undo the user's work; an explicit cancel does.
        self.discarding = reason != CancelReason::User && context.stops_may_discard_work;
        if self.discarding {
            return;
        }
        match context.cancel_handle.cancel().await {
            Ok(CancelOutcome::Sent) => {}
            Ok(CancelOutcome::SessionClosed) => {
                self.error = Some("the session already released its connection".to_owned());
            }
            Err(error) => self.error = Some(error.to_string()),
        }
        self.drain_deadline = Some(Instant::now() + context.settings.drain_timeout);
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

/// Sends one message, but keeps honouring the token while the sink is full.
/// Returns whether the message was actually delivered.
async fn send_or_cancel(
    context: &RunContext<'_>,
    sink: &RowSink,
    message: RowSinkMessage,
    cancel: &mut CancelState,
) -> bool {
    if cancel.reason.is_some() {
        return false;
    }
    tokio::select! {
        sent = sink.send(message) => {
            if sent.is_err() {
                cancel.request(context, CancelReason::ConsumerGone).await;
                return false;
            }
            true
        }
        () = context.token.cancelled() => {
            cancel.request(context, CancelReason::User).await;
            false
        }
    }
}

async fn run_statement(
    context: &RunContext<'_>,
    connection: &mut SqliteConnection,
    sql: &UserSql,
    sink: &RowSink,
) -> RunReport {
    let mut report = RunReport::default();
    let mut cancel = CancelState::default();

    // @NOTE: preparing runs nothing, so headers always precede execution (12.8). The exception
    // is a few pragmas, which SQLite applies while preparing them, even if stopped right after.
    let columns = prepare(context, connection, sql, &mut cancel, &mut report).await;
    let returns_rows = !columns.is_empty();
    let message = RowSinkMessage::Columns(columns.clone());
    if !send_or_cancel(context, sink, message, &mut cancel).await {
        send_best_effort(sink, RowSinkMessage::Columns(columns)).await;
    }
    if context.token.is_cancelled() {
        cancel.request(context, CancelReason::User).await;
    }
    // @NOTE: a statement that could not be prepared, or was stopped first, never runs.
    let runnable = cancel.reason.is_none()
        && report.server_error.is_none()
        && report.fatal.is_none()
        && !report.drain_timed_out;
    if runnable {
        stream_rows(context, connection, sql, sink, &mut cancel, &mut report).await;
    }

    if returns_rows || !reports_rows_affected(sql.as_str()) {
        report.rows_affected = None;
    }
    report.cancel = cancel.reason;
    report.cancel_sent = cancel.reason.is_some() && !cancel.discarding;
    report.cancel_error = cancel.error;
    report
}

/// The headers of the statement; empty when it has none or could not be prepared. Preparing can
/// wait for a lock, so the token is honoured meanwhile.
async fn prepare(
    context: &RunContext<'_>,
    connection: &mut SqliteConnection,
    sql: &UserSql,
    cancel: &mut CancelState,
    report: &mut RunReport,
) -> Vec<ColumnMeta> {
    let preparing = connection.prepare(assert_user_sql(sql).into_sql_str());
    tokio::pin!(preparing);
    loop {
        let draining = cancel.drain_deadline.is_some();
        let deadline = cancel.drain_deadline.unwrap_or_else(Instant::now);
        tokio::select! {
            prepared = &mut preparing => {
                return match prepared {
                    Ok(statement) => column_metadata(statement.columns()),
                    Err(error) => {
                        record_error(report, error);
                        Vec::new()
                    }
                };
            }
            () = context.token.cancelled(), if cancel.reason.is_none() => {
                cancel.request(context, CancelReason::User).await;
            }
            () = sleep_until(deadline), if draining => {
                report.drain_timed_out = true;
                return Vec::new();
            }
        }
    }
}

/// Runs the statement and reads it to its terminal result, also after a cancel.
async fn stream_rows(
    context: &RunContext<'_>,
    connection: &mut SqliteConnection,
    sql: &UserSql,
    sink: &RowSink,
    cancel: &mut CancelState,
    report: &mut RunReport,
) {
    let mut stream = sqlx::raw_sql(assert_user_sql(sql)).fetch_many(connection);
    let mut results_seen = 0u32;
    let mut bytes_buffered = 0usize;
    while report.fatal.is_none() {
        let item = match cancel.drain_deadline {
            Some(deadline) => tokio::select! {
                item = stream.next() => item,
                () = sleep_until(deadline) => {
                    report.drain_timed_out = true;
                    break;
                }
            },
            None => tokio::select! {
                () = context.token.cancelled() => {
                    cancel.request(context, CancelReason::User).await;
                    continue;
                }
                item = stream.next() => item,
            },
        };
        let Some(item) = item else {
            break;
        };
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
            Ok(Either::Right(_)) if results_seen > 0 => report.extra_statements = true,
            Ok(Either::Right(_)) if cancel.reason.is_some() => {}
            Ok(Either::Right(row)) => {
                forward_row(context, &row, sink, &mut bytes_buffered, cancel, report).await;
            }
        }
    }
}

/// Sends one row, applying the two result caps (2.3).
async fn forward_row(
    context: &RunContext<'_>,
    row: &SqliteRow,
    sink: &RowSink,
    bytes_buffered: &mut usize,
    cancel: &mut CancelState,
    report: &mut RunReport,
) {
    let values = match convert_row(row) {
        Ok(values) => values,
        Err(error) => {
            report.fatal = Some(error);
            return;
        }
    };
    let size = estimated_size(&values);
    let limits = context.settings.limits;
    if report.rows_received >= limits.max_rows {
        cancel.request(context, CancelReason::RowCap).await;
        return;
    }
    if report.rows_received > 0 && *bytes_buffered + size > limits.max_bytes {
        cancel.request(context, CancelReason::MemoryCap).await;
        return;
    }
    if send_or_cancel(context, sink, RowSinkMessage::Row(values), cancel).await {
        report.rows_received += 1;
        *bytes_buffered += size;
    }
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
