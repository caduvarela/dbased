//! The fake's transaction modes (docs/PROJECT.md Part 27), over the same rules as the Core.

use std::time::SystemTime;

use dbased_sql::{
    Boundary, Dialect, Opens, Pending, opens_transaction, saved_unasked, transaction_boundary,
    transaction_effect, waits_to_be_saved,
};

use super::{FakeCore, failed};
use crate::{
    ErrorKind, Event, RequestId, SessionState, TabId, TransactionEnd, TransactionInfo,
    TransactionMode,
};

/// A tab's transaction and what was said about its mode.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Ledger {
    pub(super) mode: Option<TransactionMode>,
    allowed_commit: Option<u32>,
    open: Option<TransactionInfo>,
    opened_by_dbased: bool,
}

pub(super) fn opens(mode: TransactionMode) -> Opens {
    match mode {
        TransactionMode::Off => Opens::Never,
        TransactionMode::Smart => Opens::Writes,
        TransactionMode::Manual => Opens::Anything,
    }
}

impl Ledger {
    pub(super) fn is_aborted(&self) -> bool {
        self.open.is_some_and(|open| open.aborted)
    }

    fn state(&self) -> SessionState {
        match self.open {
            Some(open) if open.aborted => SessionState::TransactionAborted,
            Some(_) => SessionState::InTransaction,
            None => SessionState::Open,
        }
    }

    fn begin(&mut self, ours: bool) {
        self.opened_by_dbased = ours;
        self.open = Some(TransactionInfo {
            opened_at: SystemTime::now(),
            statements: 0,
            aborted: false,
        });
    }

    /// The events that say what changed since `before`.
    fn since(&self, before: Ledger, tab: TabId) -> Vec<Event> {
        let mut events = Vec::new();
        let state = self.state();
        if state != before.state() {
            events.push(Event::SessionStateChanged { tab, state });
        }
        if self.open != before.open {
            let transaction = self.open;
            events.push(Event::TransactionChanged { tab, transaction });
        }
        events
    }

    /// Opens what the mode asks for before `statement` runs.
    pub(super) fn before(
        &mut self,
        statement: &str,
        dialect: Dialect,
        mode: TransactionMode,
        tab: TabId,
    ) -> Vec<Event> {
        let before = *self;
        if self.open.is_none() && opens_transaction(statement, dialect, opens(mode)) {
            self.begin(true);
        }
        self.since(before, tab)
    }

    pub(super) fn succeeded(
        &mut self,
        statement: &str,
        dialect: Dialect,
        mode: TransactionMode,
        tab: TabId,
    ) -> Vec<Event> {
        let before = *self;
        let commits_by_itself = dialect == Dialect::MySql
            && transaction_effect(statement, dialect)
                == dbased_sql::TransactionEffect::CommitsFirst;
        match transaction_boundary(statement, dialect) {
            Some(Boundary::Begins) if self.open.is_none() || dialect == Dialect::MySql => {
                self.begin(false);
            }
            Some(Boundary::Chains) => self.begin(false),
            Some(Boundary::Ends) => self.open = None,
            _ if commits_by_itself => self.open = None,
            _ => {
                let waits = waits_to_be_saved(statement, dialect, opens(mode));
                if let Some(open) = &mut self.open {
                    // @NOTE: succeeding at all means the statement recovered the block.
                    open.aborted = false;
                    open.statements += u32::from(waits);
                }
            }
        }
        self.since(before, tab)
    }

    /// A statement failed: on Postgres that aborts the transaction.
    pub(super) fn failed(&mut self, dialect: Dialect, tab: TabId) -> Vec<Event> {
        let before = *self;
        if dialect == Dialect::Postgres
            && let Some(open) = &mut self.open
        {
            open.aborted = true;
        }
        self.since(before, tab)
    }

    /// The session ends with whatever is open.
    pub(super) fn discard(&mut self, tab: TabId) -> Vec<Event> {
        let Some(open) = self.open.take() else {
            return Vec::new();
        };
        let statements = open.statements;
        vec![
            Event::ChangesLost { tab, statements },
            Event::TransactionChanged {
                tab,
                transaction: None,
            },
        ]
    }

    /// The count to ask about before running `statements` on MySQL, unless it was allowed.
    /// Takes the allowance.
    pub(super) fn unasked_commit<'a>(
        &mut self,
        statements: impl Iterator<Item = &'a str>,
        dialect: Dialect,
        mode: TransactionMode,
    ) -> Option<u32> {
        let allowed = self.allowed_commit.take().unwrap_or(0);
        if mode == TransactionMode::Off && !self.opened_by_dbased {
            return None;
        }
        let pending = Pending {
            open: self.open.is_some(),
            statements: self.open.map_or(0, |open| open.statements),
        };
        saved_unasked(statements, dialect, opens(mode), pending).filter(|count| *count > allowed)
    }
}

impl FakeCore {
    /// Every `Commit` fails and keeps the transaction, as a constraint checked late would.
    pub fn with_failing_commit(mut self) -> Self {
        self.commits_fail = true;
        self
    }

    pub(super) fn set_transaction_mode(
        &mut self,
        tab: TabId,
        mode: Option<TransactionMode>,
    ) -> Vec<Event> {
        if let Some(state) = self.tabs.get_mut(&tab) {
            state.transaction.mode = mode;
        }
        Vec::new()
    }

    pub(super) fn allow_implicit_commit(&mut self, tab: TabId, statements: u32) -> Vec<Event> {
        if let Some(state) = self.tabs.get_mut(&tab) {
            state.transaction.allowed_commit = Some(statements);
        }
        Vec::new()
    }

    pub(super) fn end_transaction(
        &mut self,
        request: RequestId,
        tab: TabId,
        end: TransactionEnd,
    ) -> Vec<Event> {
        let Some(state) = self.tabs.get(&tab) else {
            return vec![failed(request, ErrorKind::UnknownTab, "unknown tab")];
        };
        if state.running.is_some() {
            let message = "the tab is already running";
            return vec![failed(request, ErrorKind::TabBusy, message)];
        }
        if state.transaction.open.is_none() {
            let message = "there is no open transaction";
            return vec![failed(request, ErrorKind::NoTransaction, message)];
        }
        let commits = end == TransactionEnd::Commit;
        if commits && state.transaction.is_aborted() {
            let message = "the transaction has failed; it can only be rolled back";
            return vec![failed(request, ErrorKind::TransactionAborted, message)];
        }
        let mut events = self.end_pause(tab);
        if commits && self.commits_fail {
            let message = "a constraint is violated";
            events.push(failed(request, ErrorKind::Database, message));
            return events;
        }
        if let Some(state) = self.tabs.get_mut(&tab) {
            let before = state.transaction;
            state.transaction.open = None;
            events.extend(state.transaction.since(before, tab));
        }
        events.push(Event::RequestCompleted { request });
        events
    }
}
