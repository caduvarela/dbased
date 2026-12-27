//! Opening the Query History, and an entry of it in a new tab (docs/PROJECT.md 20.2).

use gpui::{App, Context, Window};
use gpui_component::WindowExt as _;

use super::Workspace;
use crate::{
    discard_alert, history_dialog,
    state::{HistoryModel, HistoryRow, first_match},
};

impl Workspace {
    pub fn history<'a>(&self, cx: &'a App) -> &'a HistoryModel {
        &self.state.read(cx).history
    }

    pub fn open_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.open_history()
        });
        self.dispatch(commands, cx);
        let dialog = history_dialog::open(
            self.state.clone(),
            self.sink.clone(),
            cx.weak_entity(),
            window,
            cx,
        );
        self.history_dialog = dialog.downgrade();
    }

    /// The text in a new tab on the connection it ran on. It never runs and never connects.
    pub fn open_history_entry(
        &mut self,
        row: &HistoryRow,
        words: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entry = &row.entry;
        let cursor = first_match(&entry.sql, words).unwrap_or(0);
        let editor = self.state.update(cx, |state, _| {
            state.history_tab(entry.connection.clone(), cursor, entry.parameters.clone())
        });
        let panel = self.show_reopened(&editor, entry.sql.clone(), window, cx);
        if let Some(panel) = panel.filter(|_| cursor > 0) {
            panel.update(cx, |panel, cx| panel.reveal_cursor(window, cx));
        }
    }

    /// The setting's switch. Turning it off deletes every entry, so it says so first.
    pub fn ask_to_set_history_keeping(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if enabled {
            self.set_history_keeping(true, cx);
            return;
        }
        let workspace = cx.entity();
        discard_alert::confirm(
            crate::i18n::text("history.turn_off_title"),
            tr!("history.turn_off_explanation"),
            crate::i18n::text("history.turn_off_ok"),
            move |_, cx| {
                workspace.update(cx, |workspace, cx| {
                    workspace.set_history_keeping(false, cx);
                });
            },
            window,
            cx,
        );
    }

    fn set_history_keeping(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.set_history_keeping(enabled)
        });
        self.dispatch(commands, cx);
    }

    pub fn ask_to_clear_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = cx.entity();
        history_dialog::confirm_clearing(
            move |_, cx| {
                workspace.update(cx, |workspace, cx| {
                    let commands = workspace.state.update(cx, |state, _| state.clear_history());
                    workspace.dispatch(commands, cx);
                });
            },
            window,
            cx,
        );
    }
}
