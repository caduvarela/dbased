//! A tab's transaction (docs/PROJECT.md Part 27): opening it before a statement, saying what
//! waits, and ending it on the user's word only.

use std::time::SystemTime;

use dbased_commands::{
    Event, RequestId, SessionState, TransactionEnd, TransactionInfo, TransactionMode,
};
use dbased_sql::{
    Boundary, Dialect, Opens, Pending, TransactionEffect, first_keyword, opens_transaction,
    saved_unasked, transaction_boundary, transaction_effect, waits_to_be_saved,
};
use tokio_util::sync::CancellationToken;

use super::{PendingExecute, TabActor, emit};
use crate::service::error_info::error_info;
use crate::{
    ControlReport, CoreError, Session, SessionHealth, StatementOutcome, StatementStatus,
    TransactionControl,
};

/// The open transaction, as far as the tab knows.
#[derive(Debug, Clone, Copy)]
pub(super) struct Waiting {
    info: TransactionInfo,
    opened_by_dbased: bool,
}

impl Waiting {
    fn new(opened_by_dbased: bool) -> Self {
        Self {
            info: TransactionInfo {
                opened_at: SystemTime::now(),
                statements: 0,
                aborted: false,
            },
            opened_by_dbased,
        }
    }
}

/// An accepted `EndTransaction`.
pub(crate) struct EndJob {
    pub(crate) request: RequestId,
    pub(crate) end: TransactionEnd,
    /// Cancels the drain of a paused result before a commit.
    pub(crate) token: CancellationToken,
}

fn opens(mode: TransactionMode) -> Opens {
    match mode {
        TransactionMode::Off => Opens::Never,
        TransactionMode::Smart => Opens::Writes,
        TransactionMode::Manual => Opens::Anything,
    }
}

impl TabActor {
    /// Follows the session's state: `set_state` is where every change of it passes.
    pub(super) async fn follow_transaction(&mut self, state: SessionState) {
        match state {
            SessionState::InTransaction | SessionState::TransactionAborted => {
                let waiting = self.waiting.get_or_insert_with(|| Waiting::new(false));
                waiting.info.aborted = state == SessionState::TransactionAborted;
            }
            SessionState::Open => self.waiting = None,
            // @NOTE: the session is gone and nobody committed or rolled back.
            SessionState::NotOpen | SessionState::Reset { .. } => {
                if let Some(waiting) = self.waiting.take() {
                    let tab = self.tab;
                    let statements = waiting.info.statements;
                    emit(&self.events, Event::ChangesLost { tab, statements }).await;
                }
            }
        }
    }

    pub(super) async fn report_transaction(&mut self) {
        let transaction = self.waiting.map(|waiting| waiting.info);
        if transaction == self.reported_transaction {
            return;
        }
        self.reported_transaction = transaction;
        let tab = self.tab;
        emit(&self.events, Event::TransactionChanged { tab, transaction }).await;
    }

    /// Refuses a script that would save the waiting statements without the user saying so
    /// (MySQL). Before anything runs, so a refusal changes nothing.
    pub(super) fn check_unasked_commit(&self, job: &PendingExecute) -> Result<(), CoreError> {
        let opened_by_dbased = self.waiting.is_some_and(|waiting| waiting.opened_by_dbased);
        if job.mode == TransactionMode::Off && !opened_by_dbased {
            return Ok(());
        }
        let statements = job
            .plan
            .iter()
            .filter_map(|span| job.script.get(span.start..span.end));
        let pending = Pending {
            open: self.waiting.is_some(),
            statements: self.waiting.map_or(0, |waiting| waiting.info.statements),
        };
        match saved_unasked(statements, job.dialect, opens(job.mode), pending) {
            Some(count) if count > job.allowed_commit.unwrap_or(0) => {
                Err(CoreError::ImplicitCommit(count))
            }
            _ => Ok(()),
        }
    }

    /// Opens a transaction just before `text`, when the mode asks for one. On `Err` the
    /// statement must not run; the session is kept unless it is gone.
    pub(super) async fn open_transaction_for(
        &mut self,
        mut session: Box<dyn Session>,
        text: &str,
        dialect: Dialect,
        mode: TransactionMode,
    ) -> Result<Box<dyn Session>, CoreError> {
        if self.waiting.is_some() || !opens_transaction(text, dialect, opens(mode)) {
            return Ok(session);
        }
        match session.control(TransactionControl::Begin).await {
            Ok(ControlReport { error: None, .. }) => {
                self.observe(TransactionControl::Begin.sql(dialect), dialect, true);
                self.waiting = Some(Waiting::new(true));
                self.set_state(SessionState::InTransaction).await;
                Ok(session)
            }
            Ok(ControlReport {
                session: health,
                error: Some(error),
            }) => {
                self.keep_or_close(session, health).await;
                Err(CoreError::Database(error))
            }
            Err(error) => {
                self.discard_session(session, &error).await;
                Err(error)
            }
        }
    }

    /// Counts a statement that was sent. Call before the session's new state is applied.
    pub(super) fn count_statement(
        &mut self,
        text: &str,
        dialect: Dialect,
        mode: TransactionMode,
        outcome: Option<&StatementOutcome>,
    ) {
        if self.waiting.is_none() {
            return;
        }
        // @NOTE: a cancelled one may have taken effect unless the server aborted the block,
        // and a failed procedure may leave the writes it made before failing.
        let ran = outcome.is_none_or(|outcome| match outcome.status {
            StatementStatus::Failed => {
                matches!(first_keyword(text, dialect).as_str(), "call" | "execute")
            }
            StatementStatus::Cancelled => outcome.session != SessionHealth::TransactionAborted,
            _ => true,
        });
        let begins_anew = match transaction_boundary(text, dialect) {
            Some(Boundary::Begins) => dialect == Dialect::MySql,
            Some(Boundary::Chains) => true,
            _ => false,
        };
        let commits_first = transaction_effect(text, dialect) == TransactionEffect::CommitsFirst;
        let Some(waiting) = &mut self.waiting else {
            return;
        };
        if ran && begins_anew {
            *waiting = Waiting::new(false);
            return;
        }
        if ran && !commits_first && waits_to_be_saved(text, dialect, opens(mode)) {
            waiting.info.statements = waiting.info.statements.saturating_add(1);
        }
    }

    pub(super) async fn end_transaction(&mut self, job: EndJob) {
        let request = job.request;
        let terminal = match self.try_end_transaction(&job).await {
            Ok(()) => Event::RequestCompleted { request },
            Err(error) => Event::RequestFailed {
                request,
                error: error_info(&error),
            },
        };
        if std::mem::take(&mut self.schema_may_have_changed) {
            let connection = self.connection;
            emit(&self.events, Event::MetadataInvalidated { connection }).await;
        }
        self.report_search_path().await;
        self.running.finish();
        emit(&self.events, terminal).await;
    }

    async fn try_end_transaction(&mut self, job: &EndJob) -> Result<(), CoreError> {
        let waiting = self.waiting.ok_or(CoreError::NoTransaction)?;
        let commits = job.end == TransactionEnd::Commit;
        if commits && waiting.info.aborted {
            return Err(CoreError::TransactionAborted);
        }
        // @NOTE: a rollback undoes the paused statement too, so there is nothing to drain.
        let hand = if commits {
            job.token.clone()
        } else {
            let at_once = CancellationToken::new();
            at_once.cancel();
            at_once
        };
        self.end_pause(hand).await;
        // @NOTE: cancelling a drain aborts a Postgres transaction, so nothing is committed.
        if commits && job.token.is_cancelled() {
            return Err(CoreError::CommitCancelled);
        }
        let Some(session) = self.session.take() else {
            return lost_before(commits);
        };
        let session = if commits {
            self.check_before_commit(session).await?
        } else {
            session
        };
        let control = if commits {
            TransactionControl::Commit
        } else {
            TransactionControl::Rollback
        };
        self.send_end(session, control).await
    }

    /// A connection already gone is told apart here from one lost during the commit, and a
    /// transaction the drain has aborted is not committed.
    async fn check_before_commit(
        &mut self,
        mut session: Box<dyn Session>,
    ) -> Result<Box<dyn Session>, CoreError> {
        match session.health_check().await {
            Ok(SessionHealth::Closed(reason)) => {
                let lost = CoreError::SessionClosed(reason);
                self.discard_session(session, &lost).await;
                Err(CoreError::TransactionLost)
            }
            Ok(SessionHealth::TransactionAborted) => {
                self.keep_or_close(session, SessionHealth::TransactionAborted)
                    .await;
                Err(CoreError::TransactionAborted)
            }
            Ok(_) => Ok(session),
            Err(error) => {
                self.discard_session(session, &error).await;
                Err(CoreError::TransactionLost)
            }
        }
    }

    async fn send_end(
        &mut self,
        mut session: Box<dyn Session>,
        control: TransactionControl,
    ) -> Result<(), CoreError> {
        let commits = control == TransactionControl::Commit;
        let dialect = self.dialect;
        let report = match session.control(control).await {
            Ok(report) => report,
            Err(error) => {
                // @NOTE: not reported as lost: after a commit nobody knows, and after a
                // rollback the changes are gone as asked.
                self.waiting = None;
                self.discard_session(session, &error).await;
                return match commits {
                    true => Err(CoreError::CommitUnknown),
                    false => Ok(()),
                };
            }
        };
        self.observe(control.sql(dialect), dialect, report.error.is_none());
        self.keep_or_close(session, report.session).await;
        match report.error {
            None => Ok(()),
            Some(error) if commits && self.waiting.is_none() => {
                Err(CoreError::CommitRolledBack(error))
            }
            Some(error) => Err(CoreError::Database(error)),
        }
    }
}

/// The drain or an earlier step found the session gone.
fn lost_before(commits: bool) -> Result<(), CoreError> {
    match commits {
        true => Err(CoreError::TransactionLost),
        false => Ok(()),
    }
}
