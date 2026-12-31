//! Next and previous tab (docs/PROJECT.md 9.4): the order of the tab strip, wrapping, never
//! the order of use.

use gpui::{App, Context, Entity, Window};
use gpui_component::{
    WindowExt as _,
    dock::{BasePanel, DockPlacement, PaneNode, PaneRef, PanelId},
};

use super::Workspace;

#[derive(Debug, Clone, Copy)]
pub(super) enum Step {
    Next,
    Previous,
}

/// One tab group of the center: its tabs in strip order and the one it displays.
pub(super) struct Group {
    tabs: Vec<PanelId>,
    displayed: usize,
}

impl Group {
    pub(super) fn displayed_panel(&self) -> PanelId {
        self.tabs[self.displayed]
    }
}

impl Workspace {
    pub(super) fn can_cycle_tabs(&self) -> bool {
        let tabs = self.editors.len() + self.browses.len() + self.routines.len();
        tabs > 1
    }

    pub(super) fn cycle_tab(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let Some(current) = self.current_tab(window, cx) else {
            return;
        };
        let Some(target) = neighbour_tab(&self.center_groups(cx), current, step) else {
            return;
        };
        // @NOTE: staged before the panel leaves the screen, as any other way out of a cell.
        if let Some(panel) = self.active_browse(cx) {
            panel.update(cx, |panel, cx| panel.commit_edit(window, cx));
        }
        self.show_tab(target, window, cx);
    }

    /// Puts a tab of the center on screen, with the keyboard.
    pub(super) fn show_tab(&mut self, id: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        self.dock
            .update(cx, |dock, cx| dock.select_panel(id, window, cx));
        self.activate_tab(id, window, cx);
    }

    /// The tab holding the keyboard, else the active one: the focus may be in another split
    /// than the last tab picked, or in no tab at all.
    fn current_tab(&self, window: &Window, cx: &App) -> Option<PanelId> {
        self.tab_with_keyboard(window, cx)
            .or_else(|| self.active_tab(cx))
    }

    fn tab_with_keyboard(&self, window: &Window, cx: &App) -> Option<PanelId> {
        let mut editors = self.editors.iter();
        if let Some(panel) = editors.find(|panel| panel.read(cx).is_focused(window, cx)) {
            return Some(panel_id(panel));
        }
        let mut browses = self.browses.iter();
        if let Some(panel) = browses.find(|panel| panel.read(cx).has_keyboard(window, cx)) {
            return Some(panel_id(panel));
        }
        let mut routines = self.routines.iter();
        let routine = routines.find(|panel| panel.read(cx).has_keyboard(window, cx));
        routine.map(panel_id)
    }

    fn active_tab(&self, cx: &App) -> Option<PanelId> {
        if let Some(panel) = self.active_browse(cx) {
            return Some(panel_id(&panel));
        }
        if let Some(panel) = self.active_routine(cx) {
            return Some(panel_id(&panel));
        }
        self.active_editor(cx).map(|panel| panel_id(&panel))
    }

    pub(super) fn center_groups(&self, cx: &App) -> Vec<Group> {
        let mut groups = Vec::new();
        if let Some(tree) = self.dock.read(cx).layout(DockPlacement::Center) {
            collect_groups(tree.root(), &mut groups);
        }
        groups
    }

    /// What a click on the tab does. Called here as well as by the dock, which says nothing
    /// when the tab was already the one displayed in its split.
    fn activate_tab(&mut self, id: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        let mut editors = self.editors.iter();
        if let Some(panel) = editors.find(|panel| panel_id(panel) == id).cloned() {
            panel.update(cx, |panel, cx| panel.set_active(true, window, cx));
            return;
        }
        let mut browses = self.browses.iter();
        if let Some(panel) = browses.find(|panel| panel_id(panel) == id).cloned() {
            panel.update(cx, |panel, cx| panel.set_active(true, window, cx));
            return;
        }
        let mut routines = self.routines.iter();
        if let Some(panel) = routines.find(|panel| panel_id(panel) == id).cloned() {
            panel.update(cx, |panel, cx| panel.set_active(true, window, cx));
        }
    }
}

pub(super) fn panel_id<T: 'static>(panel: &Entity<T>) -> PanelId {
    PanelId::from(panel.entity_id())
}

/// The groups of a split layout, left to right and top to bottom.
fn collect_groups(node: &PaneNode, groups: &mut Vec<Group>) {
    match node.kind() {
        PaneRef::Split { children, .. } => {
            for child in children {
                collect_groups(child, groups);
            }
        }
        PaneRef::Tabs { panels, active_ix } if !panels.is_empty() => groups.push(Group {
            tabs: panels.to_vec(),
            displayed: active_ix.min(panels.len() - 1),
        }),
        PaneRef::Tabs { .. } => {}
    }
}

/// Stays in the group of `current`. A group of one tab has nowhere to go, so the step goes
/// to the next split, on the tab it already displays.
fn neighbour_tab(groups: &[Group], current: PanelId, step: Step) -> Option<PanelId> {
    let group = groups
        .iter()
        .position(|group| group.tabs.contains(&current))?;
    let tabs = &groups[group].tabs;
    if tabs.len() > 1 {
        let index = tabs.iter().position(|tab| *tab == current)?;
        return Some(tabs[wrapped(index, tabs.len(), step)]);
    }
    if groups.len() < 2 {
        return None;
    }
    let next = &groups[wrapped(group, groups.len(), step)];
    Some(next.tabs[next.displayed])
}

fn wrapped(index: usize, length: usize, step: Step) -> usize {
    match step {
        Step::Next => (index + 1) % length,
        Step::Previous => (index + length - 1) % length,
    }
}
