//! Closed tabs: kept with their text, and reopened with `Ctrl+Shift+T`.

use dbased_commands::SavedEditor;
use gpui::{Context, Entity, Window};

use super::closed_tab;
use crate::{
    editor_panel::{EditorPanel, EditorView},
    workspace::Workspace,
};

impl Workspace {
    /// Takes the text of a tab whose panel is about to go.
    pub(in crate::workspace) fn keep_closed(
        &mut self,
        panel: &Entity<EditorPanel>,
        cx: &mut Context<Self>,
    ) {
        if !self.session.started {
            return;
        }
        let (saved, text, view) = {
            let panel = panel.read(cx);
            (panel.saved_tab(), panel.tab_text(cx), panel.editor_view(cx))
        };
        let Some(closing) = self.state.update(cx, |state, _| state.take_closing(saved)) else {
            return;
        };
        let editor = SavedEditor {
            id: saved,
            connection: closing.connection,
            number: closing.number,
            anchor: view.anchor,
            cursor: view.cursor,
            scroll: view.scroll,
        };
        self.session
            .tracker
            .close(closed_tab(editor, text.to_shared()));
    }

    pub(in crate::workspace) fn has_closed_tabs(&self) -> bool {
        !self.session.tracker.closed().is_empty()
    }

    pub fn reopen_closed_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(closed) = self.session.tracker.reopen() else {
            return;
        };
        let (tab, commands) = self.state.update(cx, |state, cx| {
            cx.notify();
            state.reopen_tab(&closed.editor)
        });
        self.sync_panels(window, cx);
        self.dispatch(commands, cx);
        let Some(panel) = self.editor_for(tab, cx) else {
            return;
        };
        let view = EditorView {
            anchor: closed.editor.anchor,
            cursor: closed.editor.cursor,
            scroll: closed.editor.scroll,
        };
        panel.update(cx, |panel, cx| {
            panel.restore_content(closed.text, view, cx);
            panel.focus(window, cx);
        });
        self.observe_session(window, cx);
    }
}
