//! Transaction actions, and what leaving with one open asks (docs/PROJECT.md Part 27).

use dbased_commands::{TransactionEnd, TransactionMode};
use gpui::{Context, InteractiveElement, Window};

use super::Workspace;
use crate::{
    actions::{
        CommitTransaction, RollbackTransaction, UseTransactionManual, UseTransactionOff,
        UseTransactionSmart,
    },
    leave_dialog,
    registry::ActionId,
    state::{Departure, ImplicitQuestion, Leaving},
    transaction_dialogs,
};

/// Which of this module's dialogs are on screen.
#[derive(Default)]
pub(super) struct TransactionDialogs {
    leaving: bool,
    notices: bool,
}

impl Workspace {
    pub(super) fn register_transaction_actions<E: InteractiveElement>(
        element: E,
        cx: &mut Context<Self>,
    ) -> E {
        element
            .on_action(cx.listener(|workspace, _: &CommitTransaction, _, cx| {
                workspace.end_active_transaction(TransactionEnd::Commit, cx);
            }))
            .on_action(cx.listener(|workspace, _: &RollbackTransaction, _, cx| {
                workspace.end_active_transaction(TransactionEnd::Rollback, cx);
            }))
            .on_action(cx.listener(|workspace, _: &UseTransactionOff, _, cx| {
                workspace.choose_mode(TransactionMode::Off, cx);
            }))
            .on_action(cx.listener(|workspace, _: &UseTransactionSmart, _, cx| {
                workspace.choose_mode(TransactionMode::Smart, cx);
            }))
            .on_action(cx.listener(|workspace, _: &UseTransactionManual, _, cx| {
                workspace.choose_mode(TransactionMode::Manual, cx);
            }))
    }

    fn end_active_transaction(&mut self, end: TransactionEnd, cx: &mut Context<Self>) {
        if self.state.read(cx).browses.active().is_some() {
            return;
        }
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            let tab = state.tabs.active_id();
            tab.map_or_else(Vec::new, |tab| state.end_transaction(tab, end))
        });
        self.dispatch(commands, cx);
    }

    fn choose_mode(&mut self, mode: TransactionMode, cx: &mut Context<Self>) {
        if self.state.read(cx).browses.active().is_some() {
            return;
        }
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            let tab = state.tabs.active_id();
            tab.map_or_else(Vec::new, |tab| state.set_tab_mode(tab, mode))
        });
        self.dispatch(commands, cx);
    }

    /// Whether the menu entry `id` is the mode of the tab on screen.
    pub(super) fn tab_mode_is(&self, id: ActionId, cx: &gpui::App) -> bool {
        let state = self.state.read(cx);
        let Some(tab) = state.tabs.active_id() else {
            return false;
        };
        let mode = match id {
            ActionId::TransactionOff => TransactionMode::Off,
            ActionId::TransactionSmart => TransactionMode::Smart,
            ActionId::TransactionManual => TransactionMode::Manual,
            _ => return false,
        };
        state.tab_mode(tab) == mode
    }

    /// Carries `departure` out at once, unless it has transactions to ask about.
    pub(super) fn leave(
        &mut self,
        departure: Departure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.read(cx).tabs_at_stake(&departure).is_empty() {
            self.depart(departure, window, cx);
        } else {
            self.ask_to_leave(departure, window, cx);
        }
    }

    /// One question at a time: a second request while one is open is dropped.
    pub(super) fn ask_to_leave(
        &mut self,
        departure: Departure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.transaction_dialogs.leaving || self.state.read(cx).leaving.is_some() {
            return;
        }
        self.transaction_dialogs.leaving = true;
        let notes = self.leave_notes(&departure, cx);
        let state = self.state.clone();
        let workspace = cx.entity();
        leave_dialog::open(workspace, state, departure, notes, window, cx);
    }

    /// What else the departure loses or does, above the list of transactions.
    fn leave_notes(&self, departure: &Departure, cx: &Context<Self>) -> String {
        let state = self.state.read(cx);
        match departure {
            Departure::CloseTab(_) | Departure::Disconnect(_) => String::new(),
            Departure::Save(_) => tr!("transaction.leave_save_why"),
            Departure::Delete(connection) => {
                let confirmation = state.delete_confirmation(*connection);
                confirmation.map_or_else(String::new, |confirmation| confirmation.message())
            }
            Departure::Quit => {
                let mut at_risk = state.work_at_risk(None);
                at_risk.unsaved_texts = self.texts_lost_by_quitting(cx);
                at_risk.consequence()
            }
            Departure::Update => {
                let mut at_risk = state.work_at_risk(None);
                at_risk.unsaved_texts = self.texts_lost_by_quitting(cx);
                let mut sentences = vec![at_risk.consequence()];
                sentences.extend(state.running_work());
                sentences.retain(|sentence| !sentence.is_empty());
                sentences.join(" ")
            }
        }
    }

    pub fn leave_chosen(
        &mut self,
        departure: Departure,
        end: TransactionEnd,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.begin_leaving(departure, end)
        });
        self.dispatch(commands, cx);
    }

    /// True when the dialog may close at once; otherwise what runs is cancelled first.
    pub fn cancel_leave(&mut self, cx: &mut Context<Self>) -> bool {
        if self.state.read(cx).leaving.is_none() {
            return true;
        }
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.cancel_leaving()
        });
        self.dispatch(commands, cx);
        false
    }

    /// The user closed the question without an answer.
    pub fn leave_dismissed(&mut self) {
        self.transaction_dialogs.leaving = false;
        self.asking_to_quit = false;
    }

    pub fn notices_seen(&mut self, cx: &mut Context<Self>) {
        self.transaction_dialogs.notices = false;
        self.state.update(cx, |state, cx| {
            state.transaction_notices.clear();
            cx.notify();
        });
    }

    pub fn run_allowing_commit(&mut self, question: ImplicitQuestion, cx: &mut Context<Self>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.run_allowing_commit(question)
        });
        self.dispatch(commands, cx);
    }

    /// Opens and closes what the state now asks for.
    pub(super) fn sync_transactions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let save = self
            .state
            .update(cx, |state, _| state.save_to_confirm.take());
        if let Some(form) = save {
            self.ask_to_leave(Departure::Save(form), window, cx);
        }
        let finished = self
            .state
            .update(cx, |state, _| state.take_finished_leaving());
        if let Some(leaving) = finished {
            self.finish_leaving(leaving, window, cx);
        }
        let question = self
            .state
            .update(cx, |state, _| state.implicit_question.take());
        if let Some(question) = question {
            transaction_dialogs::open_implicit(cx.entity(), question, window, cx);
        }
        self.show_notices(window, cx);
    }

    fn finish_leaving(&mut self, leaving: Leaving, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.transaction_dialogs.leaving) {
            gpui_component::WindowExt::close_dialog(window, cx);
        }
        if leaving.failed {
            self.asking_to_quit = false;
            return;
        }
        self.depart(leaving.departure, window, cx);
    }

    fn depart(&mut self, departure: Departure, window: &mut Window, cx: &mut Context<Self>) {
        match departure {
            Departure::CloseTab(tab) => self.close_tab_now(tab, window, cx),
            Departure::Disconnect(connection) => self.disconnect_now(connection, cx),
            Departure::Delete(connection) => self.delete_now(connection, cx),
            Departure::Save(form) => {
                let commands = self.state.update(cx, |state, cx| {
                    cx.notify();
                    state.save_connection_anyway(&form)
                });
                self.dispatch(commands, cx);
            }
            Departure::Quit => {
                if self.save_before_closing(window, cx) {
                    window.remove_window();
                }
            }
            Departure::Update => self.save_and_install(window, cx),
        }
    }

    fn show_notices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialogs = &self.transaction_dialogs;
        if dialogs.notices || dialogs.leaving {
            return;
        }
        if self.state.read(cx).transaction_notices.is_empty() {
            return;
        }
        self.transaction_dialogs.notices = true;
        transaction_dialogs::open_notices(cx.entity(), self.state.clone(), window, cx);
    }
}
