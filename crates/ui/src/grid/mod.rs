//! The grid of a result or a table (docs/PROJECT.md 21.3). Panels talk to [`Grid`] only, so
//! how it is drawn can change without them.

#[cfg(not(feature = "table-grid"))]
mod body;
mod delegate;
#[cfg(not(feature = "table-grid"))]
mod gutter;
#[cfg(not(feature = "table-grid"))]
mod header;
#[cfg(not(feature = "table-grid"))]
mod header_menu;
#[cfg(not(feature = "table-grid"))]
mod input;
#[cfg(feature = "table-grid")]
mod library;
#[cfg(not(feature = "table-grid"))]
mod painted;
#[cfg(not(feature = "table-grid"))]
mod painter;
#[cfg(not(feature = "table-grid"))]
mod selecting;
#[cfg(not(feature = "table-grid"))]
mod view;

use gpui::{
    App, Context, EntityId, EventEmitter, FocusHandle, Focusable, IntoElement, Pixels, Point,
    Subscription, Window,
};

#[cfg(feature = "table-grid")]
use self::library::LibraryGrid as Body;
#[cfg(not(feature = "table-grid"))]
use self::painted::PaintedGrid as Body;
use crate::{smooth_scroll::Scrolled, state::GridSelection};

pub use delegate::GridDelegate;

/// What a grid tells its panel. It also notifies its observers when what it shows or has
/// selected changes. Both carry the grid row and the column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// @NOTE: the library's table draws no arrow and follows no mouse.
#[cfg_attr(feature = "table-grid", allow(dead_code))]
pub enum GridEvent {
    DoubleClickedCell(usize, usize),
    RightClickedCell(usize, usize),
    /// Go where the key of this cell leads.
    FollowCell {
        row: usize,
        column: usize,
        new_tab: bool,
    },
    /// The pointer came to another column.
    ReachedColumn(usize),
}

pub struct Grid {
    body: Body,
    _body_events: Subscription,
}

impl EventEmitter<GridEvent> for Grid {}

impl Focusable for Grid {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.body.focus_handle(cx)
    }
}

impl Grid {
    pub fn new(delegate: GridDelegate, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (body, body_events) = Body::new(delegate, window, cx);
        Self {
            body,
            _body_events: body_events,
        }
    }

    pub fn delegate<'a>(&self, cx: &'a App) -> &'a GridDelegate {
        self.body.delegate(cx)
    }

    /// Changes what the grid shows and redraws it.
    pub fn update_delegate(
        &mut self,
        cx: &mut App,
        change: impl FnOnce(&mut GridDelegate, &mut App),
    ) {
        self.body.update_delegate(cx, change);
    }

    pub fn selection(&self, cx: &App) -> GridSelection {
        self.body.selection(cx)
    }

    #[cfg(test)]
    pub fn selected_cell(&self, cx: &App) -> Option<(usize, usize)> {
        self.selection(cx).single_cell()
    }

    /// Selects one cell and scrolls it into view.
    pub fn set_selected_cell(&mut self, row_index: usize, column_index: usize, cx: &mut App) {
        self.body.set_selected_cell(row_index, column_index, cx);
    }

    pub fn clear_selection(&mut self, cx: &mut App) {
        self.body.clear_selection(cx);
    }

    /// The whole rows of the selection.
    pub fn select_rows(&mut self, cx: &mut App) {
        self.body.select_rows(cx);
    }

    /// The whole columns of the selection.
    pub fn select_columns(&mut self, cx: &mut App) {
        self.body.select_columns(cx);
    }

    /// Where a cell is on screen, for a menu opened at it.
    pub fn cell_corner(
        &self,
        row_index: usize,
        column_index: usize,
        cx: &App,
    ) -> Option<Point<Pixels>> {
        self.body.cell_corner(row_index, column_index, cx)
    }

    pub fn scroll_to_row(&mut self, row_index: usize, cx: &mut App) {
        self.body.scroll_to_row(row_index, cx);
    }

    /// Fits a column to its content, as a double-click on its resize handle does.
    pub fn fit_col(&mut self, column_index: usize, window: &mut Window, cx: &mut App) {
        self.body.fit_col(column_index, window, cx);
    }

    pub fn autosize_columns(&mut self, window: &mut Window, cx: &mut App) {
        for column_index in 0..self.delegate(cx).columns_count() {
            self.fit_col(column_index, window, cx);
        }
    }

    pub fn element(&self) -> impl IntoElement + use<> {
        self.body.element()
    }

    /// The offsets the wheel moves.
    pub fn scrolled(&self, cx: &App) -> Scrolled {
        self.body.scrolled(cx)
    }

    /// The view to redraw when the offsets are moved from outside.
    pub fn view_id(&self) -> EntityId {
        self.body.view_id()
    }

    /// The rows and columns drawn last.
    #[cfg(feature = "perf")]
    pub fn visible_range(&self, cx: &App) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        self.body.visible_range(cx)
    }
}

#[cfg(test)]
mod test_support {
    use gpui::{App, Bounds, point};
    use gpui::{Pixels, Point};

    use super::Grid;

    impl Grid {
        pub fn scroll_position(&self, cx: &App) -> Point<Pixels> {
            let scrolled = self.scrolled(cx);
            let horizontal = scrolled.horizontal.map(|handle| handle.offset().x);
            point(horizontal.unwrap_or_default(), scrolled.vertical.offset().y)
        }

        /// Where the rows are shown in the window.
        pub fn viewport(&self, cx: &App) -> Bounds<Pixels> {
            self.scrolled(cx).vertical.viewport_bounds()
        }

        /// How much of the content is hidden to the sides.
        pub fn hidden_width(&self, cx: &App) -> Pixels {
            self.body.hidden_width(cx)
        }

        pub fn col_width(&self, column_index: usize, cx: &App) -> Option<Pixels> {
            self.body.col_width(column_index, cx)
        }

        pub fn scroll_to_col(&mut self, column_index: usize, cx: &mut App) {
            self.body.scroll_to_col(column_index, cx);
        }

        /// How wide the row numbers are.
        pub fn gutter_width(&self, cx: &App) -> Pixels {
            self.body.gutter_width(cx)
        }

        /// The painted cells as assistive technology is told of them.
        #[cfg(not(feature = "table-grid"))]
        pub fn accessible_cells(&self, cx: &App) -> Vec<gpui::accesskit::Node> {
            self.body.accessible_cells(cx)
        }
    }
}
