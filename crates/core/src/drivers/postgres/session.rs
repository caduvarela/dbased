use dbased_commands::CoreSentence;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use dbased_commands::ColumnMeta;
use dbased_sql::{Dialect, is_clearly_read_only};
use futures_util::StreamExt as _;
use sqlx::postgres::types::Oid;
use sqlx::postgres::{PgColumn, PgPool};
use sqlx::{Column as _, Executor as _, PgConnection, Row as _, Statement as _};
use sqlx::{Either, TypeInfo as _};
use tokio::time::{Instant, sleep_until, timeout};
use tokio_util::sync::CancellationToken;

use super::TypeNameCache;
use super::context;
use super::errors::{
    QUERY_CANCELED, TRANSACTION_ABORTED, database_error_info, map_sqlx_error,
    sqlstate_means_session_lost,
};
use super::parameters;
use super::search_path;
use super::source::column_origins;
use super::sql::looks_row_returning;
use super::timeouts;
use super::transaction::{TransactionState, is_commit, probe_transaction_state};
use super::values::{convert_row, estimated_size};
use crate::driver::CancelPatience;
use crate::drivers::session_support::answers;
use crate::drivers::session_support::{
    CancelContext, CancelState, Lifecycle, Portions, SessionSettings, close_connection,
    finish_without_running, may_still_be_running, send_best_effort, send_or_cancel,
};
use crate::drivers::session_support::{drain_over, unless_given_up};
use crate::user_sql::assert_user_sql;
use crate::{
    CancelHandle, CancelReason, CloseReason, ControlReport, CoreError, DatabaseErrorInfo, RowSink,
    RowSinkMessage, Session, SessionContext, SessionHealth, SessionId, SessionLimits,
    StatementOutcome, StatementStatus, TransactionControl, UserSql,
};

const TYPE_LOOKUP_TIMEOUT: Duration = Duration::from_secs(2);

pub(super) struct PostgresSession {
    id: SessionId,
    connection: Option<PgConnection>,
    lifecycle: Lifecycle,
    cancel_handle: CancelHandle,
    transaction: TransactionState,
    settings: SessionSettings,
    type_names: Arc<TypeNameCache>,
    pool: PgPool,
    /// Whether the session has a time limit, as last asked outside a transaction.
    time_limit: Option<bool>,
}

impl PostgresSession {
    pub(super) fn new(
        id: SessionId,
        connection: PgConnection,
        cancel_handle: CancelHandle,
        settings: SessionSettings,
        type_names: Arc<TypeNameCache>,
        pool: PgPool,
    ) -> Self {
        Self {
            id,
            connection: Some(connection),
            lifecycle: Lifecycle::Open,
            cancel_handle,
            transaction: TransactionState::Idle,
            settings,
            type_names,
            pool,
            time_limit: None,
        }
    }

    /// Drops the physical connection once the session is no longer usable.
    ///
    /// @NOTE: a dropped `execute` future cannot cancel the backend by itself, so the cancel
    /// happens on the next call or on `close()`. A session dropped without `close()` leaves the
    /// abandoned statement running until the server notices the disconnect.
    async fn release_connection(&mut self, reason: CloseReason) {
        let abandoned = self.lifecycle == Lifecycle::Busy;
        if matches!(self.lifecycle, Lifecycle::Open | Lifecycle::Busy) {
            self.lifecycle = Lifecycle::Closed(reason);
        }
        let Some(connection) = self.connection.take() else {
            return;
        };
        let idle_and_wanted = reason == CloseReason::ClosedByCaller && !abandoned;
        if may_still_be_running(reason, abandoned) {
            // @NOTE: this is the last moment the connection is held, so a late cancel cannot
            // hit a stranger.
            self.cancel_handle.cancel_while_held().await.ok();
        }
        // @NOTE: after this no handle can send a cancel, so a reused backend id is never hit.
        self.cancel_handle.mark_released().await;
        if idle_and_wanted {
            close_connection(connection).await;
            return;
        }
        // @NOTE: a goodbye would first flush whatever an abandoned statement left unsent, so
        // any other connection is only dropped.
        drop(connection);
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

    /// Resolves an unknown transaction state; a failing connection is released.
    async fn refresh_transaction_state(&mut self) -> Option<CloseReason> {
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

    /// `health` with what is known about the user's transaction.
    fn reported_health(&self, health: SessionHealth) -> SessionHealth {
        if self.transaction == TransactionState::Aborted
            && !matches!(health, SessionHealth::Closed(_))
        {
            return SessionHealth::TransactionAborted;
        }
        health.within_transaction(self.transaction.protects_user_work())
    }

    /// Keeps a statement from waiting at its portion on a session with a timeout.
    async fn close_if_limited(&mut self, sql: &str, sink: &mut RowSink) -> Result<(), CoreError> {
        // @NOTE: an aborted transaction refuses the question, and the statement too.
        let wanted = sink.keeps_open()
            && is_clearly_read_only(sql, Dialect::Postgres)
            && self.transaction != TransactionState::Aborted;
        if !wanted {
            return Ok(());
        }
        if timeouts::may_set_one(sql) {
            sink.close_at_portion();
            return Ok(());
        }
        // @NOTE: inside a transaction a wrong answer would lose work, so it is always asked.
        let in_transaction = self.transaction.protects_user_work();
        if let Some(limited) = self.time_limit.filter(|_| !in_transaction) {
            if limited {
                sink.close_at_portion();
            }
            return Ok(());
        }
        let Some(connection) = self.connection.as_mut() else {
            return Ok(());
        };
        let limit = self.settings.health_check_timeout;
        let reason = match timeout(limit, timeouts::is_limited(connection)).await {
            Ok(Ok(limited)) => {
                self.time_limit = (!in_transaction).then_some(limited);
                if limited {
                    sink.close_at_portion();
                }
                return Ok(());
            }
            // @NOTE: not knowing is treated as having one.
            Ok(Err(sqlx::Error::Database(_))) => {
                sink.close_at_portion();
                return Ok(());
            }
            Ok(Err(_)) => CloseReason::ConnectionError,
            Err(_) => CloseReason::HealthCheckFailed,
        };
        self.release_connection(reason).await;
        Err(CoreError::SessionClosed(reason))
    }

    /// A probe that failed leaves the session closed.
    fn health_after_control(&self) -> SessionHealth {
        match self.lifecycle {
            Lifecycle::Closed(reason) => SessionHealth::Closed(reason),
            _ => self.reported_health(SessionHealth::Healthy),
        }
    }

    async fn probe(&mut self) -> SessionHealth {
        let limit = self
            .settings
            .probe_limit(self.transaction.protects_user_work());
        let patience = self.settings.patience.clone();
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

#[async_trait]
impl Session for PostgresSession {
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
        mut sink: RowSink,
        token: CancellationToken,
    ) -> Result<StatementOutcome, CoreError> {
        self.ensure_open().await?;
        if token.is_cancelled() {
            // @NOTE: a cancel that fired before the first poll would otherwise be lost.
            let report = RunReport {
                cancel: Some(CancelReason::User),
                ..RunReport::default()
            };
            let health = self.reported_health(SessionHealth::Healthy);
            let outcome = report.into_outcome(health);
            return Ok(finish_without_running(&sink, outcome).await);
        }
        self.lifecycle = Lifecycle::Busy;
        if timeouts::may_change_one(sql.as_str()) {
            self.time_limit = None;
        }
        self.close_if_limited(sql.as_str(), &mut sink).await?;
        let Some(connection) = self.connection.as_mut() else {
            self.lifecycle = Lifecycle::Closed(CloseReason::ConnectionError);
            return Err(CoreError::SessionClosed(CloseReason::ConnectionError));
        };
        let was_aborted = self.transaction == TransactionState::Aborted;
        let context = RunContext {
            cancellation: CancelContext {
                cancel_handle: &self.cancel_handle,
                in_transaction: self.transaction.protects_user_work(),
                clearly_read_only: is_clearly_read_only(sql.as_str(), Dialect::Postgres),
                drain_timeout: self
                    .settings
                    .drain_limit(self.transaction.protects_user_work()),
                patience: &self.settings.patience,
            },
            settings: &self.settings,
            type_names: &self.type_names,
            pool: &self.pool,
            token: &token,
        };
        let mut report = run_statement(&context, connection, &sql, &sink, &token).await;
        self.settings
            .name_read_only(&mut report.server_error, is_refused_write);

        if let Some(error) = report.fatal.take() {
            self.release_connection(CloseReason::ConnectionError).await;
            report.session_failed = true;
            let outcome = report.into_outcome(SessionHealth::Closed(CloseReason::ConnectionError));
            send_best_effort(&sink, RowSinkMessage::Outcome(outcome)).await;
            return Err(error);
        }
        let health = if report.drain_timed_out {
            self.release_connection(CloseReason::DrainTimeout).await;
            SessionHealth::Closed(CloseReason::DrainTimeout)
        } else if report.describe_timed_out {
            // @NOTE: the describe future was dropped on the connection, so its state is unknown.
            self.release_connection(CloseReason::FutureDropped).await;
            SessionHealth::Closed(CloseReason::FutureDropped)
        } else if report.server_error_means_session_lost() {
            self.release_connection(CloseReason::ConnectionError).await;
            SessionHealth::Closed(CloseReason::ConnectionError)
        } else if report.cancel_sent {
            self.probe().await
        } else if report.server_error_has_code(TRANSACTION_ABORTED) {
            SessionHealth::TransactionAborted
        } else {
            SessionHealth::Healthy
        };
        let mut health = health;
        if !matches!(health, SessionHealth::Closed(_)) {
            let failed = report.server_error.is_some();
            self.transaction = self.transaction.after_statement(sql.as_str(), failed);
            if self.transaction.needs_probe()
                && let Some(reason) = self.refresh_transaction_state().await
            {
                health = SessionHealth::Closed(reason);
            }
        }
        // @NOTE: not our own cancel, which ends every pause.
        if report.server_error.is_some() && !report.cancel_sent {
            self.time_limit = None;
        }
        self.finish_operation();
        let health = self.reported_health(health);
        report.rolled_back =
            was_aborted && report.server_error.is_none() && is_commit(sql.as_str());
        let outcome = report.into_outcome(health);
        send_best_effort(&sink, RowSinkMessage::Outcome(outcome.clone())).await;
        Ok(outcome)
    }

    async fn control(&mut self, control: TransactionControl) -> Result<ControlReport, CoreError> {
        self.ensure_open().await?;
        self.lifecycle = Lifecycle::Busy;
        let Some(connection) = self.connection.as_mut() else {
            self.lifecycle = Lifecycle::Closed(CloseReason::ConnectionError);
            return Err(CoreError::SessionClosed(CloseReason::ConnectionError));
        };
        let sent = sqlx::raw_sql(control.sql(Dialect::Postgres))
            .execute(connection)
            .await;
        let error = match sent {
            Ok(_) => {
                self.transaction = TransactionState::after_control(control);
                None
            }
            Err(sqlx::Error::Database(error)) => {
                let info = database_error_info(error.as_ref());
                if sqlstate_means_session_lost(&info.sqlstate) {
                    self.release_connection(CloseReason::ConnectionError).await;
                    return Err(CoreError::SessionClosed(CloseReason::ConnectionError));
                }
                self.transaction = TransactionState::Unknown;
                self.refresh_transaction_state().await;
                Some(info)
            }
            Err(_) => {
                self.release_connection(CloseReason::ConnectionError).await;
                return Err(CoreError::SessionClosed(CloseReason::ConnectionError));
            }
        };
        self.finish_operation();
        let session = self.health_after_control();
        Ok(ControlReport { session, error })
    }

    async fn search_path(&mut self) -> Result<Option<Vec<String>>, CoreError> {
        self.ensure_open().await?;
        self.lifecycle = Lifecycle::Busy;
        let Some(connection) = self.connection.as_mut() else {
            self.lifecycle = Lifecycle::Closed(CloseReason::ConnectionError);
            return Err(CoreError::SessionClosed(CloseReason::ConnectionError));
        };
        let limit = self.settings.health_check_timeout;
        let reason = match timeout(limit, search_path::read(connection)).await {
            Ok(Ok(schemas)) => {
                self.finish_operation();
                return Ok(Some(schemas));
            }
            // @NOTE: the server answered, so the session is fine and only the path is unknown.
            Ok(Err(sqlx::Error::Database(_))) => {
                self.finish_operation();
                return Ok(None);
            }
            Ok(Err(_)) => CloseReason::ConnectionError,
            Err(_) => CloseReason::HealthCheckFailed,
        };
        self.release_connection(reason).await;
        Err(CoreError::SessionClosed(reason))
    }

    async fn session_context(&mut self) -> Result<SessionContext, CoreError> {
        self.ensure_open().await?;
        self.lifecycle = Lifecycle::Busy;
        let in_transaction = self.transaction.protects_user_work();
        let Some(connection) = self.connection.as_mut() else {
            self.lifecycle = Lifecycle::Closed(CloseReason::ConnectionError);
            return Err(CoreError::SessionClosed(CloseReason::ConnectionError));
        };
        let limit = self.settings.health_check_timeout;
        let reason = match timeout(limit, context::read(connection, in_transaction)).await {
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
        self.time_limit = None;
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
        Ok(self.reported_health(health))
    }

    async fn is_alive(&mut self) -> bool {
        if self.ensure_open().await.is_err() {
            return false;
        }
        let limit = self
            .settings
            .probe_limit(self.transaction.protects_user_work());
        let patience = self.settings.patience.clone();
        let Some(connection) = self.connection.as_mut() else {
            return false;
        };
        self.lifecycle = Lifecycle::Busy;
        let answered = answers(connection, limit, &patience).await;
        self.finish_operation();
        if !answered {
            self.release_connection(CloseReason::ConnectionError).await;
        }
        answered
    }

    async fn close(mut self: Box<Self>) {
        self.release_connection(CloseReason::ClosedByCaller).await;
    }
}

/// `SELECT 1`, retried once because a cancel that arrived late may be absorbed by it.
fn is_refused_write(error: &DatabaseErrorInfo) -> bool {
    error.sqlstate == super::WRITE_REFUSED
}

async fn probe_connection(connection: &mut PgConnection, limit: Duration) -> SessionHealth {
    for attempt in 0..2 {
        let probe = sqlx::raw_sql("SELECT 1").execute(&mut *connection);
        match timeout(limit, probe).await {
            Ok(Ok(_)) => return SessionHealth::Healthy,
            Ok(Err(sqlx::Error::Database(error))) => match error.code().as_deref() {
                Some(TRANSACTION_ABORTED) => return SessionHealth::TransactionAborted,
                Some(QUERY_CANCELED) if attempt == 0 => continue,
                _ => return SessionHealth::Closed(CloseReason::HealthCheckFailed),
            },
            Ok(Err(_)) | Err(_) => return SessionHealth::Closed(CloseReason::HealthCheckFailed),
        }
    }
    SessionHealth::Closed(CloseReason::HealthCheckFailed)
}

struct RunContext<'a> {
    cancellation: CancelContext<'a>,
    settings: &'a SessionSettings,
    type_names: &'a TypeNameCache,
    pool: &'a PgPool,
    token: &'a CancellationToken,
}

#[derive(Default)]
struct RunReport {
    rows_received: u64,
    first_result_rows_affected: Option<u64>,
    headers_known: bool,
    cancel: Option<CancelReason>,
    /// A cancel was actually issued; false when a Core-initiated stop only discarded rows.
    cancel_sent: bool,
    cancel_error: Option<String>,
    server_error: Option<DatabaseErrorInfo>,
    extra_statements: bool,
    drain_timed_out: bool,
    rolled_back: bool,
    describe_timed_out: bool,
    /// A failure of the session itself (not a server error); the session must close.
    fatal: Option<CoreError>,
    session_failed: bool,
}

impl RunReport {
    fn server_error_means_session_lost(&self) -> bool {
        self.server_error
            .as_ref()
            .is_some_and(|error| sqlstate_means_session_lost(&error.sqlstate))
    }

    fn server_error_has_code(&self, sqlstate: &str) -> bool {
        self.server_error
            .as_ref()
            .is_some_and(|error| error.sqlstate == sqlstate)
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
        let rows_affected = if self.rows_received == 0 && !self.headers_known {
            self.first_result_rows_affected
        } else {
            None
        };
        StatementOutcome {
            status,
            rows_received: self.rows_received,
            rows_affected,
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
    connection: &mut PgConnection,
    sql: &UserSql,
    sink: &RowSink,
    token: &CancellationToken,
) -> RunReport {
    let mut report = RunReport::default();
    let mut cancel = CancelState::new();
    let mut portions = Portions::new(sink, context.cancellation.clearly_read_only);
    // @NOTE: a resumed statement is cancelled by the token of the request that resumed it.
    let mut token = token.clone();
    let mut columns_sent = false;
    let mut pending_columns: Option<Vec<ColumnMeta>> = None;
    let mut bytes_buffered = 0usize;
    let mut results_seen = 0u32;
    let mut describe_attempted = false;

    // @NOTE: the server sends RowDescription before the first row, but sqlx only exposes it
    // together with that row. A Parse/Describe up front is the only way to show headers while
    // a slow statement runs. It is skipped inside a transaction because a failed Parse (for
    // example a multi-statement string) would abort the user's transaction.
    if !context.cancellation.in_transaction && looks_row_returning(sql.as_str()) {
        describe_attempted = true;
        let described = prepare_early(context, connection, sql, &mut cancel, &mut report).await;
        if let Some(described) = described.filter(|columns| !columns.is_empty()) {
            let columns = column_metadata(context, &described).await;
            let message = RowSinkMessage::Columns(columns.clone());
            if send_or_cancel(sink, message, &token, &mut cancel, &context.cancellation).await {
                columns_sent = true;
                report.headers_known = true;
                let origins = column_origins(&described);
                send_best_effort(sink, RowSinkMessage::Origins(origins)).await;
            } else {
                pending_columns = Some(columns);
            }
        }
    }

    if cancel.reason.is_none() && !report.drain_timed_out {
        let mut stream = match sql.bound() {
            None => sqlx::raw_sql(assert_user_sql(sql)).fetch_many(&mut *connection),
            Some(bound) => match parameters::query(sql, bound) {
                Ok(query) => (&mut *connection).fetch_many(query),
                Err(error) => {
                    report.fatal = Some(error);
                    futures_util::stream::empty().boxed()
                }
            },
        };
        loop {
            let item = match cancel.drain_deadline {
                Some(deadline) => tokio::select! {
                    item = stream.next() => item,
                    () = drain_over(deadline, context.cancellation.patience) => {
                        report.drain_timed_out = true;
                        break;
                    }
                    () = sleep_until(cancel.next_resend) => {
                        cancel.resend(&context.cancellation).await;
                        continue;
                    }
                },
                None => tokio::select! {
                    () = token.cancelled() => {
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
                Err(sqlx::Error::Database(error)) => {
                    let info = database_error_info(error.as_ref());
                    report.server_error.get_or_insert(info);
                }
                Err(error) => {
                    report.fatal = Some(map_sqlx_error(error));
                    break;
                }
                Ok(Either::Left(result)) => {
                    results_seen += 1;
                    if results_seen == 1 {
                        report.first_result_rows_affected = Some(result.rows_affected());
                    } else {
                        report.extra_statements = true;
                    }
                }
                Ok(Either::Right(row)) => {
                    if results_seen > 0 {
                        report.extra_statements = true;
                        continue;
                    }
                    if cancel.reason.is_some() {
                        continue;
                    }
                    if !columns_sent {
                        let columns = match pending_columns.take() {
                            Some(columns) => columns,
                            None => column_metadata(context, row.columns()).await,
                        };
                        let message = RowSinkMessage::Columns(columns.clone());
                        if !send_or_cancel(
                            sink,
                            message,
                            &token,
                            &mut cancel,
                            &context.cancellation,
                        )
                        .await
                        {
                            pending_columns = Some(columns);
                            continue;
                        }
                        columns_sent = true;
                        report.headers_known = true;
                        let origins = column_origins(row.columns());
                        send_best_effort(sink, RowSinkMessage::Origins(origins)).await;
                    }
                    let values = match convert_row(&row) {
                        Ok(values) => values,
                        Err(error) => {
                            report.fatal = Some(error);
                            break;
                        }
                    };
                    let size = estimated_size(&values);
                    let limits = context.settings.limits;
                    if report.rows_received >= limits.max_rows {
                        cancel
                            .request(&context.cancellation, CancelReason::RowCap)
                            .await;
                        continue;
                    }
                    if report.rows_received > 0 && bytes_buffered + size > limits.max_bytes {
                        cancel
                            .request(&context.cancellation, CancelReason::MemoryCap)
                            .await;
                        continue;
                    }
                    let delivered = report.rows_received;
                    let cancellation = &context.cancellation;
                    if !portions
                        .admit(delivered, &mut token, &mut cancel, cancellation)
                        .await
                    {
                        continue;
                    }
                    let message = RowSinkMessage::Row(values);
                    if send_or_cancel(sink, message, &token, &mut cancel, &context.cancellation)
                        .await
                    {
                        report.rows_received += 1;
                        bytes_buffered += size;
                    }
                }
            }
        }
    }

    report.cancel = cancel.reason;
    report.cancel_sent = cancel.reason.is_some() && !cancel.discarding;
    report.cancel_error = cancel.error;
    if !columns_sent {
        let usable = report.server_error.is_none()
            && report.cancel.is_none()
            && report.fatal.is_none()
            && !report.drain_timed_out;
        let columns = match pending_columns {
            Some(columns) => columns,
            None if usable && !describe_attempted && looks_row_returning(sql.as_str()) => {
                match describe_columns(context, connection, sql).await {
                    Some(columns) => columns,
                    None => {
                        report.describe_timed_out = true;
                        Vec::new()
                    }
                }
            }
            None => Vec::new(),
        };
        let has_columns = !columns.is_empty();
        let sent = send_best_effort(sink, RowSinkMessage::Columns(columns)).await;
        report.headers_known = sent && has_columns;
    }
    report
}

async fn column_metadata(context: &RunContext<'_>, described: &[PgColumn]) -> Vec<ColumnMeta> {
    let mut columns = Vec::with_capacity(described.len());
    for column in described {
        let type_info = column.type_info();
        let mut type_name = type_info.name().to_owned();
        if type_name == "?"
            && let Some(oid) = type_info.oid()
        {
            type_name = resolve_type_name(context, oid.0).await.unwrap_or(type_name);
        }
        columns.push(ColumnMeta {
            name: column.name().to_owned(),
            type_name,
            nullable: None,
        });
    }
    columns
}

async fn resolve_type_name(context: &RunContext<'_>, oid: u32) -> Option<String> {
    if let Some(name) = context.type_names.get(oid) {
        return Some(name);
    }
    let acquiring = timeout(TYPE_LOOKUP_TIMEOUT, context.pool.acquire());
    let mut connection = tokio::select! {
        acquired = acquiring => acquired.ok()?.ok()?,
        () = context.token.cancelled() => return None,
    };
    let finished = {
        let lookup = sqlx::query_scalar::<_, String>("SELECT format_type($1, NULL)")
            .bind(Oid(oid))
            .fetch_one(&mut *connection);
        tokio::select! {
            result = timeout(TYPE_LOOKUP_TIMEOUT, lookup) => result.ok(),
            () = context.token.cancelled() => None,
        }
    };
    let Some(result) = finished else {
        // @NOTE: the lookup future was dropped mid-query, so this connection must not return to the pool.
        drop(connection.detach());
        return None;
    };
    let name = result.ok()?;
    context.type_names.insert(oid, name.clone());
    Some(name)
}

/// Prepares (never executes) the statement before it runs, honouring cancel while the server
/// parses it (Parse can wait on locks). A failure just yields no early headers; the statement
/// then runs normally and reports its own error.
async fn prepare_early(
    context: &RunContext<'_>,
    connection: &mut PgConnection,
    sql: &UserSql,
    cancel: &mut CancelState,
    report: &mut RunReport,
) -> Option<Vec<PgColumn>> {
    let types = parameters::declared_types(sql);
    let statement = sqlx::SqlSafeStr::into_sql_str(assert_user_sql(sql));
    let preparing = connection.prepare_with(statement, &types);
    tokio::pin!(preparing);
    loop {
        let draining = cancel.drain_deadline.is_some();
        let deadline = cancel.drain_deadline.unwrap_or_else(Instant::now);
        let resend_at = cancel.next_resend;
        tokio::select! {
            prepared = &mut preparing => {
                return prepared.ok().map(|statement| statement.columns().to_vec());
            }
            () = context.token.cancelled(), if cancel.reason.is_none() => {
                cancel.request(&context.cancellation, CancelReason::User).await;
            }
            () = drain_over(deadline, context.cancellation.patience), if draining => {
                report.drain_timed_out = true;
                return None;
            }
            () = sleep_until(resend_at), if draining => cancel.resend(&context.cancellation).await,
        }
    }
}

/// Prepares (never executes) the statement to learn its headers; a failure just shows none.
/// `None` means the prepare timed out and its future was dropped on the connection.
async fn describe_columns(
    context: &RunContext<'_>,
    connection: &mut PgConnection,
    sql: &UserSql,
) -> Option<Vec<ColumnMeta>> {
    let types = parameters::declared_types(sql);
    let statement = sqlx::SqlSafeStr::into_sql_str(assert_user_sql(sql));
    let preparing = connection.prepare_with(statement, &types);
    let Ok(prepared) = timeout(context.settings.health_check_timeout, preparing).await else {
        return None;
    };
    let Ok(statement) = prepared else {
        return Some(Vec::new());
    };
    Some(column_metadata(context, statement.columns()).await)
}
