//! What a tab does with a result that has more rows: keeping its statement open, reading on,
//! ending the pause and running again (docs/PROJECT.md 26.1).

use std::collections::VecDeque;
use std::sync::Arc;

use dbased_commands::{Event, ResultId, ResultOutcome, ResultStatus, SessionState, TransactionEnd};
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until};
use tokio_util::sync::CancellationToken;

use super::statement::{Driven, OpenStatement};
use super::upkeep::{Next, after_sending};
use super::{
    Collector, MoreJob, ResultKind, TabActor, TabMessage, emit, failure_detail, failure_of,
    result_outcome,
};
use crate::drivers::is_time_limit;
use crate::{
    CloseReason, CoreError, Driver, Portion, Resume, Session, SessionHealth, StatementOutcome,
    StatementStatus, UserSql,
};

/// The statement kept open, and when it is given up.
pub(super) struct Paused {
    pub(super) open: OpenStatement,
    until: Instant,
}

impl Paused {
    fn result(&self) -> ResultId {
        self.open.collector.result
    }
}

impl TabActor {
    /// The next thing to do; the end of a pause or of a session nobody uses is one. `None` when
    /// the dispatcher is gone.
    pub(super) async fn next_message(
        &mut self,
        mailbox: &mut mpsc::UnboundedReceiver<TabMessage>,
    ) -> Option<TabMessage> {
        let wake = match &self.paused {
            Some(paused) => Some((paused.until, TabMessage::PauseExpired)),
            None => self.idle_until().map(|at| (at, TabMessage::IdleExpired)),
        };
        let Some((at, wake)) = wake else {
            return mailbox.recv().await;
        };
        tokio::select! {
            biased;
            message = mailbox.recv() => message,
            () = sleep_until(at) => Some(wake),
        }
    }

    pub(super) async fn pause(&mut self, open: OpenStatement, time: std::time::Duration) {
        let result = open.collector.result;
        let rows = open.collector.buffered;
        self.continuable.insert(result, open.collector.kind.clone());
        let until = Instant::now() + time;
        self.paused = Some(Paused { open, until });
        let outcome = ResultOutcome {
            status: ResultStatus::Paused,
            rows_received: rows,
            rows_affected: None,
            partial: true,
            error: None,
            cancel_error: None,
            failure: None,
            transaction_rolled_back: false,
        };
        emit(&self.events, Event::ResultFinished { result, outcome }).await;
    }

    /// Ends the pause, if there is one: cancelled outside a transaction, drained inside one.
    /// `hand` cancels that drain; an already cancelled one cancels at once.
    pub(super) async fn end_pause(&mut self, hand: CancellationToken) {
        let Some(paused) = self.paused.take() else {
            return;
        };
        let result = paused.result();
        let mut open = paused.open;
        let mut token = hand;
        loop {
            open.resume(Resume::End { token });
            match open.drive().await {
                // @NOTE: a driver does not pause again after `End`.
                Driven::Paused(again) => {
                    open = again;
                    token = CancellationToken::new();
                    token.cancel();
                }
                Driven::Ended {
                    session, executed, ..
                } => {
                    emit(&self.events, Event::PauseEnded { result }).await;
                    match executed {
                        Ok(outcome) => {
                            self.keep_or_close(session, outcome.session).await;
                        }
                        // @NOTE: a server that dropped the session ended the pause itself.
                        Err(error) => self.discard_session(session, &error).await,
                    }
                    break;
                }
            }
        }
        self.report_search_path().await;
    }

    /// Ends a pause while watching for what may cancel the drain: `stop`, which belongs to
    /// whoever waits for it now, and whatever arrives meanwhile.
    pub(super) async fn end_pause_listening(
        &mut self,
        stop: CancellationToken,
        mailbox: &mut mpsc::UnboundedReceiver<TabMessage>,
        backlog: &mut VecDeque<TabMessage>,
    ) {
        let hand = CancellationToken::new();
        let ending = self.end_pause(hand.clone());
        tokio::pin!(ending);
        let mut waiting: Option<CancellationToken> = None;
        loop {
            let next = waiting.clone().unwrap_or_default();
            tokio::select! {
                () = &mut ending => return,
                () = stop.cancelled(), if !hand.is_cancelled() => {
                    hand.cancel();
                }
                () = next.cancelled(), if waiting.is_some() && !hand.is_cancelled() => {
                    hand.cancel();
                }
                Some(message) = mailbox.recv() => {
                    match &message {
                        TabMessage::Execute { job, .. } => waiting = Some(job.token.clone()),
                        TabMessage::LoadMore { job, .. } => waiting = Some(job.token.clone()),
                        TabMessage::ReadContext { stop, .. } => waiting = Some(stop.clone()),
                        TabMessage::EndTransaction { job } => {
                            waiting = Some(job.token.clone());
                            if job.end == TransactionEnd::Rollback {
                                hand.cancel();
                            }
                        }
                        TabMessage::ReleaseSession { .. } | TabMessage::Close { .. } => {
                            hand.cancel();
                        }
                        _ => {}
                    }
                    backlog.push_back(message);
                }
            }
        }
    }

    pub(super) fn is_paused_on(&self, result: ResultId) -> bool {
        self.paused
            .as_ref()
            .is_some_and(|paused| paused.result() == result)
    }

    /// `Err` ends the request with `RequestFailed`.
    pub(super) async fn load_more(
        &mut self,
        job: &MoreJob,
        driver: &dyn Driver,
    ) -> Result<(), CoreError> {
        let kind = self.continuable.get(&job.result).cloned();
        let kind = kind.ok_or(CoreError::UnknownResult)?;
        self.idle_limit = job.idle;
        let loaded = self.results.row_count(job.result);
        let loaded = loaded.ok_or(CoreError::UnknownResult)?;
        let wanted = loaded.saturating_add(job.rows);
        if !self.is_paused_on(job.result) {
            return self.run_again(job, driver, kind, wanted).await;
        }
        let Some(paused) = self.paused.take() else {
            return Ok(());
        };
        let in_transaction = matches!(
            self.state,
            SessionState::InTransaction | SessionState::TransactionAborted
        );
        let token = job.token.clone();
        paused.open.resume(Resume::More {
            rows: job.rows,
            token,
        });
        match paused.open.drive().await {
            Driven::Paused(open) => self.pause(open, job.pause).await,
            Driven::Ended {
                collector,
                session,
                executed,
            } => {
                let lost = was_dropped(&executed);
                let timed_out = hit_time_limit(&executed);
                if (lost || timed_out) && !in_transaction && !job.token.is_cancelled() {
                    // @NOTE: the pause caused it, so it is not shown; running again is safe
                    // because only a plain read waits.
                    self.give_up_session(session, executed, lost).await;
                    let result = job.result;
                    emit(&self.events, Event::PauseEnded { result }).await;
                    return self.run_again(job, driver, kind, wanted).await;
                }
                self.finish_more(collector, session, executed).await;
            }
        }
        Ok(())
    }

    /// The session of a paused statement that failed for having waited.
    async fn give_up_session(
        &mut self,
        session: Box<dyn Session>,
        executed: Result<StatementOutcome, CoreError>,
        lost: bool,
    ) {
        match executed {
            Ok(outcome) if !lost => {
                self.keep_or_close(session, outcome.session).await;
            }
            _ => {
                let reason = CoreError::SessionClosed(CloseReason::ConnectionError);
                self.discard_session(session, &reason).await;
            }
        }
    }

    /// The end of a statement that was read on.
    async fn finish_more(
        &mut self,
        collector: Collector,
        session: Box<dyn Session>,
        executed: Result<StatementOutcome, CoreError>,
    ) {
        let result = collector.result;
        collector.report_failure().await;
        match executed {
            Ok(outcome) => {
                if outcome.status != StatementStatus::MoreRows {
                    self.continuable.remove(&result);
                }
                let finished = result_outcome(&outcome);
                emit(
                    &self.events,
                    Event::ResultFinished {
                        result,
                        outcome: finished,
                    },
                )
                .await;
                self.keep_or_close(session, outcome.session).await;
            }
            Err(error) => {
                let error = self.explain_loss(error);
                self.continuable.remove(&result);
                let outcome = ResultOutcome {
                    status: ResultStatus::Failed,
                    rows_received: collector.buffered,
                    rows_affected: None,
                    partial: true,
                    error: Some(failure_detail(&error)),
                    failure: failure_of(&error),
                    cancel_error: None,
                    transaction_rolled_back: false,
                };
                emit(&self.events, Event::ResultFinished { result, outcome }).await;
                self.discard_session(session, &error).await;
            }
        }
    }

    /// Reads `wanted` rows from a new run and replaces the result's rows with them. A run that
    /// fails or is cancelled leaves the old ones.
    async fn run_again(
        &mut self,
        job: &MoreJob,
        driver: &dyn Driver,
        kind: ResultKind,
        wanted: u64,
    ) -> Result<(), CoreError> {
        let replaced = self.check_session(&job.token, Next::PLAIN_READ).await?;
        if job.token.is_cancelled() {
            return Ok(());
        }
        let sql = UserSql::for_run(&kind.statement, self.dialect, &kind.parameters)?;
        self.ensure_session(driver).await?;
        if replaced {
            self.report_replaced().await;
        }
        self.leave_trace(&kind.statement, self.dialect);
        let Some(session) = self.session.take() else {
            return Err(CoreError::Internal("the tab has no session".to_owned()));
        };
        let dialect = self.dialect;
        let mut session = self
            .open_transaction_for(session, &kind.statement, dialect, job.mode)
            .await?;
        session.set_limits(job.limits.within(driver.session_limits()));
        let portion = Portion {
            rows: wanted,
            keep_open: !job.pause.is_zero(),
            pause: job.pause,
        };
        let collector = Collector::staged(
            self.events.clone(),
            self.results.clone(),
            self.owner(),
            job.result,
            kind,
        );
        let text = Arc::clone(&collector.kind.statement);
        let open = OpenStatement::new(session, sql, portion, job.token.clone(), collector);
        match open.drive().await {
            Driven::Paused(mut open) => {
                self.count_statement(&text, dialect, job.mode, None);
                self.report_transaction().await;
                open.collector.commit().await?;
                self.pause(open, job.pause).await;
            }
            Driven::Ended {
                mut collector,
                session,
                executed,
            } => {
                let outcome = match executed {
                    Ok(outcome) => outcome,
                    Err(error) => {
                        let error = after_sending(self.explain_loss(error));
                        self.discard_session(session, &error).await;
                        return Err(error);
                    }
                };
                self.count_statement(&text, dialect, job.mode, Some(&outcome));
                self.keep_or_close(session, outcome.session).await;
                self.report_transaction().await;
                match outcome.status {
                    StatementStatus::Cancelled => {}
                    StatementStatus::Failed => return Err(statement_error(outcome)),
                    status => {
                        collector.commit().await?;
                        if status != StatementStatus::MoreRows {
                            self.continuable.remove(&job.result);
                        }
                        let result = job.result;
                        let outcome = result_outcome(&outcome);
                        emit(&self.events, Event::ResultFinished { result, outcome }).await;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Whether the server let go of the session while the statement was paused.
fn was_dropped(executed: &Result<StatementOutcome, CoreError>) -> bool {
    match executed {
        Err(_) => true,
        Ok(outcome) => {
            outcome.status == StatementStatus::Failed
                && (outcome.session == SessionHealth::Closed(CloseReason::ConnectionError)
                    || outcome
                        .server_error
                        .as_ref()
                        .is_some_and(|error| error.sqlstate == "25P04"))
        }
    }
}

fn hit_time_limit(executed: &Result<StatementOutcome, CoreError>) -> bool {
    let Ok(outcome) = executed else {
        return false;
    };
    outcome.status == StatementStatus::Failed
        && outcome.server_error.as_ref().is_some_and(is_time_limit)
}

fn statement_error(outcome: StatementOutcome) -> CoreError {
    match outcome.server_error {
        Some(error) => CoreError::Database(error),
        None => CoreError::Internal("the statement failed with no error".to_owned()),
    }
}
