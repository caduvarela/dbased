//! [`Grid`](super::Grid) with a body of our own that paints its cells (docs/PROJECT.md 21.3).

use gpui::{
    App, AppContext as _, Context, Entity, EntityId, FocusHandle, IntoElement, Pixels, Point,
    Subscription, Window,
};

use super::{Grid, GridEvent, delegate::GridDelegate, view::GridView};
use crate::{smooth_scroll::Scrolled, state::GridSelection};

pub(super) struct PaintedGrid {
    view: Entity<GridView>,
}

impl PaintedGrid {
    pub(super) fn new(
        delegate: GridDelegate,
        _window: &mut Window,
        cx: &mut Context<Grid>,
    ) -> (Self, Subscription) {
        let view = cx.new(|cx| GridView::new(delegate, cx));
        let events = cx.subscribe(&view, |_, _, event: &GridEvent, cx| cx.emit(*event));
        let changes = cx.observe(&view, |_, _, cx| cx.notify());
        (Self { view }, Subscription::join(events, changes))
    }

    pub(super) fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.view.read(cx).focus_handle.clone()
    }

    pub(super) fn delegate<'a>(&self, cx: &'a App) -> &'a GridDelegate {
        &self.view.read(cx).delegate
    }

    pub(super) fn update_delegate(
        &self,
        cx: &mut App,
        change: impl FnOnce(&mut GridDelegate, &mut App),
    ) {
        self.view.update(cx, |view, cx| {
            change(&mut view.delegate, cx);
            cx.notify();
        });
    }

    pub(super) fn selection(&self, cx: &App) -> GridSelection {
        self.view.read(cx).current_selection(cx)
    }

    pub(super) fn select_rows(&self, cx: &mut App) {
        self.view.update(cx, |view, cx| {
            view.change_selection(GridSelection::whole_rows, cx);
        });
    }

    pub(super) fn select_columns(&self, cx: &mut App) {
        self.view.update(cx, |view, cx| {
            view.change_selection(GridSelection::whole_columns, cx);
        });
    }

    /// The lower left corner, so that a menu there leaves the cell in sight.
    pub(super) fn cell_corner(&self, row: usize, column: usize, cx: &App) -> Option<Point<Pixels>> {
        self.view.read(cx).cell_corner(row, column)
    }

    pub(super) fn set_selected_cell(&self, row: usize, column: usize, cx: &mut App) {
        self.view
            .update(cx, |view, cx| view.select_cell(row, column, cx));
    }

    pub(super) fn clear_selection(&self, cx: &mut App) {
        self.view.update(cx, |view, cx| view.clear_selection(cx));
    }

    pub(super) fn scroll_to_row(&self, row: usize, cx: &mut App) {
        self.view.update(cx, |view, cx| view.scroll_to_row(row, cx));
    }

    pub(super) fn fit_col(&self, column: usize, window: &mut Window, cx: &mut App) {
        self.view
            .update(cx, |view, cx| view.fit_column(column, window, cx));
    }

    pub(super) fn element(&self) -> impl IntoElement + use<> {
        self.view.clone()
    }

    pub(super) fn scrolled(&self, cx: &App) -> Scrolled {
        self.view.read(cx).scrolled()
    }

    pub(super) fn view_id(&self) -> EntityId {
        self.view.entity_id()
    }

    #[cfg(feature = "perf")]
    pub(super) fn visible_range(
        &self,
        cx: &App,
    ) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let view = self.view.read(cx);
        (view.shown_rows.clone(), view.shown_columns.clone())
    }

    #[cfg(test)]
    pub(super) fn hidden_width(&self, cx: &App) -> gpui::Pixels {
        self.view.read(cx).scroll.max_offset().x
    }

    #[cfg(test)]
    pub(super) fn col_width(&self, column: usize, cx: &App) -> Option<gpui::Pixels> {
        let width = self.view.read(cx).widths.get(column)?;
        Some(gpui::px(*width))
    }

    #[cfg(test)]
    pub(super) fn scroll_to_col(&self, column: usize, cx: &mut App) {
        self.view
            .update(cx, |view, cx| view.scroll_to_column(column, cx));
    }

    #[cfg(test)]
    pub(super) fn gutter_width(&self, cx: &App) -> gpui::Pixels {
        gpui::px(self.view.read(cx).layout().gutter())
    }

    #[cfg(test)]
    pub(super) fn accessible_cells(&self, cx: &App) -> Vec<gpui::accesskit::Node> {
        super::body::accessible_cells(self.view.read(cx), cx)
            .into_iter()
            .map(|cell| cell.node)
            .collect()
    }
}
