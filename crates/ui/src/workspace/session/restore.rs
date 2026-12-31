//! Bringing back the last session before the first frame (docs/PROJECT.md 18.4). Nothing
//! connects: tabs are bound when the list of connections arrives.

use std::{collections::HashMap, sync::Arc};

use dbased_commands::{RestoredSession, SavedTab, SavedTabId, SessionLayout, SessionNotice};
use gpui::{Context, Window, px};
use gpui_component::dock::{DockPlacement, PanelId};

use super::closed_tab;
use crate::{
    editor_panel::EditorView,
    state::SessionTracker,
    workspace::{EXPLORER_MAX_WIDTH, EXPLORER_MIN_WIDTH, Workspace},
};

impl Workspace {
    /// Restores what the Core read and starts saving. Call it once, before any event.
    pub fn restore_session(
        &mut self,
        restored: RestoredSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let RestoredSession {
            layout,
            texts,
            notices,
            saving,
        } = restored;
        let texts: HashMap<SavedTabId, Arc<str>> = texts
            .into_iter()
            .map(|text| (text.tab, text.text))
            .collect();
        self.session.started = true;
        self.session.tracker = SessionTracker::new(saving);
        let limits = self.state.read(cx).limits;
        self.session.tracker.set_limits(limits);
        self.restore_sizes(&layout, window, cx);
        self.restore_closed(&layout, &texts, cx);
        self.restore_tabs(&layout, &texts, window, cx);
        self.state.update(cx, |state, cx| {
            state.restore_expanded(layout.expanded.clone());
            for folder in &layout.closed_folders {
                state.explorer.set_folder_open(*folder, false);
            }
            cx.notify();
        });
        self.report_session(&notices, cx);
        let failed = notices
            .iter()
            .any(|notice| matches!(notice, SessionNotice::NotSaving { .. }));
        let held: Vec<SavedTabId> = if failed {
            Vec::new()
        } else {
            texts.keys().copied().collect()
        };
        let shown = self.session_layout(window, cx);
        self.session.tracker.restored(layout, held);
        // @NOTE: what differs from the files only because of restoring is not a change.
        self.session.tracker.restored_view(shown);
    }

    fn restore_sizes(
        &mut self,
        layout: &SessionLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.explorer_shown = layout.explorer.open;
        let viewer = layout.viewer;
        self.state.update(cx, |state, cx| {
            state.viewer.open = viewer.open;
            if viewer.size > 0.0 {
                state.viewer.width = viewer.size;
            }
            cx.notify();
        });
        if layout.explorer.size > 0.0 {
            self.session.explorer_width = layout
                .explorer
                .size
                .clamp(EXPLORER_MIN_WIDTH, EXPLORER_MAX_WIDTH);
        }
        if layout.results.size > 0.0 {
            self.session.results_height = layout.results.size;
            let height = px(layout.results.size);
            self.dock.update(cx, |dock, cx| {
                dock.set_dock_size(DockPlacement::Bottom, height, window, cx);
            });
        }
    }

    fn restore_closed(
        &mut self,
        layout: &SessionLayout,
        texts: &HashMap<SavedTabId, Arc<str>>,
        cx: &mut Context<Self>,
    ) {
        for editor in layout.closed.iter().rev() {
            self.state
                .update(cx, |state, _| state.reserve_saved_tab(editor.id));
            let text = texts.get(&editor.id).cloned().unwrap_or_default();
            self.session.tracker.close(closed_tab(editor.clone(), text));
        }
    }

    fn restore_tabs(
        &mut self,
        layout: &SessionLayout,
        texts: &HashMap<SavedTabId, Arc<str>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut active = None;
        for (index, tab) in layout.tabs.iter().enumerate() {
            let panel = match tab {
                SavedTab::Editor(editor) => {
                    let id = self
                        .state
                        .update(cx, |state, _| state.restore_editor(editor));
                    self.add_editor(id, window, cx);
                    let Some(panel) = self.editor_for(id, cx) else {
                        continue;
                    };
                    let text = texts.get(&editor.id).cloned().unwrap_or_default();
                    let view = EditorView {
                        anchor: editor.anchor,
                        cursor: editor.cursor,
                        scroll: editor.scroll,
                    };
                    panel.update(cx, |panel, cx| panel.restore_content(text, view, cx));
                    PanelId::from(panel.entity_id())
                }
                SavedTab::Browse { connection, table } => {
                    let id = self.state.update(cx, |state, _| {
                        state.restore_browse(connection.clone(), table.clone())
                    });
                    self.add_browse(id, window, cx);
                    let Some(panel) = self.browse_panel(id, cx) else {
                        continue;
                    };
                    PanelId::from(panel.entity_id())
                }
            };
            if layout.active == Some(index) || active.is_none() {
                active = Some(panel);
            }
        }
        if let Some(panel) = active {
            self.show_restored(panel, window, cx);
        }
    }

    fn show_restored(&mut self, panel: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        self.dock
            .update(cx, |dock, cx| dock.select_panel(panel, window, cx));
        let editor = self
            .editors
            .iter()
            .find(|editor| PanelId::from(editor.entity_id()) == panel)
            .cloned();
        if let Some(editor) = editor {
            let tab = editor.read(cx).tab();
            self.state.update(cx, |state, cx| {
                state.tabs.set_active(tab);
                state.browses.clear_active();
                cx.notify();
            });
            editor.update(cx, |editor, cx| editor.focus(window, cx));
        }
        let browse = self
            .browses
            .iter()
            .find(|browse| PanelId::from(browse.entity_id()) == panel)
            .cloned();
        if let Some(browse) = browse {
            let id = browse.read(cx).browse();
            self.state.update(cx, |state, cx| {
                state.browses.set_active(id);
                cx.notify();
            });
            browse.update(cx, |browse, cx| browse.focus(window, cx));
        }
        self.sync_bottom_dock(window, cx);
    }
}
