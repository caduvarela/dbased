//! A tab's session between runs: letting go of one nobody needs, and finding out that one is
//! gone before anything is sent to it (docs/PROJECT.md Part 31).

use std::time::{Duration, SystemTime};

use dbased_commands::{Event, SessionResetReason, SessionState};
use dbased_sql::{Dialect, SessionTrace, session_trace};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{TabActor, emit};
use crate::{CloseReason, CoreError};

/// A session used this recently is not asked whether it is alive: the question costs a round
/// trip, and connections are lost while nobody uses them.
const TRUSTED_FOR: Duration = Duration::from_secs(5);

/// When the session was last used, on two clocks: the steady one stands still while the
/// computer sleeps, and the other one can be set back.
pub(super) struct LastUse {
    steady: Instant,
    wall: SystemTime,
}

impl LastUse {
    pub(super) fn now() -> Self {
        Self {
            steady: Instant::now(),
            wall: SystemTime::now(),
        }
    }

    fn elapsed(&self) -> Duration {
        let wall = self.wall.elapsed().unwrap_or_default();
        self.steady.elapsed().max(wall)
    }
}

/// What is about to run on the session.
#[derive(Clone, Copy)]
pub(super) struct Next {
    pub(super) only_reads: bool,
    /// It asks about the statement before it: `ROW_COUNT()`.
    pub(super) reads_the_one_before: bool,
}

impl Next {
    pub(super) const PLAIN_READ: Self = Self {
        only_reads: true,
        reads_the_one_before: false,
    };
    /// Settings would be taken over from the session, so they must not be gone unnoticed.
    pub(super) const CONTEXT: Self = Self {
        only_reads: false,
        reads_the_one_before: false,
    };
}

/// What the user loses with a session.
#[derive(Clone, Copy)]
struct Held {
    transaction: bool,
    trace: SessionTrace,
}

impl TabActor {
    pub(super) fn leave_trace(&mut self, text: &str, dialect: Dialect) {
        self.trace_left = self.trace_left.max(session_trace(text, dialect));
    }

    fn held(&self) -> Held {
        Held {
            transaction: self.waiting.is_some(),
            trace: self.trace_left,
        }
    }

    /// When a session that holds nothing for the user is closed.
    pub(super) fn idle_until(&self) -> Option<Instant> {
        let holds_nothing = self.session.is_some()
            && self.state == SessionState::Open
            && self.waiting.is_none()
            && self.trace_left == SessionTrace::Nothing;
        // @NOTE: a file has no server to spare.
        if !holds_nothing || self.dialect == Dialect::Sqlite {
            return None;
        }
        Some(self.last_use.steady + self.idle_limit?)
    }

    /// Ends the pause and makes sure that the session, if there is one, still reaches the
    /// server. `true` means it was gone and nothing was sent: the caller opens another and
    /// says so. `Err` means the user has to decide first.
    pub(super) async fn check_session(
        &mut self,
        token: &CancellationToken,
        next: Next,
    ) -> Result<bool, CoreError> {
        let held = self.held();
        let was_paused = self.paused.is_some();
        self.end_pause(token.clone()).await;
        if token.is_cancelled() {
            return Ok(false);
        }
        let gone = match was_paused {
            true => self.session.is_none(),
            // @NOTE: the question itself would change what `ROW_COUNT()` answers.
            false => !next.reads_the_one_before && self.is_gone().await,
        };
        if gone {
            self.give_up_lost(held, next.only_reads).await?;
        }
        Ok(gone)
    }

    async fn is_gone(&mut self) -> bool {
        if self.last_use.elapsed() < TRUSTED_FOR {
            return false;
        }
        let Some(mut session) = self.session.take() else {
            return false;
        };
        if session.is_alive().await {
            self.session = Some(session);
            return false;
        }
        session.close().await;
        true
    }

    async fn give_up_lost(&mut self, held: Held, only_reads: bool) -> Result<(), CoreError> {
        self.forget_session_facts();
        // @NOTE: a write under a lost `USE` or `search_path` could change another table.
        let unsafe_anew = held.trace == SessionTrace::Settings && !only_reads;
        if !held.transaction && !unsafe_anew {
            self.set_state(SessionState::NotOpen).await;
            return Ok(());
        }
        let reason = SessionResetReason::ConnectionError;
        self.set_state(SessionState::Reset { reason }).await;
        Err(match held.transaction {
            true => CoreError::TransactionLost,
            false => CoreError::SessionSettingsLost,
        })
    }

    /// Says that what follows runs on another session than the one before.
    // @NOTE: takes `&mut self` because the actor holds a non-Sync session.
    pub(super) async fn report_replaced(&mut self) {
        let tab = self.tab;
        emit(&self.events, Event::SessionReplaced { tab }).await;
    }
}

/// Once a statement was sent nobody can tell how far it got, whatever the driver saw of the
/// connection. A lost tunnel keeps its own error, which says why (docs/PROJECT.md 28.6).
pub(super) fn after_sending(error: CoreError) -> CoreError {
    match error {
        CoreError::Connection(_) | CoreError::SessionClosed(CloseReason::ConnectionError) => {
            CoreError::LostWhileRunning
        }
        other => other,
    }
}
