//! The value viewer's actions, and the answers that belong to one of its panels.

use dbased_commands::Event;
use gpui::{App, Bounds, Context, Entity, InteractiveElement, Pixels, Window};
use gpui_component::dock::DockPlacement;

#[cfg(feature = "scenarios")]
use gpui::Focusable as _;

use super::Workspace;
use crate::{
    actions::{FocusValueViewer, SaveValueAs, ToggleValueViewer},
    value_panel::ValuePanel,
};

/// The tab whose grid the actions are about.
enum GridHost {
    Result(Entity<crate::results_panel::ResultPanel>),
    Browse(Entity<crate::browse_panel::BrowsePanel>),
}

impl Workspace {
    pub(super) fn register_value_actions<E: InteractiveElement>(
        &self,
        element: E,
        cx: &mut Context<Self>,
    ) -> E {
        element
            .on_action(cx.listener(|workspace, _: &ToggleValueViewer, _, cx| {
                workspace.toggle_value_viewer(cx);
            }))
            .on_action(cx.listener(|workspace, _: &FocusValueViewer, window, cx| {
                workspace.focus_value_viewer(window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &SaveValueAs, window, cx| {
                workspace.save_value_as(window, cx);
            }))
    }

    fn toggle_value_viewer(&mut self, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, cx| state.toggle_value_viewer(cx));
    }

    fn open_value_viewer(&mut self, cx: &mut Context<Self>) {
        if !self.state.read(cx).viewer.open {
            self.toggle_value_viewer(cx);
        }
    }

    fn grid_host(&self, cx: &App) -> Option<GridHost> {
        if let Some(panel) = self.browse_on_data(cx) {
            return Some(GridHost::Browse(panel));
        }
        if self.active_browse(cx).is_some() {
            return None;
        }
        self.shown_result(cx).map(GridHost::Result)
    }

    /// `F12` and `Shift+F12` on whichever grid is on screen. A result always opens a tab.
    pub(super) fn follow_key(
        &mut self,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.grid_host(cx) {
            Some(GridHost::Result(panel)) => {
                panel.update(cx, |panel, cx| panel.follow_selected(window, cx));
            }
            Some(GridHost::Browse(panel)) => {
                panel.update(cx, |panel, cx| panel.follow_selected(new_tab, window, cx));
            }
            None => {}
        }
    }

    pub(super) fn can_follow_key(&self, new_tab: bool, cx: &App) -> bool {
        match self.grid_host(cx) {
            Some(GridHost::Result(panel)) => new_tab && panel.read(cx).can_follow(cx),
            Some(GridHost::Browse(panel)) => panel.read(cx).can_follow(cx),
            None => false,
        }
    }

    fn focus_value_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_value_viewer(cx);
        match self.grid_host(cx) {
            Some(GridHost::Result(panel)) => {
                panel.update(cx, |panel, cx| panel.focus_value(window, cx));
            }
            Some(GridHost::Browse(panel)) => {
                panel.update(cx, |panel, cx| panel.focus_value(window, cx));
            }
            None => {}
        }
    }

    fn save_value_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_value_viewer(cx);
        match self.grid_host(cx) {
            Some(GridHost::Result(panel)) => {
                panel.update(cx, |panel, cx| panel.save_value(window, cx));
            }
            Some(GridHost::Browse(panel)) => {
                panel.update(cx, |panel, cx| panel.save_value(window, cx));
            }
            None => {}
        }
    }

    /// Selects one cell of the table on screen, for the screenshots and the benchmark.
    #[cfg(feature = "scenarios")]
    pub(super) fn select_browse_cell(
        &mut self,
        row: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.browse_on_data(cx) else {
            return;
        };
        let Some(grid) = panel.read(cx).table().cloned() else {
            return;
        };
        grid.update(cx, |grid, cx| {
            grid.focus_handle(cx).focus(window, cx);
            grid.set_selected_cell(row, column, cx);
        });
    }

    pub(super) fn has_value_grid(&self, cx: &App) -> bool {
        match self.grid_host(cx) {
            Some(GridHost::Result(panel)) => panel.read(cx).has_grid(),
            Some(GridHost::Browse(panel)) => panel.read(cx).has_grid(),
            None => false,
        }
    }

    fn value_panels(&self, cx: &App) -> Vec<Entity<ValuePanel>> {
        let results = self.results.iter();
        let results = results.filter_map(|panel| panel.read(cx).value_panel().cloned());
        let browses = self.browses.iter();
        let browses = browses.filter_map(|panel| panel.read(cx).value_panel().cloned());
        results.chain(browses).collect()
    }

    /// The panels to draw this frame and where. A closed dock draws none of its tabs, so
    /// the room they last kept is not theirs any more.
    pub(crate) fn placed_values(&self, cx: &App) -> Vec<(Entity<ValuePanel>, Bounds<Pixels>)> {
        let results_shown = self.dock.read(cx).is_dock_open(DockPlacement::Bottom);
        let results = self.results.iter().filter(|_| results_shown);
        let results = results.filter_map(|panel| panel.read(cx).placed_value());
        let browses = self.browses.iter();
        let browses = browses.filter_map(|panel| panel.read(cx).placed_value());
        results.chain(browses).collect()
    }

    /// Hands a fetched value, or its failure, to the panel that asked; `true` when one did.
    pub(super) fn value_answered(
        &mut self,
        event: &Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (request, answer) = match event {
            Event::ValueLoaded { request, part } => (*request, Ok(part)),
            Event::RequestFailed { request, error } => (*request, Err(error)),
            _ => return false,
        };
        self.value_panels(cx).into_iter().any(|panel| {
            panel.update(cx, |panel, cx| {
                panel.answered(request, answer.cloned().map_err(Clone::clone), window, cx)
            })
        })
    }

    /// Hands the copies the Core has written to the system's application.
    pub(super) fn open_saved_values(&mut self, cx: &mut Context<Self>) {
        let paths = self
            .state
            .update(cx, |state, _| state.viewer.take_to_open());
        for path in paths {
            cx.open_with_system(&path);
        }
    }
}
