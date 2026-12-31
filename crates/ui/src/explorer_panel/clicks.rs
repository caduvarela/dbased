//! What clicking does in the tree (docs/PROJECT.md 32.4): one click selects, the chevron opens
//! and closes, a double click opens, and nothing connects with one click.

use gpui::{Action as _, Context, ScrollStrategy, SharedString, Window};

use crate::{actions::OpenSelectedTable, state::NodeKey};

use super::{ExplorerPanel, pinned};

impl ExplorerPanel {
    pub(super) fn click_row(
        &mut self,
        index: usize,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.forget_menu_outline(cx);
        self.select_index(index, window, cx);
        if clicks != 2 {
            return;
        }
        let entry = self.tree.read(cx).entry(index).map(|entry| {
            let id = entry.item().id.clone();
            (id, entry.is_folder(), entry.is_expanded())
        });
        let Some((id, expandable, expanded)) = entry else {
            return;
        };
        match self.keys.get(&id).cloned() {
            Some(key @ NodeKey::Connection(_)) => {
                self.send(cx, |state| state.open_node(&key));
            }
            Some(NodeKey::Table { .. }) => open_selected(window, cx),
            _ if self.routines.contains_key(&id) => open_selected(window, cx),
            _ if expandable => self.set_row_open(&id, !expanded, cx),
            _ => {}
        }
    }

    /// Opens or closes a row; the tree follows the model.
    pub(super) fn set_row_open(&mut self, id: &SharedString, open: bool, cx: &mut Context<Self>) {
        // @NOTE: toggling only when the model disagrees keeps the two views from drifting.
        if let Some(folder) = self.folders.get(id).copied() {
            if self.state.read(cx).explorer.is_folder_open(folder) != open {
                self.state.update(cx, |state, cx| {
                    state.explorer.set_folder_open(folder, open);
                    cx.notify();
                });
            }
            return;
        }
        let Some(key) = self.keys.get(id).cloned() else {
            return;
        };
        if self.state.read(cx).explorer.is_expanded(&key) == open {
            return;
        }
        self.send(cx, |state| state.toggle_node(&key));
    }

    /// A click on the pinned path: the row is shown where its ancestors leave room for it.
    pub(super) fn go_to(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_menu_outline(cx);
        self.select_index(index, window, cx);
        let covered = self.covered_above(index, cx);
        self.tree
            .read(cx)
            .scroll_handle()
            .scroll_to_item_strict_with_offset(index, ScrollStrategy::Top, covered);
    }

    /// Keeps a row the keyboard moved to from under the pinned path.
    pub(super) fn reveal_selection(&mut self, cx: &mut Context<Self>) {
        let selected = self.tree.read(cx).selected_index();
        if selected == self.seen_selection {
            return;
        }
        self.seen_selection = selected;
        let Some(index) = selected else {
            return;
        };
        let covered = self.covered_above(index, cx);
        self.tree
            .read(cx)
            .scroll_handle()
            .scroll_to_item_with_offset(index, ScrollStrategy::Nearest, covered);
    }

    /// How many pinned rows can be above this one.
    fn covered_above(&self, index: usize, cx: &Context<Self>) -> usize {
        let tree = self.tree.read(cx);
        let depth = tree.entry(index).map_or(0, |entry| entry.depth());
        let viewport = tree.scroll_handle().0.borrow().base_handle.bounds();
        let row_height = super::row::RowStyle::of(cx).height;
        depth.min(pinned::most_rows(viewport.size.height, row_height))
    }

    fn select_index(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        // @NOTE: recorded first, so that a row under the pointer does not move.
        self.seen_selection = Some(index);
        self.tree.update(cx, |tree, cx| {
            tree.set_selected_index(Some(index), cx);
            tree.focus(window, cx);
        });
    }

    /// The tree outlines a right-clicked row until its own click, which it no longer gets.
    fn forget_menu_outline(&mut self, cx: &mut Context<Self>) {
        if self.menu_opened.take() {
            self.built_from = None;
            self.rebuild(cx);
        }
    }
}

fn open_selected(window: &mut Window, cx: &mut Context<ExplorerPanel>) {
    // @NOTE: deferred, so that the action finds the selection in place.
    window.defer(cx, |window, cx| {
        window.dispatch_action(OpenSelectedTable.boxed_clone(), cx);
    });
}
