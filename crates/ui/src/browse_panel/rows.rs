//! What acts on the grid's selection in a browse: the active cell for editing, and every
//! selected row for Delete Row and Revert Row (docs/PROJECT.md 22.2).

use dbased_commands::BrowseId;
use gpui::{App, Context, SharedString, Window};

use super::BrowsePanel;
use crate::{
    registry::ActionId,
    state::{RowRef, UiState},
};

/// Rows one `Delete Row` or `Revert Row` takes, so that a slip stays reviewable.
const MOST_ROWS_AT_ONCE: usize = 1_000;

impl BrowsePanel {
    /// The active cell of the grid, as a row of the browse and a column.
    pub(super) fn selected_target(&self, cx: &App) -> Option<(RowRef, u32)> {
        let (_, table) = self.table.as_ref()?;
        let table = table.read(cx);
        let (grid_row, column) = table.selection(cx).active()?;
        let row = table.delegate(cx).row_ref(grid_row, cx);
        Some((row, column as u32))
    }

    /// Whether what is selected is more than one cell.
    pub fn has_several_cells(&self, cx: &App) -> bool {
        let Some((_, table)) = &self.table else {
            return false;
        };
        let grid = table.read(cx);
        grid.selection(cx).cell_count(grid.delegate(cx).extent(cx)) > 1
    }

    /// Editing acts on one cell: a larger selection becomes its active one.
    pub(super) fn select_active_cell(&self, cx: &mut Context<Self>) {
        let Some((_, table)) = &self.table else {
            return;
        };
        if !self.has_several_cells(cx) {
            return;
        }
        table.update(cx, |table, cx| {
            if let Some((row, column)) = table.selection(cx).active() {
                table.set_selected_cell(row, column, cx);
            }
        });
    }

    /// Says why nothing happens to several cells.
    pub(super) fn refuse_several_cells(&self, cx: &mut Context<Self>) -> bool {
        let several = self.has_several_cells(cx);
        if several {
            self.notice(crate::i18n::text("browse.select_single_cell"), cx);
        }
        several
    }

    pub fn delete_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(window, cx);
        self.change_selected_rows(cx, UiState::delete_browse_row);
    }

    pub fn revert_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(window, cx);
        self.change_selected_rows(cx, UiState::revert_browse_row);
    }

    /// How many rows the selection touches.
    fn selected_row_count(&self, cx: &App) -> usize {
        let Some((_, table)) = &self.table else {
            return 0;
        };
        let grid = table.read(cx);
        grid.selection(cx).row_count(grid.delegate(cx).extent(cx))
    }

    /// The title of `Delete Row` or `Revert Row` when it acts on several.
    pub fn rows_title(&self, id: ActionId, cx: &App) -> Option<SharedString> {
        let key = match id {
            ActionId::DeleteRow => "action.delete_rows",
            ActionId::RevertRow => "action.revert_rows",
            _ => return None,
        };
        let count = self.selected_row_count(cx);
        (count > 1).then(|| tr!(key, count = count).into())
    }

    fn selected_rows(&self, cx: &App) -> Vec<RowRef> {
        let Some((_, table)) = &self.table else {
            return Vec::new();
        };
        let grid = table.read(cx);
        let delegate = grid.delegate(cx);
        let ranges = grid.selection(cx).row_ranges(delegate.extent(cx));
        ranges
            .into_iter()
            .flatten()
            .map(|row| delegate.row_ref(row, cx))
            .collect()
    }

    /// Runs `intent` on every selected row. A new row is gone afterwards, so the selection
    /// goes too: it would otherwise land on the row that moved into its place.
    fn change_selected_rows(
        &mut self,
        cx: &mut Context<Self>,
        intent: fn(&mut UiState, BrowseId, RowRef),
    ) {
        if self.selected_row_count(cx) > MOST_ROWS_AT_ONCE {
            let message = tr!("browse.too_many_rows", count = MOST_ROWS_AT_ONCE);
            self.notice(&message, cx);
            return;
        }
        let mut rows = self.selected_rows(cx);
        // @NOTE: removing a new row renumbers the ones after it, so the last goes first.
        rows.reverse();
        let browse = self.browse;
        let removed_new_row = self.state.update(cx, |state, cx| {
            let mut removed = false;
            for row in rows {
                let before = state.staged_change_count(browse);
                intent(state, browse, row);
                removed |=
                    matches!(row, RowRef::New(_)) && state.staged_change_count(browse) < before;
            }
            cx.notify();
            removed
        });
        if let Some((_, table)) = &self.table
            && removed_new_row
        {
            table.update(cx, |table, cx| table.clear_selection(cx));
        }
    }
}
