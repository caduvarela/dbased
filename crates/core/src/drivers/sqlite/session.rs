use dbased_commands::CoreSentence;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use dbased_commands::ColumnMeta;
use dbased_sql::{Dialect, first_keyword, is_clearly_read_only};
use futures_util::StreamExt as _;
use secrecy::ExposeSecret as _;
use sqlx::query::Query;
use sqlx::sqlite::{SqliteArguments, SqliteRow};
use sqlx::{
    Connection as _, Either, Executor as _, SqlSafeStr as _, Sqlite, SqliteConnection,
    Statement as _,
};
use tokio::time::{Instant, timeout};
use tokio_util::sync::CancellationToken;

use super::context;
use super::errors::{
    database_error_info, is_interruption, is_refused_write, map_sqlx_error, needs_health_check,
};
use super::interrupt::Interrupt;
use super::sql::{Refusal, refusal, reports_rows_affected};
use super::transaction::{
    TransactionState, can_change_state, probe_transaction_state, rolled_back_implicitly,
};
use super::values::{column_metadata, column_origins, convert_row, estimated_size};
use crate::bound_sql::{BoundSql, BoundValue};
use crate::driver::CancelPatience;
use crate::drivers::session_support::{
    CancelContext, CancelState, Lifecycle, Portions, SessionSettings, finish_without_running,
    send_best_effort, send_or_cancel,
};
use crate::drivers::session_support::{drain_over, unless_given_up};
use crate::user_sql::assert_user_sql;
use crate::{
    CancelHandle, CancelReason, CloseReason, ColumnSource, ControlReport, CoreError,
    DatabaseErrorInfo, RowSink, RowSinkMessage, Session, SessionContext, SessionHealth, SessionId,
    SessionLimits, StatementOutcome, StatementStatus, TransactionControl, UserSql,
};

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
        let limit = self
            .settings
            .probe_limit(self.transaction.protects_user_work());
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
        let limit = self
            .settings
            .probe_limit(self.transaction.protects_user_work());
        let patience = self.settings.patience.clone();
        self.interrupt.clear();
        let Some(connection) = self.connection.as_mut() else {
            return SessionHealth::Closed(CloseReason::ConnectionError);
        };
        let health = unless_given_up(probe_connection(connection, limit), &patience).await;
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
    fn set_cancel_patience(&mut self, patience: CancelPatience) {
        self.settings.patience = patience;
    }

    fn set_limits(&mut self, limits: SessionLimits) {
        self.settings.limits = limits;
    }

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
        let in_transaction = self.transaction.protects_user_work();
        let unrun_health = SessionHealth::Healthy.within_transaction(in_transaction);
        if token.is_cancelled() {
            let report = RunReport {
                cancel: Some(CancelReason::User),
                ..RunReport::default()
            };
            return Ok(finish_without_running(&sink, report.into_outcome(unrun_health)).await);
        }
        if let Some(refusal) = refusal(sql.as_str()) {
            return Ok(finish_without_running(
                &sink,
                RunReport::refused(refusal).into_outcome(unrun_health),
            )
            .await);
        }
        self.lifecycle = Lifecycle::Busy;
        let before = self.transaction;
        let Some(connection) = self.connection.as_mut() else {
            self.lifecycle = Lifecycle::Closed(CloseReason::ConnectionError);
            return Err(CoreError::SessionClosed(CloseReason::ConnectionError));
        };
        let context = RunContext {
            cancellation: CancelContext {
                cancel_handle: &self.cancel_handle,
                in_transaction: before.protects_user_work(),
                clearly_read_only: is_clearly_read_only(sql.as_str(), Dialect::Sqlite),
                drain_timeout: self
                    .settings
                    .drain_limit(self.transaction.protects_user_work()),
                patience: &self.settings.patience,
            },
            settings: &self.settings,
            token: &token,
        };
        let mut report = run_statement(&context, connection, &sql, &sink).await;
        self.settings
            .name_read_only(&mut report.server_error, is_refused_write);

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
            let keyword = first_keyword(sql.as_str(), Dialect::Sqlite);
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
        let health = health.within_transaction(self.transaction.protects_user_work());
        let outcome = report.into_outcome(health);
        send_best_effort(&sink, RowSinkMessage::Outcome(outcome.clone())).await;
        Ok(outcome)
    }

    async fn control(&mut self, control: TransactionControl) -> Result<ControlReport, CoreError> {
        self.ensure_open().await?;
        self.interrupt.clear();
        self.lifecycle = Lifecycle::Busy;
        let Some(connection) = self.connection.as_mut() else {
            self.lifecycle = Lifecycle::Closed(CloseReason::ConnectionError);
            return Err(CoreError::SessionClosed(CloseReason::ConnectionError));
        };
        let sent = sqlx::raw_sql(control.sql(Dialect::Sqlite))
            .execute(connection)
            .await;
        let error = match sent {
            Ok(_) => {
                self.transaction = TransactionState::after_control(control);
                None
            }
            Err(sqlx::Error::Database(error)) => {
                let info = database_error_info(error.as_ref());
                self.refresh_transaction_state().await;
                Some(info)
            }
            Err(_) => {
                self.release_connection(CloseReason::ConnectionError).await;
                return Err(CoreError::SessionClosed(CloseReason::ConnectionError));
            }
        };
        self.finish_operation();
        let session = match self.lifecycle {
            Lifecycle::Closed(reason) => SessionHealth::Closed(reason),
            _ => SessionHealth::Healthy.within_transaction(self.transaction.protects_user_work()),
        };
        Ok(ControlReport { session, error })
    }

    async fn session_context(&mut self) -> Result<SessionContext, CoreError> {
        self.ensure_open().await?;
        self.lifecycle = Lifecycle::Busy;
        self.interrupt.clear();
        let Some(connection) = self.connection.as_mut() else {
            self.lifecycle = Lifecycle::Closed(CloseReason::ConnectionError);
            return Err(CoreError::SessionClosed(CloseReason::ConnectionError));
        };
        let limit = self.settings.health_check_timeout;
        let reason = match timeout(limit, context::read(connection)).await {
            Ok(Ok(context)) => {
                self.finish_operation();
                return Ok(context);
            }
            Ok(Err(error @ sqlx::Error::Database(_))) => {
                self.finish_operation();
                return Err(map_sqlx_error(error));
            }
            Ok(Err(_)) => CloseReason::ConnectionError,
            Err(_) => CloseReason::HealthCheckFailed,
        };
        self.release_connection(reason).await;
        Err(CoreError::SessionClosed(reason))
    }

    async fn adopt_context(&mut self, context: &SessionContext) -> Result<(), CoreError> {
        self.ensure_open().await?;
        let Some(connection) = self.connection.as_mut() else {
            return Err(CoreError::SessionClosed(CloseReason::ConnectionError));
        };
        let limit = self.settings.health_check_timeout;
        timeout(limit, context::adopt(connection, context))
            .await
            .map_err(|_| CoreError::Timeout(CoreSentence::PreparingSession.english()))?
            .map_err(map_sqlx_error)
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
        Ok(health.within_transaction(self.transaction.protects_user_work()))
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
    cancellation: CancelContext<'a>,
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
            server_error: Some(DatabaseErrorInfo::new("", refusal.message())),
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
            (Some(CancelReason::PortionEnd), _) => StatementStatus::MoreRows,
            (Some(CancelReason::User | CancelReason::ConsumerGone), _) => {
                StatementStatus::Cancelled
            }
            (None, Some(_)) => StatementStatus::Failed,
            (None, None) if self.session_failed => StatementStatus::Failed,
            (None, None) => StatementStatus::Completed,
        };
        let partial = matches!(
            status,
            StatementStatus::Cancelled | StatementStatus::Truncated | StatementStatus::MoreRows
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

async fn run_statement(
    context: &RunContext<'_>,
    connection: &mut SqliteConnection,
    sql: &UserSql,
    sink: &RowSink,
) -> RunReport {
    let mut report = RunReport::default();
    let mut cancel = CancelState::new();

    // @NOTE: preparing runs nothing, so headers always precede execution (12.8). The exception
    // is a few pragmas, which SQLite applies while preparing them, even if stopped right after.
    let (columns, origins) = prepare(context, connection, sql, &mut cancel, &mut report).await;
    let returns_rows = !columns.is_empty();
    let message = RowSinkMessage::Columns(columns.clone());
    if !send_or_cancel(
        sink,
        message,
        context.token,
        &mut cancel,
        &context.cancellation,
    )
    .await
    {
        send_best_effort(sink, RowSinkMessage::Columns(columns)).await;
    }
    if !origins.is_empty() {
        send_best_effort(sink, RowSinkMessage::Origins(origins)).await;
    }
    if context.token.is_cancelled() {
        cancel
            .request(&context.cancellation, CancelReason::User)
            .await;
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
) -> (Vec<ColumnMeta>, Vec<Option<ColumnSource>>) {
    let preparing = connection.prepare(assert_user_sql(sql).into_sql_str());
    tokio::pin!(preparing);
    loop {
        let draining = cancel.drain_deadline.is_some();
        let deadline = cancel.drain_deadline.unwrap_or_else(Instant::now);
        tokio::select! {
            prepared = &mut preparing => {
                return match prepared {
                    Ok(statement) => {
                        let columns = statement.columns();
                        (column_metadata(columns), column_origins(columns))
                    }
                    Err(error) => {
                        record_error(report, error);
                        Default::default()
                    }
                };
            }
            () = context.token.cancelled(), if cancel.reason.is_none() => {
                cancel.request(&context.cancellation, CancelReason::User).await;
            }
            () = drain_over(deadline, context.cancellation.patience), if draining => {
                report.drain_timed_out = true;
                return Default::default();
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
    let mut stream = match sql.bound() {
        None => sqlx::raw_sql(assert_user_sql(sql)).fetch_many(connection),
        Some(bound) => connection.fetch_many(with_values(sql, bound)),
    };
    let mut results_seen = 0u32;
    let mut bytes_buffered = 0usize;
    // @NOTE: an open read blocks writers of the file, so SQLite never keeps one open.
    let mut portions = Portions::new(sink, context.cancellation.clearly_read_only).closing();
    while report.fatal.is_none() {
        let item = match cancel.drain_deadline {
            Some(deadline) => tokio::select! {
                item = stream.next() => item,
                () = drain_over(deadline, context.cancellation.patience) => {
                    report.drain_timed_out = true;
                    break;
                }
            },
            None => tokio::select! {
                () = context.token.cancelled() => {
                    cancel.request(&context.cancellation, CancelReason::User).await;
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
                let buffered = &mut bytes_buffered;
                forward_row(context, &row, sink, buffered, &mut portions, cancel, report).await;
            }
        }
    }
}

/// The statement with its markers, and the values they take.
fn with_values<'q>(sql: &UserSql, bound: &'q BoundSql) -> Query<'q, Sqlite, SqliteArguments> {
    let mut query = sqlx::query(assert_user_sql(sql)).persistent(false);
    for value in &bound.values {
        query = match value {
            BoundValue::Null => query.bind(None::<String>),
            BoundValue::Text(text) => query.bind(text.expose_secret()),
            BoundValue::Integer(number) => query.bind(*number),
            BoundValue::Float(number) => query.bind(*number),
            // @NOTE: only MySQL binds these two.
            BoundValue::Unsigned(number) => query.bind(number.to_string()),
            BoundValue::Decimal { text, .. } => query.bind(text.expose_secret()),
        };
    }
    query
}

/// Sends one row, applying the two result caps (2.3).
async fn forward_row(
    context: &RunContext<'_>,
    row: &SqliteRow,
    sink: &RowSink,
    bytes_buffered: &mut usize,
    portions: &mut Portions<'_>,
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
        cancel
            .request(&context.cancellation, CancelReason::RowCap)
            .await;
        return;
    }
    if report.rows_received > 0 && *bytes_buffered + size > limits.max_bytes {
        cancel
            .request(&context.cancellation, CancelReason::MemoryCap)
            .await;
        return;
    }
    // @NOTE: only a resumed pause replaces the token, and there is none here.
    let mut token = context.token.clone();
    let delivered = report.rows_received;
    if !portions
        .admit(delivered, &mut token, cancel, &context.cancellation)
        .await
    {
        return;
    }
    if send_or_cancel(
        sink,
        RowSinkMessage::Row(values),
        context.token,
        cancel,
        &context.cancellation,
    )
    .await
    {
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
