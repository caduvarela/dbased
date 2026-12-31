//! Bringing back the last session before the first frame (docs/PROJECT.md 18.4). Nothing
//! connects: tabs are bound when the list of connections arrives.

use std::{collections::HashMap, sync::Arc};

use dbased_commands::{
    RestoredSession, SavedPane, SavedTab, SavedTabId, SessionLayout, SessionNotice,
};
use gpui::{Context, Window, px, size};
use gpui_component::dock::{BasePanelView, DockPlacement, PanelId, panel_handle};

use super::{closed_tab, panes::dock_layout};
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
        let panels: Vec<Arc<dyn BasePanelView>> = layout
            .tabs
            .iter()
            .map(|tab| self.restore_panel(tab, texts, window, cx))
            .collect();
        // @NOTE: an arrangement that does not fit costs the splits, never a tab.
        let panes = layout
            .panes
            .as_ref()
            .filter(|panes| panes.fits(panels.len()));
        let active = layout
            .active
            .and_then(|index| panels.get(index))
            .or_else(|| panels.first())
            .map(|panel| panel.panel_id(cx));
        match panes {
            Some(panes) => self.restore_splits(panes, &panels, window, cx),
            None => {
                for panel in panels {
                    self.add_to_center(panel, window, cx);
                }
            }
        }
        let Some(active) = active else {
            return;
        };
        self.show_restored(active, window, cx);
        if panes.is_some() {
            // @NOTE: each group tells its tab on screen that it is active, a moment later and in
            // no useful order, so the one that was active is shown again after that.
            cx.spawn_in(window, async move |this, cx| {
                this.update_in(cx, |workspace, window, cx| {
                    workspace.show_restored(active, window, cx);
                })
                .ok();
            })
            .detach();
        }
    }

    /// The panel of one saved tab, not in the dock yet.
    fn restore_panel(
        &mut self,
        tab: &SavedTab,
        texts: &HashMap<SavedTabId, Arc<str>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Arc<dyn BasePanelView> {
        match tab {
            SavedTab::Editor(editor) => {
                let id = self
                    .state
                    .update(cx, |state, _| state.restore_editor(editor));
                let panel = self.new_editor(id, window, cx);
                let text = texts.get(&editor.id).cloned().unwrap_or_default();
                let view = EditorView {
                    anchor: editor.anchor,
                    cursor: editor.cursor,
                    scroll: editor.scroll,
                };
                panel.update(cx, |panel, cx| panel.restore_content(text, view, cx));
                panel_handle(panel)
            }
            SavedTab::Browse { connection, table } => {
                let id = self.state.update(cx, |state, _| {
                    state.restore_browse(connection.clone(), table.clone())
                });
                panel_handle(self.new_browse(id, window, cx))
            }
        }
    }

    fn restore_splits(
        &mut self,
        panes: &SavedPane,
        panels: &[Arc<dyn BasePanelView>],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // @NOTE: close to the real area, so that the first frame hardly differs from the next.
        let viewport = window.viewport_size();
        let explorer = if self.explorer_shown {
            self.session.explorer_width
        } else {
            0.0
        };
        let extent = size(
            (viewport.width - px(explorer)).max(px(1.0)),
            (viewport.height - px(self.session.results_height)).max(px(1.0)),
        );
        let arrangement = dock_layout(panes, panels, extent, cx);
        self.dock
            .update(cx, |dock, cx| dock.set_center(arrangement, window, cx));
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
