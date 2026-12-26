//! Closed tabs, kept with their text.

use dbased_commands::SavedEditor;
use gpui::{Context, Entity};

use super::closed_tab;
use crate::{editor_panel::EditorPanel, workspace::Workspace};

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
}
