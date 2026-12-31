//! The rows as drawn: the tree's own, and the pinned path over them.

use dbased_commands::ConnectionState;
use gpui::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, div,
    prelude::FluentBuilder as _,
};
use gpui_component::{
    ActiveTheme as _,
    list::ListItem,
    tree::{Tree, TreeState, tree},
    v_flex,
};

use crate::colors;

use super::{
    ExplorerPanel, RowTable, dragging, pinned,
    row::{Row, RowStyle, chevron_slot, row_line},
};

impl ExplorerPanel {
    pub(super) fn tree_element(&self, cx: &App) -> Tree {
        let rows = self.rows.clone();
        let panel = self.weak_panel.clone();
        let style = RowStyle::of(cx);
        tree(&self.tree, move |index, entry, selected, _window, cx| {
            let info = rows.borrow().get(&entry.item().id).cloned();
            let info = info.unwrap_or_default();
            let drop = info.drop;
            // @NOTE: opening a closed connection is what connects it, never one click.
            let expandable = entry.is_folder()
                && (entry.is_expanded() || info.connection != Some(ConnectionState::Disconnected));
            let chevron = chevron_button(
                index,
                entry.item().id.clone(),
                expandable,
                entry.is_expanded(),
                style,
                panel.clone(),
            );
            let name = entry.item().label.clone();
            let row = Row {
                place: "explorer",
                index,
                depth: entry.depth(),
                label: name.clone(),
                info,
                chevron,
            };
            let line =
                dragging::draggable(row_line(row, style, cx), index, drop, name, panel.clone());
            let on_row = panel.clone();
            ListItem::new(index)
                .selected(selected)
                .on_click(move |event, window, cx| {
                    // @NOTE: stopped, or the tree would also open the row on one click.
                    cx.stop_propagation();
                    let clicks = event.click_count();
                    on_row
                        .update(cx, |panel, cx| panel.click_row(index, clicks, window, cx))
                        .ok();
                })
                .px_0()
                .py_0()
                .child(line)
        })
    }

    /// The open ancestors of the first visible row, over the top of the tree.
    pub(super) fn pinned_path(&self, cx: &App) -> pinned::PinnedPath {
        let tree = self.tree.clone();
        let rows = self.rows.clone();
        let panel = self.weak_panel.clone();
        let style = RowStyle::of(cx);
        pinned::PinnedPath {
            outline: self.outline.clone(),
            scroll: self.tree.read(cx).scroll_handle().clone(),
            row_height: style.height,
            draw: Box::new(move |pinned, _, cx| draw_path(pinned, &tree, &rows, style, &panel, cx)),
        }
    }
}

/// The chevron opens and closes without selecting.
fn chevron_button(
    index: usize,
    id: SharedString,
    expandable: bool,
    expanded: bool,
    style: RowStyle,
    panel: WeakEntity<ExplorerPanel>,
) -> AnyElement {
    let slot = chevron_slot(expandable, expanded, style.muted);
    if !expandable {
        return slot.into_any_element();
    }
    slot.id(("chevron", index))
        .debug_selector(move || format!("chevron-{index}"))
        .h_full()
        .flex()
        .items_center()
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            panel
                .update(cx, |panel, cx| panel.set_row_open(&id, !expanded, cx))
                .ok();
        })
        .into_any_element()
}

fn draw_path(
    pinned: &[usize],
    tree: &Entity<TreeState>,
    rows: &RowTable,
    style: RowStyle,
    panel: &WeakEntity<ExplorerPanel>,
    cx: &mut App,
) -> AnyElement {
    let background = colors::pinned_background(cx);
    let hovered = background.blend(cx.theme().list_hover);
    // @NOTE: as a selected row of the tree, on which every color was checked.
    let chosen = cx.theme().sidebar.blend(cx.theme().list_active);
    let selected = tree.read(cx).selected_index();
    let mut path = v_flex()
        .id("pinned-path")
        .debug_selector(|| "pinned-path".to_string())
        .w_full()
        .overflow_hidden()
        // @NOTE: nothing under it is clicked, but the wheel still reaches the tree.
        .block_mouse_except_scroll()
        .bg(background)
        .border_b_1()
        .border_color(cx.theme().border);
    for &index in pinned {
        let entry = tree.read(cx).entry(index).map(|entry| {
            let id = entry.item().id.clone();
            (id, entry.item().label.clone(), entry.depth())
        });
        let Some((id, label, depth)) = entry else {
            continue;
        };
        let info = rows.borrow().get(&id).cloned().unwrap_or_default();
        let row = Row {
            place: "pinned",
            index,
            depth,
            label,
            info,
            chevron: chevron_slot(true, true, style.muted).into_any_element(),
        };
        let panel = panel.clone();
        let line = div()
            .id(("pinned-row", index))
            .w_full()
            .map(|line| match selected == Some(index) {
                true => line.bg(chosen),
                false => line.hover(|line| line.bg(hovered)),
            })
            .on_click(move |_, window, cx| {
                panel
                    .update(cx, |panel, cx| panel.go_to(index, window, cx))
                    .ok();
            })
            .child(row_line(row, style, cx));
        path = path.child(line);
    }
    path.into_any_element()
}
