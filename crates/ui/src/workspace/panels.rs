//! Keeps the dock's panels matching the UI state, and finds them.

use dbased_commands::{BrowseId, ConnectionId, ResultId, TabId};
use gpui::{App, AppContext as _, Context, Entity, Window, px};
use gpui_component::dock::{DockPlacement, PanelId, panel_handle};

use super::Workspace;
use crate::{
    browse_panel::BrowsePanel,
    editor_panel::{EditorPanel, EditorPanelEvent},
    results_panel::ResultPanel,
};

impl Workspace {
    pub fn editor_for(&self, tab: TabId, cx: &App) -> Option<Entity<EditorPanel>> {
        self.editors
            .iter()
            .find(|editor| editor.read(cx).tab() == tab)
            .cloned()
    }

    pub fn result_panel(&self, result: ResultId, cx: &App) -> Option<Entity<ResultPanel>> {
        self.results
            .iter()
            .find(|panel| panel.read(cx).result() == result)
            .cloned()
    }

    pub fn browse_panel(&self, browse: BrowseId, cx: &App) -> Option<Entity<BrowsePanel>> {
        self.browses
            .iter()
            .find(|panel| panel.read(cx).browse() == browse)
            .cloned()
    }

    pub(super) fn browse_panel_of_result(
        &self,
        result: ResultId,
        cx: &App,
    ) -> Option<Entity<BrowsePanel>> {
        self.browses
            .iter()
            .find(|panel| panel.read(cx).result() == Some(result))
            .cloned()
    }

    /// The browse tab on screen, unless an editor tab is.
    pub fn active_browse(&self, cx: &App) -> Option<Entity<BrowsePanel>> {
        let browse = self.state.read(cx).browses.active()?;
        self.browse_panel(browse, cx)
    }

    pub fn active_editor(&self, cx: &App) -> Option<Entity<EditorPanel>> {
        let tab = self.state.read(cx).tabs.active_id()?;
        self.editor_for(tab, cx)
    }

    /// Whatever had the keyboard is gone: the table on screen takes it, as when a dialog
    /// opened over a cell closes, or else the workspace.
    ///
    /// @NOTE: shortcuts need a focused element inside the workspace.
    pub(super) fn recover_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.active_browse(cx) {
            Some(browse) => browse.update(cx, |browse, cx| browse.focus(window, cx)),
            None => self.focus_handle.focus(window, cx),
        }
    }

    /// Makes the panels match the state: one editor panel per tab, one result panel per
    /// result.
    pub(super) fn sync_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_editors(window, cx);
        self.sync_browses(window, cx);
        self.sync_results(window, cx);
        self.sync_bottom_dock(window, cx);
    }

    /// A browse tab has no results, so it gets the whole center.
    pub(super) fn sync_bottom_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.state.read(cx).browses.active().is_none();
        self.dock.update(cx, |dock, cx| {
            if dock.is_dock_open(DockPlacement::Bottom) != wanted {
                dock.toggle_dock(DockPlacement::Bottom, window, cx);
            }
        });
    }

    pub(super) fn sync_browses(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open: Vec<BrowseId> = self.state.read(cx).browses.iter().map(|b| b.id).collect();
        let stale: Vec<Entity<BrowsePanel>> = self
            .browses
            .iter()
            .filter(|panel| !open.contains(&panel.read(cx).browse()))
            .cloned()
            .collect();
        for panel in stale {
            self.browses.retain(|known| known != &panel);
            self.dock
                .update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
        }
        for browse in open {
            if self.browse_panel(browse, cx).is_some() {
                continue;
            }
            self.add_browse(browse, window, cx);
        }
    }

    pub(super) fn add_browse(
        &mut self,
        browse: BrowseId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.state.clone();
        let sink = self.sink.clone();
        let panel = cx.new(|cx| BrowsePanel::new(browse, state, sink, window, cx));
        self.browses.push(panel.clone());
        self.dock.update(cx, |dock, cx| {
            dock.add_panel_view(
                panel_handle(panel.clone()),
                DockPlacement::Center,
                None,
                window,
                cx,
            );
        });
        panel.update(cx, |panel, cx| panel.focus(window, cx));
    }

    /// Brings an open browse tab to the front of the center dock and gives it the keyboard.
    pub(super) fn show_browse(
        &mut self,
        panel: &Entity<BrowsePanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = PanelId::from(panel.entity_id());
        self.dock
            .update(cx, |dock, cx| dock.select_panel(id, window, cx));
        panel.update(cx, |panel, cx| panel.focus(window, cx));
    }

    pub(super) fn sync_editors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open: Vec<TabId> = self.state.read(cx).tabs.iter().map(|tab| tab.id).collect();
        let stale: Vec<Entity<EditorPanel>> = self
            .editors
            .iter()
            .filter(|panel| !open.contains(&panel.read(cx).tab()))
            .cloned()
            .collect();
        for panel in stale {
            self.keep_closed(&panel, cx);
            self.editors.retain(|known| known != &panel);
            self.dock
                .update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
        }
        for tab in open {
            if self.editor_for(tab, cx).is_some() {
                continue;
            }
            self.add_editor(tab, window, cx);
        }
    }

    pub(super) fn add_editor(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        let sink = self.sink.clone();
        let panel = cx.new(|cx| EditorPanel::new(tab, state, sink, window, cx));
        cx.subscribe_in(
            &panel,
            window,
            |workspace, panel, event: &EditorPanelEvent, window, cx| match event {
                EditorPanelEvent::ConnectionPicked(connection) => {
                    workspace.rebind_editor(panel.clone(), *connection, window, cx);
                }
                EditorPanelEvent::CloseRequested => {
                    let tab = panel.read(cx).tab();
                    workspace.close_tab_asking(tab, window, cx);
                }
                EditorPanelEvent::Edited => {
                    workspace.session_text_edited(panel, window, cx);
                }
                EditorPanelEvent::Moved => workspace.observe_session(window, cx),
            },
        )
        .detach();
        // @NOTE: only the panel knows its text is too long to save, which the status bar says.
        let mut oversized = false;
        cx.observe(&panel, move |_, panel, cx| {
            let now = panel.read(cx).is_oversized();
            if std::mem::replace(&mut oversized, now) != now {
                cx.notify();
            }
        })
        .detach();
        self.editors.push(panel.clone());
        self.dock.update(cx, |dock, cx| {
            dock.add_panel_view(
                panel_handle(panel.clone()),
                DockPlacement::Center,
                None,
                window,
                cx,
            );
        });
        panel.update(cx, |panel, cx| panel.focus(window, cx));
    }

    pub(super) fn rebind_editor(
        &mut self,
        panel: Entity<EditorPanel>,
        connection: ConnectionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = panel.read(cx).tab();
        let rebound = self.state.update(cx, |state, cx| {
            cx.notify();
            state.rebind_tab(tab, connection)
        });
        let Some((fresh, commands)) = rebound else {
            return;
        };
        panel.update(cx, |panel, cx| {
            panel.set_tab(fresh);
            cx.notify();
        });
        self.sync_panels(window, cx);
        self.dispatch(commands, cx);
        panel.update(cx, |panel, cx| panel.focus(window, cx));
    }

    pub(super) fn sync_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted: Vec<ResultId> = {
            let state = self.state.read(cx);
            state
                .tabs
                .iter()
                .flat_map(|tab| tab.results.iter().copied())
                .collect()
        };
        let stale: Vec<Entity<ResultPanel>> = self
            .results
            .iter()
            .filter(|panel| !wanted.contains(&panel.read(cx).result()))
            .cloned()
            .collect();
        for panel in stale {
            self.results.retain(|known| known != &panel);
            self.dock
                .update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
        }
        if !wanted.is_empty() {
            self.set_placeholder(false, window, cx);
        }
        for result in wanted {
            if self.result_panel(result, cx).is_some() {
                continue;
            }
            let state = self.state.clone();
            let sink = self.sink.clone();
            let panel = cx.new(|cx| ResultPanel::new(result, state, sink, window, cx));
            self.results.push(panel.clone());
            self.dock.update(cx, |dock, cx| {
                dock.add_panel_view(
                    panel_handle(panel),
                    DockPlacement::Bottom,
                    Some(px(self.session.results_height())),
                    window,
                    cx,
                );
            });
        }
        if self.results.is_empty() {
            self.set_placeholder(true, window, cx);
        }
    }

    pub(super) fn set_placeholder(
        &mut self,
        shown: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.placeholder_shown == shown {
            return;
        }
        self.placeholder_shown = shown;
        let placeholder = self.placeholder.clone();
        self.dock.update(cx, |dock, cx| {
            if shown {
                dock.add_panel_view(
                    panel_handle(placeholder),
                    DockPlacement::Bottom,
                    Some(px(self.session.results_height())),
                    window,
                    cx,
                );
            } else {
                dock.remove_panel(placeholder, window, cx);
            }
        });
    }
}
