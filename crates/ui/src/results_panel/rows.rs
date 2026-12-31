//! What the grid of a result takes in from the state: more rows, or other ones.

use gpui::{Context, Entity, Subscription, Window};

use super::{ResultPanel, grid_for};
use crate::{
    client,
    grid::{Grid, GridEvent},
    state::GridSelection,
};

impl ResultPanel {
    pub(super) fn sync_from_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(model) = self.state.read(cx).result(self.result) else {
            return;
        };
        let (total, replaced) = (model.row_count(), model.replaced);
        let reorders = model.order.reorders;
        let behind = model.needs_sorting_again();
        if replaced != self.seen_replaced {
            self.seen_replaced = replaced;
            self.replace_rows(total, window, cx);
        }
        if reorders != self.seen_reorders {
            self.seen_reorders = reorders;
            self.move_rows(total, cx);
        }
        if behind {
            self.sort_new_rows(cx);
        }
        if let Some(table) = &self.table {
            table.update(cx, |table, cx| {
                if table.delegate(cx).total_rows() == total {
                    return;
                }
                table.update_delegate(cx, |delegate, cx| delegate.set_total_rows(total, cx));
            });
        }
        self.sync_keys(cx);
        cx.notify();
    }

    /// A sort moved the rows. Whole columns stay selected; the positions of anything else are
    /// of other rows now.
    fn move_rows(&mut self, total: u64, cx: &mut Context<Self>) {
        self.copy.forget();
        if let Some(table) = &self.table {
            table.update(cx, |table, cx| {
                if !matches!(table.selection(cx), GridSelection::Columns { .. }) {
                    table.clear_selection(cx);
                }
                table.update_delegate(cx, |delegate, cx| delegate.reload(total, cx));
            });
        }
    }

    fn sort_new_rows(&mut self, cx: &mut Context<Self>) {
        let result = self.result;
        let commands = self
            .state
            .update(cx, |state, _| state.sort_new_rows(result));
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    /// The statement ran again: the cached rows are of the run before. The selection and the
    /// scroll stay, unless the rows they are on are gone.
    fn replace_rows(&mut self, total: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(table) = &self.table else {
            return;
        };
        let columns = self
            .state
            .read(cx)
            .result(self.result)
            .map(|model| model.columns.clone());
        let same = columns.is_some_and(|columns| table.read(cx).delegate(cx).shows(&columns));
        if !same {
            self.table = grid_for(self.result, &self.state, &self.sink, window, cx);
            self.keys = Default::default();
            self._observe_table = self
                .table
                .as_ref()
                .map(|table| listen_to(table, window, cx));
            return;
        }
        table.update(cx, |table, cx| {
            if table.selection(cx).reaches_past(total) {
                table.clear_selection(cx);
            }
            table.update_delegate(cx, |delegate, cx| delegate.reload(total, cx));
        });
    }
}

pub(super) fn listen_to(
    table: &Entity<Grid>,
    window: &mut Window,
    cx: &mut Context<ResultPanel>,
) -> Subscription {
    // @NOTE: the keyboard reaches a column without the pointer doing so.
    let selected = cx.observe(table, |panel, table, cx| {
        if let Some((_, column)) = table.read(cx).selection(cx).active() {
            panel.reach_column(column, cx);
        }
    });
    let events = cx.subscribe_in(table, window, |panel, _, event: &GridEvent, window, cx| {
        match *event {
            GridEvent::RightClickedCell(..) => panel.open_context_menu(window, cx),
            // @NOTE: nothing in a result can be edited, so the value is shown whole.
            GridEvent::DoubleClickedCell(..) => panel
                .state
                .update(cx, |state, cx| state.open_value_viewer(cx)),
            GridEvent::FollowCell {
                row,
                column,
                new_tab: _,
            } => panel.follow_cell(row, column, window, cx),
            GridEvent::ReachedColumn(column) => panel.reach_column(column, cx),
        }
    });
    Subscription::join(events, selected)
}
