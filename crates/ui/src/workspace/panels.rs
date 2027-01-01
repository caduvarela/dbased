//! Keeps the dock's panels matching the UI state, and finds them.

use std::sync::Arc;

use dbased_commands::{BrowseId, ConnectionId, ResultId, TabId};
use gpui::{App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, Window, px};
use gpui_component::{
    WindowExt as _,
    dock::{BasePanelView, DockPlacement, PanelId, panel_handle},
};

use super::Workspace;
use crate::{
    browse_panel::{BrowsePanel, CloseAsked, DetailsPane},
    editor_panel::{EditorPanel, EditorPanelEvent},
    results_panel::ResultPanel,
    routine_panel::RoutinePanel,
    state::Ask,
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
            .find(|panel| panel.read(cx).holds_result(result))
            .cloned()
    }

    /// The browse tab on screen, unless an editor tab is.
    pub fn active_browse(&self, cx: &App) -> Option<Entity<BrowsePanel>> {
        let browse = self.state.read(cx).browses.active()?;
        self.browse_panel(browse, cx)
    }

    fn routine_panel(&self, routine: BrowseId, cx: &App) -> Option<Entity<RoutinePanel>> {
        self.routines
            .iter()
            .find(|panel| panel.read(cx).routine() == routine)
            .cloned()
    }

    /// The routine tab on screen, when the tab on screen is one.
    pub fn active_routine(&self, cx: &App) -> Option<Entity<RoutinePanel>> {
        let routine = self.state.read(cx).browses.active()?;
        self.routine_panel(routine, cx)
    }

    /// The structure views of the table or routine tab on screen.
    pub(super) fn active_details(&self, cx: &App) -> Option<Entity<DetailsPane>> {
        if let Some(panel) = self.active_browse(cx) {
            return Some(panel.read(cx).details().clone());
        }
        let panel = self.active_routine(cx)?;
        Some(panel.read(cx).details().clone())
    }

    /// Every structure view that is open.
    pub(super) fn all_details<'a>(
        &'a self,
        cx: &'a App,
    ) -> impl Iterator<Item = &'a Entity<DetailsPane>> {
        let browses = self.browses.iter().map(|panel| panel.read(cx).details());
        let routines = self.routines.iter().map(|panel| panel.read(cx).details());
        browses.chain(routines)
    }

    /// Gives the keyboard to the table or routine tab on screen, when one is.
    pub(super) fn focus_object_tab(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(browse) = self.active_browse(cx) {
            browse.update(cx, |browse, cx| browse.focus(window, cx));
            return true;
        }
        let routine = self.active_routine(cx);
        if let Some(routine) = &routine {
            routine.update(cx, |routine, cx| routine.focus(window, cx));
        }
        routine.is_some()
    }

    /// Brings the open table or routine tab `id` to the front.
    pub(super) fn show_object_tab(
        &mut self,
        id: BrowseId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = self.browse_panel(id, cx) {
            self.show_browse(&panel, window, cx);
        } else if let Some(panel) = self.routine_panel(id, cx) {
            let panel_id = PanelId::from(panel.entity_id());
            self.dock
                .update(cx, |dock, cx| dock.select_panel(panel_id, window, cx));
            panel.update(cx, |panel, cx| panel.focus(window, cx));
        }
    }

    pub(super) fn sync_routines(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open: Vec<BrowseId> = {
            let state = self.state.read(cx);
            state.browses.routines().map(|routine| routine.id).collect()
        };
        let stale: Vec<Entity<RoutinePanel>> = self
            .routines
            .iter()
            .filter(|panel| !open.contains(&panel.read(cx).routine()))
            .cloned()
            .collect();
        for panel in stale {
            self.routines.retain(|known| known != &panel);
            self.dock
                .update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
        }
        for routine in open {
            if self.routine_panel(routine, cx).is_none() {
                self.add_routine(routine, window, cx);
            }
        }
    }

    fn add_routine(&mut self, routine: BrowseId, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        let sink = self.sink.clone();
        let panel = cx.new(|cx| RoutinePanel::new(routine, state, sink, window, cx));
        let details = panel.read(cx).details().clone();
        self.follow_details(&details, routine, window, cx);
        self.routines.push(panel.clone());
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

    pub fn active_editor(&self, cx: &App) -> Option<Entity<EditorPanel>> {
        let tab = self.state.read(cx).tabs.active_id()?;
        self.editor_for(tab, cx)
    }

    /// The list or panel open over the workspace, when one is.
    fn open_overlay_focus(&self, cx: &App) -> Option<FocusHandle> {
        let list = self.background.open.as_ref();
        let list = list.map(|open| open.list.focus_handle(cx));
        list.or_else(|| {
            let panel = self.updates.panel.as_ref()?;
            Some(panel.focus.clone())
        })
    }

    /// Whatever had the keyboard is gone: the table on screen takes it, as when a dialog
    /// opened over a cell closes, or else the workspace.
    ///
    /// @NOTE: shortcuts need a focused element inside the workspace.
    pub(super) fn recover_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // @NOTE: a dialog under the one that closed gets the focus back by itself.
        if window.has_active_dialog(cx) {
            return;
        }
        // @NOTE: a button that goes away once pressed leaves the keyboard to what holds it.
        if let Some(holder) = self.open_overlay_focus(cx) {
            holder.focus(window, cx);
            return;
        }
        if !self.focus_object_tab(window, cx) {
            self.focus_handle.focus(window, cx);
        }
    }

    /// Makes the panels match the state: one editor panel per tab, one result panel per
    /// result.
    pub(super) fn sync_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_editors(window, cx);
        self.sync_browses(window, cx);
        self.sync_routines(window, cx);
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

    /// Shows in each tab the step the state has on screen.
    fn follow_steps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for panel in self.browses.clone() {
            let shown = panel.read(cx).browse();
            let current = self.state.read(cx).browses.current_of(shown);
            if current == shown {
                continue;
            }
            let made = panel.update(cx, |panel, cx| panel.switch_to(current, window, cx));
            if let Some(details) = made {
                self.follow_details(&details, current, window, cx);
            }
        }
    }

    pub(super) fn sync_browses(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_steps(window, cx);
        let open: Vec<BrowseId> = self.state.read(cx).browses.tabs().map(|b| b.id).collect();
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

    fn add_browse(&mut self, browse: BrowseId, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.new_browse(browse, window, cx);
        self.add_to_center(panel_handle(panel.clone()), window, cx);
        panel.update(cx, |panel, cx| panel.focus(window, cx));
    }

    /// Makes the panel of a browse tab; putting it in the dock is left to the caller.
    pub(super) fn new_browse(
        &mut self,
        browse: BrowseId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<BrowsePanel> {
        let state = self.state.clone();
        let sink = self.sink.clone();
        let panel = cx.new(|cx| BrowsePanel::new(browse, state, sink, window, cx));
        let details = panel.read(cx).details().clone();
        self.follow_details(&details, browse, window, cx);
        cx.subscribe_in(
            &panel,
            window,
            move |workspace, panel, _: &CloseAsked, window, cx| {
                let browse = panel.read(cx).browse();
                workspace.close_browse_asking(browse, window, cx);
            },
        )
        .detach();
        self.browses.push(panel.clone());
        panel
    }

    pub(super) fn add_to_center(
        &mut self,
        panel: Arc<dyn BasePanelView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dock.update(cx, |dock, cx| {
            dock.add_panel_view(panel, DockPlacement::Center, None, window, cx);
        });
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

    fn add_editor(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.new_editor(tab, window, cx);
        self.add_to_center(panel_handle(panel.clone()), window, cx);
        panel.update(cx, |panel, cx| panel.focus(window, cx));
    }

    /// Makes the panel of an editor tab; putting it in the dock is left to the caller.
    pub(super) fn new_editor(
        &mut self,
        tab: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorPanel> {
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
                EditorPanelEvent::AskValues { name, mode } => {
                    workspace.run_asking(*mode, Ask::Always(Some(name.clone())), window, cx);
                }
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
        panel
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
