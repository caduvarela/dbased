//! What the grid of a result takes in from the state: more rows, or other ones.

use gpui::{Context, Entity, Subscription, Window};

use super::{ResultPanel, grid_for};
use crate::grid::{Grid, GridEvent};

impl ResultPanel {
    pub(super) fn sync_from_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((total, replaced)) = self
            .state
            .read(cx)
            .result(self.result)
            .map(|model| (model.row_count(), model.replaced))
        else {
            return;
        };
        if replaced != self.seen_replaced {
            self.seen_replaced = replaced;
            self.replace_rows(total, window, cx);
        }
        if let Some(table) = &self.table {
            table.update(cx, |table, cx| {
                if table.delegate(cx).total_rows() == total {
                    return;
                }
                table.update_delegate(cx, |delegate, cx| delegate.set_total_rows(total, cx));
            });
        }
        cx.notify();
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
    cx.subscribe_in(table, window, |panel, _, event: &GridEvent, window, cx| {
        if let GridEvent::RightClickedCell(..) = *event {
            panel.open_context_menu(window, cx);
        }
    })
}
