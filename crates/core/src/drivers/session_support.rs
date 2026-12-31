//! Session plumbing shared by every driver: settings, lifecycle, sink delivery and the
//! explicit cancel of one statement.

use dbased_commands::{CoreSentence, Value};
use futures_util::{Stream, StreamExt as _};
use std::time::Duration;

use sqlx::Connection;
use tokio::time::{Instant, sleep_until, timeout};
use tokio_util::sync::CancellationToken;

use crate::SessionHealth;
use crate::driver::CancelPatience;
use crate::{
    CancelHandle, CancelOutcome, CancelReason, Canceller, CloseReason, CoreError,
    DatabaseErrorInfo, Resume, RowSink, RowSinkMessage, SessionId, SessionLimits, StatementOutcome,
};

/// How often a cancel is re-sent while draining, in case the first one arrived before the
/// statement started or was absorbed (docs/PROJECT.md 3.2).
const CANCEL_RESEND_INTERVAL: Duration = Duration::from_millis(500);
/// Bound for messages that must not block forever once the caller stopped listening.
const FINAL_SEND_TIMEOUT: Duration = Duration::from_secs(1);

/// How long reaching a server may take.
pub(super) const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Ends an attempt to reach a server that does not answer.
pub(super) async fn within<T>(
    limit: Duration,
    opening: impl Future<Output = Result<T, CoreError>>,
) -> Result<T, CoreError> {
    tokio::time::timeout(limit, opening)
        .await
        .unwrap_or(Err(CoreError::ConnectTimeout(limit.as_secs())))
}

/// Whether a session being released may have left a statement running that is safe to cancel.
// @NOTE: after a connection failure the server may have restarted and given the backend id to
// another client, so nothing is cancelled then.
pub(super) fn may_still_be_running(reason: CloseReason, abandoned: bool) -> bool {
    match reason {
        CloseReason::DrainTimeout | CloseReason::FutureDropped => true,
        CloseReason::ClosedByCaller => abandoned,
        CloseReason::ConnectionError | CloseReason::HealthCheckFailed => false,
    }
}

/// How long a stopped query may take to end before its connection is given up.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);

/// Runs a query that `stop` ends on the server. `None` when it was stopped, after which the
/// connection is not to be reused: a late cancel may still reach it.
pub(super) async fn run_stoppable<T>(
    running: impl Future<Output = T>,
    stop: &CancellationToken,
    canceller: &dyn Canceller,
    backend: SessionId,
) -> Option<T> {
    if stop.is_cancelled() {
        return None;
    }
    let mut running = std::pin::pin!(running);
    tokio::select! {
        output = &mut running => return Some(output),
        () = stop.cancelled() => {}
    }
    let draining = async {
        loop {
            canceller.cancel_backend(backend).await.ok();
            if timeout(CANCEL_RESEND_INTERVAL, &mut running).await.is_ok() {
                return;
            }
        }
    };
    timeout(STOP_TIMEOUT, draining).await.ok();
    None
}

/// Hands every row to `sink` as it arrives. It ends early once nobody listens.
pub(super) async fn send_rows<Row>(
    mut rows: impl Stream<Item = Result<Row, sqlx::Error>> + Unpin,
    decode: impl Fn(&Row) -> Result<Vec<Value>, CoreError>,
    failure: fn(sqlx::Error) -> CoreError,
    sink: &RowSink,
) -> Result<(), CoreError> {
    while let Some(row) = rows.next().await {
        let values = decode(&row.map_err(failure)?)?;
        if sink.send(RowSinkMessage::Row(values)).await.is_err() {
            break;
        }
    }
    Ok(())
}

pub(super) fn browse_stopped() -> CoreError {
    CoreError::Connection(CoreSentence::BrowseStopped.english().to_owned())
}

/// How long a goodbye may take. Closing a TLS stream can wait on the server for ever.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

/// Tells the server the connection is over. When that takes too long the socket is dropped.
pub(super) async fn close_connection(connection: impl Connection) {
    timeout(CLOSE_TIMEOUT, connection.close()).await.ok();
}

#[derive(Clone)]
pub(super) struct SessionSettings {
    pub(super) limits: SessionLimits,
    pub(super) drain_timeout: Duration,
    pub(super) health_check_timeout: Duration,
    pub(super) patience: CancelPatience,
    /// Whether the connection was opened read only.
    pub(super) read_only: bool,
}

impl SessionSettings {
    /// A write the server refused because of the setting says so, in its hint.
    pub(super) fn name_read_only(
        &self,
        error: &mut Option<DatabaseErrorInfo>,
        is_refused_write: fn(&DatabaseErrorInfo) -> bool,
    ) {
        if !self.read_only {
            return;
        }
        let refused = error.as_mut().filter(|error| is_refused_write(error));
        if let Some(error) = refused {
            error.hint = Some(CoreSentence::ReadOnlySetting.english().to_owned());
        }
    }

    /// How long the check after a cancel may take. Closing the session inside a transaction
    /// loses the user's work, so it is given longer there.
    pub(super) fn probe_limit(&self, protects_work: bool) -> Duration {
        self.after_cancel(self.health_check_timeout, protects_work)
    }

    /// How long a cancelled statement may take to end, likewise.
    pub(super) fn drain_limit(&self, protects_work: bool) -> Duration {
        self.after_cancel(self.drain_timeout, protects_work)
    }

    fn after_cancel(&self, usual: Duration, protects_work: bool) -> Duration {
        if protects_work {
            usual.max(self.patience.in_transaction())
        } else {
            usual
        }
    }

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lifecycle {
    Open,
    /// An operation is in flight. If a future is dropped mid-operation the state stays `Busy`,
    /// which the next call reads as "protocol state unknown" and closes the session
    /// (docs/PROJECT.md 3.2).
    Busy,
    Closed(CloseReason),
}

/// Delivers a message unless the consumer is gone or stuck; the caller never blocks forever.
pub(super) async fn send_best_effort(sink: &RowSink, message: RowSinkMessage) -> bool {
    matches!(
        timeout(FINAL_SEND_TIMEOUT, sink.send(message)).await,
        Ok(Ok(()))
    )
}

/// Sends the two messages every execution owes the sink when nothing reached the database.
pub(super) async fn finish_without_running(
    sink: &RowSink,
    outcome: StatementOutcome,
) -> StatementOutcome {
    send_best_effort(sink, RowSinkMessage::Columns(Vec::new())).await;
    send_best_effort(sink, RowSinkMessage::Outcome(outcome.clone())).await;
    outcome
}

/// What `CancelState` needs to know about the statement and its session.
pub(super) struct CancelContext<'a> {
    pub(super) cancel_handle: &'a CancelHandle,
    /// Whether the session was inside a user transaction when the statement started.
    pub(super) in_transaction: bool,
    /// Only then may a stop the user did not ask for cancel the statement.
    pub(super) clearly_read_only: bool,
    pub(super) drain_timeout: Duration,
    pub(super) patience: &'a CancelPatience,
}

/// Returns when a cancelled statement has had its time, or the user gave up on it.
pub(super) async fn drain_over(deadline: Instant, patience: &CancelPatience) {
    tokio::select! {
        () = sleep_until(deadline) => {}
        () = patience.given_up() => {}
    }
}

/// Whether an idle connection still reaches its server. The user may give up on the wait.
pub(super) async fn answers(
    connection: &mut impl Connection,
    limit: Duration,
    patience: &CancelPatience,
) -> bool {
    tokio::select! {
        answer = timeout(limit, connection.ping()) => matches!(answer, Ok(Ok(()))),
        () = patience.given_up() => false,
    }
}

/// The check of a session after a cancel, which the user may give up on too.
pub(super) async fn unless_given_up(
    probe: impl Future<Output = SessionHealth>,
    patience: &CancelPatience,
) -> SessionHealth {
    tokio::select! {
        health = probe => health,
        () = patience.given_up() => SessionHealth::Closed(CloseReason::HealthCheckFailed),
    }
}

/// Tracks the explicit cancel of one statement (docs/PROJECT.md 3.2, rule 5).
pub(super) struct CancelState {
    pub(super) reason: Option<CancelReason>,
    /// Core-initiated stop that may not cancel: rows are discarded, nothing is cancelled.
    pub(super) discarding: bool,
    pub(super) error: Option<String>,
    delivered: bool,
    pub(super) drain_deadline: Option<Instant>,
    pub(super) next_resend: Instant,
}

impl CancelState {
    pub(super) fn new() -> Self {
        Self {
            reason: None,
            discarding: false,
            error: None,
            delivered: false,
            drain_deadline: None,
            next_resend: Instant::now(),
        }
    }

    pub(super) async fn request(&mut self, context: &CancelContext<'_>, reason: CancelReason) {
        if self.reason.is_some() && !(self.discarding && reason == CancelReason::User) {
            return;
        }
        // @NOTE: a cap or a gone consumer must not abort a write or the user's open transaction,
        // so those only discard the rest of the stream. An explicit user cancel always cancels.
        let may_lose_work = context.in_transaction || !context.clearly_read_only;
        if reason != CancelReason::User && may_lose_work {
            self.reason = Some(reason);
            self.discarding = true;
            return;
        }
        self.reason = Some(reason);
        self.discarding = false;
        // @NOTE: only called while the statement's connection is still held by this session.
        let sent = tokio::select! {
            sent = context.cancel_handle.cancel() => sent,
            () = context.patience.given_up() => Err(CoreError::CancelFailed("gave up".to_owned())),
        };
        match sent {
            Ok(CancelOutcome::Sent) => self.delivered = true,
            Ok(CancelOutcome::SessionClosed) => {
                self.error = Some("the session already released its connection".to_owned());
            }
            Err(error) => self.error = Some(error.to_string()),
        }
        // @NOTE: the drain clock starts after the cancel returns, so a slow cancel does not eat it.
        let now = Instant::now();
        self.drain_deadline = Some(now + context.drain_timeout);
        self.next_resend = now + CANCEL_RESEND_INTERVAL;
    }

    /// Re-sends the cancel while the statement is still draining.
    pub(super) async fn resend(&mut self, context: &CancelContext<'_>) {
        self.next_resend = Instant::now() + CANCEL_RESEND_INTERVAL;
        let Some(deadline) = self.drain_deadline else {
            return;
        };
        let sending = context.cancel_handle.cancel();
        let sending = tokio::time::timeout_at(deadline, sending);
        let sent = tokio::select! {
            sent = sending => sent,
            () = context.patience.given_up() => return,
        };
        match sent {
            Ok(Ok(CancelOutcome::Sent)) if !self.delivered => {
                self.delivered = true;
                self.error = None;
            }
            Ok(Err(error)) if !self.delivered => self.error = Some(error.to_string()),
            _ => {}
        }
    }
}

/// Where a statement stops and waits, or ends (docs/PROJECT.md 26.1).
pub(super) struct Portions<'a> {
    sink: &'a RowSink,
    /// Rows to deliver before stopping; `None` reads to the end.
    limit: Option<u64>,
    keeps_open: bool,
}

impl<'a> Portions<'a> {
    /// A statement that may write always runs to its end.
    pub(super) fn new(sink: &'a RowSink, clearly_read_only: bool) -> Self {
        let portion = sink
            .portion
            .as_ref()
            .map(|gate| gate.portion)
            .filter(|_| clearly_read_only);
        Self {
            sink,
            limit: portion.map(|portion| portion.rows),
            keeps_open: portion.is_some_and(|portion| portion.keep_open),
        }
    }

    /// For a driver that never keeps a statement open.
    pub(super) fn closing(mut self) -> Self {
        self.keeps_open = false;
        self
    }

    /// Called with each row in hand, so a result that ends at the portion is complete. Returns
    /// whether the row is wanted; past a portion this waits, and `token` becomes the one that
    /// cancels from then on.
    pub(super) async fn admit(
        &mut self,
        delivered: u64,
        token: &mut CancellationToken,
        cancel: &mut CancelState,
        context: &CancelContext<'_>,
    ) -> bool {
        let reached = self.limit.is_some_and(|limit| delivered >= limit);
        if !reached {
            return true;
        }
        let gate = self.sink.portion.as_ref().filter(|_| self.keeps_open);
        let Some(gate) = gate else {
            cancel.request(context, CancelReason::PortionEnd).await;
            return false;
        };
        if !send_or_cancel(self.sink, RowSinkMessage::Paused, token, cancel, context).await {
            return false;
        }
        match gate.wait().await {
            Resume::More { rows, token: next } => {
                *token = next;
                self.limit = Some(delivered.saturating_add(rows));
                true
            }
            Resume::End { token: next } => {
                *token = next;
                cancel.request(context, CancelReason::PortionEnd).await;
                false
            }
        }
    }
}

/// Sends one message, but keeps honouring the token while the sink is full.
/// Returns whether the message was actually delivered.
pub(super) async fn send_or_cancel(
    sink: &RowSink,
    message: RowSinkMessage,
    token: &CancellationToken,
    cancel: &mut CancelState,
    context: &CancelContext<'_>,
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
        () = token.cancelled() => {
            cancel.request(context, CancelReason::User).await;
            false
        }
    }
}

#[cfg(test)]
mod patience_tests {
    use super::*;

    fn settings(in_transaction: u64) -> SessionSettings {
        let patience = CancelPatience::default();
        patience.renew(Duration::from_secs(in_transaction));
        SessionSettings {
            read_only: false,
            limits: SessionLimits::default(),
            drain_timeout: Duration::from_secs(10),
            health_check_timeout: Duration::from_secs(5),
            patience,
        }
    }

    #[test]
    fn only_a_transaction_is_waited_for_longer() {
        let settings = settings(60);

        assert_eq!(settings.probe_limit(false), Duration::from_secs(5));
        assert_eq!(settings.drain_limit(false), Duration::from_secs(10));
        assert_eq!(settings.probe_limit(true), Duration::from_secs(60));
        assert_eq!(settings.drain_limit(true), Duration::from_secs(60));
    }

    #[test]
    fn a_setting_below_the_drivers_own_wait_does_not_shorten_it() {
        assert_eq!(settings(1).drain_limit(true), Duration::from_secs(10));
    }
}
