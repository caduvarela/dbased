//! Reading how the tab area is split, and splitting it the same way again
//! (docs/PROJECT.md 33.7).

use std::{collections::HashMap, sync::Arc};

use dbased_commands::{PANE_SHARES, SavedPane, SavedSide, SplitDirection};
use gpui::{App, Axis, Pixels, Size, px, size};
use gpui_component::dock::{
    BasePanelView, DockLayout, DockPlacement, PaneNode, PaneRef, PanelId, PanelState,
};

use crate::workspace::Workspace;

/// Where each saved panel is in the list of tabs.
pub(super) type Positions = HashMap<PanelId, usize>;

impl Workspace {
    /// How the saved tabs are split, or `None` while they are all in one group.
    pub(super) fn saved_panes(&self, positions: &Positions, cx: &App) -> Option<SavedPane> {
        let dock = self.dock.read(cx);
        let tree = dock.layout(DockPlacement::Center)?;
        if !is_split(tree.root()) {
            return None;
        }
        // @NOTE: only a dump knows the sizes on screen; the tree's own lag a window resize.
        let measured = dock.dump(cx).center;
        let mut panes = read_pane(tree.root(), &measured, positions)?;
        // @NOTE: a tab dragged out of the center still has to be somewhere.
        for index in missing(&panes, positions.len()) {
            panes.add_tab(index);
        }
        matches!(panes, SavedPane::Split { .. }).then_some(panes)
    }
}

/// Whether more than one group is inside `node`.
fn is_split(node: &PaneNode) -> bool {
    match node.kind() {
        PaneRef::Split { children, .. } => children.len() > 1 || children.iter().any(is_split),
        PaneRef::Tabs { .. } => false,
    }
}

/// `None` when nothing inside `node` is saved.
fn read_pane(node: &PaneNode, measured: &PanelState, positions: &Positions) -> Option<SavedPane> {
    match node.kind() {
        PaneRef::Tabs { panels, active_ix } => read_group(panels, active_ix, positions),
        PaneRef::Split { axis, children, .. } => {
            let sizes = measured.info.sizes()?;
            let mut sides: Vec<(f32, SavedPane)> = children
                .iter()
                .zip(&measured.children)
                .zip(sizes)
                .filter_map(|((child, state), size)| {
                    Some((size.as_f32(), read_pane(child, state, positions)?))
                })
                .collect();
            if sides.len() < 2 {
                return sides.pop().map(|(_, pane)| pane);
            }
            let direction = match axis {
                Axis::Horizontal => SplitDirection::Row,
                Axis::Vertical => SplitDirection::Column,
            };
            Some(SavedPane::Split {
                direction,
                sides: with_shares(sides),
            })
        }
    }
}

fn read_group(panels: &[PanelId], active_ix: usize, positions: &Positions) -> Option<SavedPane> {
    let tabs: Vec<usize> = panels
        .iter()
        .filter_map(|panel| positions.get(panel).copied())
        .collect();
    if tabs.is_empty() {
        return None;
    }
    // @NOTE: the panel on screen may be one that is not saved; its left neighbour stands in.
    let saved_up_to_active = panels
        .iter()
        .take(active_ix + 1)
        .filter(|panel| positions.contains_key(panel))
        .count();
    Some(SavedPane::Group {
        active: saved_up_to_active.saturating_sub(1),
        tabs,
    })
}

/// Sizes in pixels become fractions, so that another window size works.
fn with_shares(sides: Vec<(f32, SavedPane)>) -> Vec<SavedSide> {
    let total: f32 = sides.iter().map(|(size, _)| size).sum();
    let equal = 1.0 / sides.len() as f32;
    let share_of = |size: f32| if total > 0.0 { size / total } else { equal };
    let smallest = sides
        .iter()
        .map(|(size, _)| share_of(*size))
        .fold(equal, f32::min);
    let minimum = *PANE_SHARES.start();
    // @NOTE: a sliver narrower than the file allows would lose the whole arrangement, so all
    // sides move towards equal ones just enough.
    let towards_equal = if smallest < minimum && equal > minimum {
        (minimum - smallest) / (equal - smallest)
    } else {
        0.0
    };
    sides
        .into_iter()
        .map(|(size, pane)| {
            let share = share_of(size);
            let share = share + towards_equal * (equal - share);
            // @NOTE: rounded, so that measuring the same layout again is not a change.
            let share = (share * 1000.0).round() / 1000.0;
            SavedSide { share, pane }
        })
        .collect()
}

/// The indexes below `tab_count` that no group holds.
fn missing(panes: &SavedPane, tab_count: usize) -> Vec<usize> {
    let mut placed = vec![false; tab_count];
    mark_placed(panes, &mut placed);
    placed
        .iter()
        .enumerate()
        .filter_map(|(index, is_placed)| (!is_placed).then_some(index))
        .collect()
}

fn mark_placed(pane: &SavedPane, placed: &mut [bool]) {
    match pane {
        SavedPane::Split { sides, .. } => {
            for side in sides {
                mark_placed(&side.pane, placed);
            }
        }
        SavedPane::Group { tabs, .. } => {
            for tab in tabs {
                if let Some(is_placed) = placed.get_mut(*tab) {
                    *is_placed = true;
                }
            }
        }
    }
}

/// Describes `panes` for the dock. `panels` are the restored ones in the order of the list, and
/// `extent` is about what the tab area will measure: the dock keeps the proportions when it
/// learns the real size.
pub(super) fn dock_layout(
    panes: &SavedPane,
    panels: &[Arc<dyn BasePanelView>],
    extent: Size<Pixels>,
    cx: &App,
) -> DockLayout {
    match panes {
        SavedPane::Group { tabs, active } => tabs
            .iter()
            .filter_map(|tab| panels.get(*tab))
            .fold(DockLayout::tabs(), |group, panel| {
                group.panel_view(panel.clone(), cx)
            })
            .active_index(*active),
        SavedPane::Split { direction, sides } => {
            let split = match direction {
                SplitDirection::Row => DockLayout::h_split(),
                SplitDirection::Column => DockLayout::v_split(),
            };
            sides.iter().fold(split, |split, side| {
                let (along, inside) = match direction {
                    SplitDirection::Row => {
                        let width = extent.width * side.share;
                        (width, size(width, extent.height))
                    }
                    SplitDirection::Column => {
                        let height = extent.height * side.share;
                        (height, size(extent.width, height))
                    }
                };
                let child = dock_layout(&side.pane, panels, inside, cx);
                split.child(child, Some(along.max(px(1.0))))
            })
        }
    }
}
