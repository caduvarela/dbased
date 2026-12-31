//! User intents and Core events about transactions (docs/PROJECT.md Part 27). Nothing here
//! commits or rolls back without one of the intents.

use std::time::Instant;

use dbased_commands::{
    Command, ConnectionId, ErrorInfo, ErrorKind, ExecuteTarget, RequestId, TabId, TransactionEnd,
    TransactionInfo, TransactionMode,
};
use dbased_sql::{Opens, Pending, RunScope, saved_unasked, statements_in};

use super::UiState;
use crate::state::{
    Departure, ImplicitQuestion, Leaving, OpenTransaction, PendingExecute, TransactionNotice,
    tabs::{Activity, TabModel},
};

fn opens(mode: TransactionMode) -> Opens {
    match mode {
        TransactionMode::Off => Opens::Never,
        TransactionMode::Smart => Opens::Writes,
        TransactionMode::Manual => Opens::Anything,
    }
}

impl UiState {
    /// The mode the tab runs in: its own, else its connection's.
    pub fn tab_mode(&self, tab: TabId) -> TransactionMode {
        let Some(model) = self.tabs.get(tab) else {
            return TransactionMode::Off;
        };
        model
            .mode
            .unwrap_or_else(|| self.connection_mode(model.connection))
    }

    fn connection_mode(&self, connection: ConnectionId) -> TransactionMode {
        self.connections
            .get(connection)
            .map_or(TransactionMode::Off, |known| {
                known.settings.transaction_mode
            })
    }

    /// Changes this tab's mode only; it is not saved.
    pub fn set_tab_mode(&mut self, tab: TabId, mode: TransactionMode) -> Vec<Command> {
        let Some(model) = self.tabs.get(tab).filter(|tab| tab.unbound.is_none()) else {
            return Vec::new();
        };
        let own = (mode != self.connection_mode(model.connection)).then_some(mode);
        if let Some(model) = self.tabs.get_mut(tab) {
            model.mode = own;
        }
        vec![Command::SetTransactionMode { tab, mode: own }]
    }

    pub fn can_roll_back(&self, tab: TabId) -> bool {
        self.tabs
            .get(tab)
            .is_some_and(|tab| tab.transaction.is_some() && !tab.activity.is_busy())
    }

    pub fn can_commit(&self, tab: TabId) -> bool {
        self.can_roll_back(tab) && !self.tabs.get(tab).is_some_and(TabModel::is_aborted)
    }

    pub fn end_transaction(&mut self, tab: TabId, end: TransactionEnd) -> Vec<Command> {
        let allowed = match end {
            TransactionEnd::Commit => self.can_commit(tab),
            TransactionEnd::Rollback => self.can_roll_back(tab),
        };
        if !allowed {
            return Vec::new();
        }
        let request = self.ids.request();
        let Some(model) = self.tabs.get_mut(tab) else {
            return Vec::new();
        };
        model.activity = Activity::Running(request);
        model.ending = Some(end);
        vec![Command::EndTransaction { request, tab, end }]
    }

    pub(super) fn transaction_changed(&mut self, tab: TabId, info: Option<TransactionInfo>) {
        if let Some(model) = self.tabs.get_mut(tab) {
            model.transaction = info.map(|info| OpenTransaction::new(info, model.transaction));
        }
    }

    /// Starts the minutes of the transactions just heard of.
    pub fn stamp_transactions(&mut self, now: Instant) {
        for tab in self.tabs.iter_mut() {
            if let Some(transaction) = &mut tab.transaction {
                transaction.stamp(now);
            }
        }
    }

    /// Takes the end of an `EndTransaction`; false when `request` is not one.
    pub(super) fn transaction_ended(
        &mut self,
        request: RequestId,
        error: Option<&ErrorInfo>,
    ) -> bool {
        let Some(model) = self.tabs.by_request_mut(request) else {
            return false;
        };
        let Some(end) = model.ending.take() else {
            return false;
        };
        model.activity = Activity::Idle;
        let tab = model.id;
        let title = model.title.clone();
        let still_open = model.transaction.is_some();
        if let Some(leaving) = &mut self.leaving {
            leaving.pending.retain(|waiting| *waiting != tab);
            leaving.failed |= error.is_some();
        }
        match error {
            // @NOTE: the user cancelled it, so a line is enough.
            Some(error) if error.kind == ErrorKind::CommitCancelled => {
                self.show_notice(crate::i18n::error_message(error));
            }
            Some(error) => self.transaction_notices.push(TransactionNotice::EndFailed {
                tab: title,
                end,
                error: error.clone(),
                still_open,
            }),
            None => {}
        }
        true
    }

    /// The tabs whose transactions `departure` would end.
    pub fn tabs_at_stake(&self, departure: &Departure) -> Vec<TabId> {
        let covered = |tab: &TabModel| match departure {
            Departure::CloseTab(closing) => tab.id == *closing,
            Departure::Disconnect(connection) | Departure::Delete(connection) => {
                tab.connection == *connection
            }
            Departure::Save(form) => form.editing() == Some(tab.connection),
            Departure::Quit | Departure::Update => true,
        };
        self.tabs
            .iter()
            .filter(|tab| tab.in_transaction() && covered(tab))
            .map(|tab| tab.id)
            .collect()
    }

    /// Commit can be offered only while every one of them can be committed.
    pub fn commit_blocked(&self, tabs: &[TabId]) -> Option<&'static str> {
        let mut models = tabs.iter().filter_map(|tab| self.tabs.get(*tab));
        if models.clone().any(TabModel::is_aborted) {
            return Some("transaction.leave_aborted");
        }
        models
            .any(|tab| tab.activity.is_busy())
            .then_some("transaction.leave_running")
    }

    /// The user picked Commit or Roll back for a departure.
    pub fn begin_leaving(&mut self, departure: Departure, end: TransactionEnd) -> Vec<Command> {
        let tabs = self.tabs_at_stake(&departure);
        let mut commands = Vec::new();
        let mut pending = Vec::new();
        for tab in tabs {
            let sent = self.end_transaction(tab, end);
            if !sent.is_empty() {
                pending.push(tab);
                commands.extend(sent);
            }
        }
        self.leaving = Some(Leaving {
            departure,
            end,
            pending,
            failed: false,
        });
        commands
    }

    /// Stops what a departure is waiting for.
    pub fn cancel_leaving(&mut self) -> Vec<Command> {
        let pending = self
            .leaving
            .as_ref()
            .map_or_else(Vec::new, |leaving| leaving.pending.clone());
        pending
            .into_iter()
            .flat_map(|tab| self.cancel(tab))
            .collect()
    }

    /// The departure to carry out, or give up, once nothing is pending. Tabs still in a
    /// transaction then are running ones the user chose to roll back.
    pub fn take_finished_leaving(&mut self) -> Option<Leaving> {
        if !self.leaving.as_ref()?.pending.is_empty() {
            return None;
        }
        let leaving = self.leaving.take()?;
        if !leaving.failed {
            for tab in self.tabs_at_stake(&leaving.departure) {
                self.abandoned.insert(tab);
            }
        }
        Some(leaving)
    }

    /// Notes that the UI itself asked for this session to be released.
    pub(super) fn released(&mut self, tab: TabId) {
        self.releasing.insert(tab);
    }

    pub(super) fn released_connection(&mut self, connection: ConnectionId) {
        let tabs = self.tabs.iter().filter(|tab| tab.connection == connection);
        let tabs: Vec<TabId> = tabs.map(|tab| tab.id).collect();
        self.releasing.extend(tabs);
    }

    /// Nothing is said when the user caused it and no statement was waiting.
    pub(super) fn changes_lost(&mut self, tab: TabId, statements: u32) {
        let model = self.tabs.get(tab);
        let cancelling = model.is_some_and(|tab| matches!(tab.activity, Activity::Cancelling(_)));
        let asked = self.releasing.remove(&tab) || cancelling;
        if self.abandoned.remove(&tab) || (statements == 0 && asked) {
            return;
        }
        let tab = model.map(|tab| tab.title.clone());
        self.transaction_notices
            .push(TransactionNotice::ChangesLost { tab, statements });
    }

    /// How many waiting statements this run would save by itself (MySQL), so that one dialog
    /// can ask about that and about the writes. The Core decides; this only foretells.
    pub fn implicit_commit_count(
        &self,
        tab: TabId,
        script: &str,
        target: ExecuteTarget,
    ) -> Option<u32> {
        let model = self.tabs.get(tab)?;
        let open = model.transaction?;
        let dialect = self.tab_dialect(tab)?;
        let scope = match target {
            ExecuteTarget::All => RunScope::All,
            ExecuteTarget::Current { cursor } => RunScope::Current { cursor },
            ExecuteTarget::Selection { start, end } => RunScope::Selection { start, end },
        };
        let spans = statements_in(script, scope, dialect)?;
        let pending = Pending {
            open: true,
            statements: open.info.statements,
        };
        let texts = spans.into_iter().map(|span| span.text(script));
        saved_unasked(texts, dialect, opens(self.tab_mode(tab)), pending)
    }

    /// The Core refused a run until the user agrees to what it would save.
    pub(super) fn ask_about_implicit_commit(&mut self, run: PendingExecute, statements: u32) {
        self.implicit_question = Some(ImplicitQuestion { run, statements });
    }

    /// The same text again, with the agreement.
    pub fn run_allowing_commit(&mut self, question: ImplicitQuestion) -> Vec<Command> {
        let run = PendingExecute {
            allowed_commit: Some(question.statements),
            ..question.run
        };
        self.start_run(run)
    }
}
