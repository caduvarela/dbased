//! Opening the Query History, and an entry of it in a new tab (docs/PROJECT.md 20.2).

use gpui::{Context, Window};
use gpui_component::WindowExt as _;

use super::Workspace;
use crate::{
    history_dialog,
    state::{HistoryRow, first_match},
};

impl Workspace {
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
            state.history_tab(entry.connection.clone(), cursor)
        });
        let panel = self.show_reopened(&editor, entry.sql.clone(), window, cx);
        if let Some(panel) = panel.filter(|_| cursor > 0) {
            panel.update(cx, |panel, cx| panel.reveal_cursor(window, cx));
        }
    }
}
