//! What the UI knows of the tabs' transactions (docs/PROJECT.md Part 27), free of GPUI.

use std::time::{Duration, Instant, SystemTime};

use dbased_commands::{ConnectionId, ErrorInfo, TabId, TransactionEnd, TransactionInfo};

use super::{ConnectionForm, PendingExecute};

const MINUTE: Duration = Duration::from_secs(60);

/// A tab's open transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenTransaction {
    pub info: TransactionInfo,
    /// When it opened on the UI's own clock, which tests can move. `None` until stamped.
    since: Option<Instant>,
}

impl OpenTransaction {
    pub fn new(info: TransactionInfo, previous: Option<OpenTransaction>) -> Self {
        let since = previous
            .filter(|previous| previous.info.opened_at == info.opened_at)
            .and_then(|previous| previous.since);
        Self { info, since }
    }

    /// Places the opening on the clock of `now`.
    pub fn stamp(&mut self, now: Instant) {
        if self.since.is_none() {
            let age = SystemTime::now()
                .duration_since(self.info.opened_at)
                .unwrap_or_default();
            self.since = Some(now.checked_sub(age).unwrap_or(now));
        }
    }

    /// How many whole minutes it has been open.
    pub fn minutes(&self, now: Instant) -> u64 {
        let since = self.since.unwrap_or(now);
        now.saturating_duration_since(since).as_secs() / MINUTE.as_secs()
    }

    /// When the minutes shown next change.
    pub fn next_minute(&self, now: Instant) -> Instant {
        let since = self.since.unwrap_or(now);
        let minutes = u32::try_from(self.minutes(now) + 1).unwrap_or(u32::MAX);
        since + MINUTE.saturating_mul(minutes)
    }
}

/// What the user asked for that releases sessions, waiting on their transactions.
#[derive(Debug, Clone)]
pub enum Departure {
    CloseTab(TabId),
    Disconnect(ConnectionId),
    Delete(ConnectionId),
    /// Saving settings that lead elsewhere.
    Save(Box<ConnectionForm>),
    Quit,
    /// Quitting to install a new version.
    Update,
}

/// A departure whose transactions are being committed or rolled back.
#[derive(Debug, Clone)]
pub struct Leaving {
    pub departure: Departure,
    pub end: TransactionEnd,
    pub pending: Vec<TabId>,
    /// One could not be ended, so nothing closes.
    pub failed: bool,
}

/// Something the user must see before it goes away.
#[derive(Debug, Clone)]
pub enum TransactionNotice {
    ChangesLost {
        tab: Option<String>,
        statements: u32,
    },
    EndFailed {
        tab: String,
        end: TransactionEnd,
        error: ErrorInfo,
        /// Whether the transaction is still there.
        still_open: bool,
    },
}

/// A run MySQL would answer by saving what waits, held until the user says.
#[derive(Debug, Clone)]
pub struct ImplicitQuestion {
    pub run: PendingExecute,
    pub statements: u32,
}
