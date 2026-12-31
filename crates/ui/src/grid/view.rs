//! The state of a painted grid and the element tree around its body: header, scrolling area,
//! scrollbars.

use std::{ops::Range, rc::Rc};

use gpui::{
    App, Context, EventEmitter, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Point, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div, point,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Size, h_flex,
    scroll::{Scrollbar, ScrollbarMode},
    v_flex,
};

use super::{
    GridEvent, body::GridBody, delegate::GridDelegate, gutter, header, selecting::Dragging,
};
use crate::{
    look,
    popup::Popup,
    smooth_scroll::Scrolled,
    state::{Extent, GridLayout, GridMove, GridSelection, RowAlign, fitted_width},
};

/// The narrowest and the widest a column can be made.
pub(super) const COLUMN_WIDTHS: (f32, f32) = (20.0, 1200.0);
/// The room after the last column, in rem.
const TRAILING_REMS: f32 = 0.75;
/// Rows left below the view when the next portion is asked for.
const LOAD_MORE_THRESHOLD: usize = 20;

/// The key context the grid keys are bound in, shared with the library's table.
const KEY_CONTEXT: &str = "DataTable";

/// The heights of the rows and of the header under the density and font size in effect.
#[derive(Clone, Copy)]
pub(super) struct Heights {
    pub(super) row: Pixels,
    pub(super) header: Pixels,
}

impl Heights {
    fn new(rem: Pixels, cx: &App) -> Self {
        let sizes = look::sizes(cx);
        Self {
            row: sizes.grid_row(rem),
            header: sizes.grid_header.max(sizes.grid_row(rem)),
        }
    }
}

/// Room added past the content, in pixels.
#[derive(Clone, Copy)]
struct Room {
    width: f32,
    height: f32,
}

pub(super) struct GridView {
    pub(super) delegate: GridDelegate,
    pub(super) widths: Vec<f32>,
    pub(super) selection: GridSelection,
    /// As of the last frame.
    pub(super) heights: Heights,
    /// The new rows there were when `selection` was made.
    seen_new_rows: usize,
    pub(super) dragging: Option<Dragging>,
    /// How wide the row numbers are, as measured last.
    gutter: f32,
    pub(super) hovered_row: Option<usize>,
    pub(super) hovered_cell: Option<(usize, usize)>,
    /// Whether the pointer is on the arrow of a key.
    pub(super) over_arrow: bool,
    pub(super) pressed_link: Option<super::input::PressedLink>,
    pub(super) scroll: ScrollHandle,
    // @NOTE: applied by the next frame, when the rows and the viewport are the new ones.
    pending_row: Option<(usize, RowAlign)>,
    pending_column: Option<usize>,
    // @NOTE: a grid with no room would otherwise ask for a frame after every frame.
    waited_for_size: bool,
    pub(super) shown_rows: Range<usize>,
    pub(super) shown_columns: Range<usize>,
    pub(super) resize: super::input::Resize,
    pub(super) focus_handle: FocusHandle,
    /// The menu of a header, while it is open.
    pub(super) menu: Option<Popup>,
    _load_more: Task<()>,
}

impl EventEmitter<GridEvent> for GridView {}

impl GridView {
    pub(super) fn new(delegate: GridDelegate, cx: &mut Context<Self>) -> Self {
        let widths = (0..delegate.columns_count())
            .map(|column| delegate.column(column).width)
            .collect();
        Self {
            delegate,
            widths,
            selection: GridSelection::None,
            heights: Heights::new(cx.theme().font_size, cx),
            seen_new_rows: 0,
            dragging: None,
            gutter: 0.0,
            hovered_row: None,
            hovered_cell: None,
            over_arrow: false,
            pressed_link: None,
            scroll: ScrollHandle::new(),
            pending_row: None,
            pending_column: None,
            waited_for_size: false,
            shown_rows: 0..0,
            shown_columns: 0..0,
            resize: Default::default(),
            focus_handle: cx.focus_handle(),
            menu: None,
            _load_more: Task::ready(()),
        }
    }

    /// Where the columns are now; a hidden one takes no room.
    pub(super) fn layout(&self) -> GridLayout {
        let widths = self.widths.iter().enumerate().map(|(column, width)| {
            let hidden = self.delegate.column(column).hidden;
            if hidden { 0.0 } else { *width }
        });
        let widths: Vec<f32> = widths.collect();
        GridLayout::new(f32::from(self.heights.row), self.gutter, &widths)
    }

    pub(super) fn scrolled(&self) -> Scrolled {
        Scrolled {
            vertical: Rc::new(self.scroll.clone()),
            horizontal: Some(Rc::new(self.scroll.clone())),
        }
    }

    /// The selection as it stands with the new rows there are now.
    pub(super) fn current_selection(&self, cx: &App) -> GridSelection {
        let new_rows = self.delegate.new_row_count(cx);
        self.selection
            .following_new_rows(self.seen_new_rows, new_rows)
    }

    /// Moves the selection along with rows added or removed above the loaded ones.
    pub(super) fn follow_new_rows(&mut self, cx: &App) {
        self.selection = self.current_selection(cx);
        self.seen_new_rows = self.delegate.new_row_count(cx);
    }

    pub(super) fn select_cell(&mut self, row: usize, column: usize, cx: &mut Context<Self>) {
        self.follow_new_rows(cx);
        self.selection = GridSelection::cell(row, column);
        self.pending_row = Some((row, RowAlign::Center));
        self.pending_column = Some(column);
        cx.notify();
    }

    /// Redraws only for a selection that differs.
    pub(super) fn apply_selection(&mut self, selection: GridSelection, cx: &mut Context<Self>) {
        if self.selection != selection {
            self.selection = selection;
            cx.notify();
        }
    }

    pub(super) fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selection = GridSelection::None;
        self.dragging = None;
        cx.notify();
    }

    pub(super) fn scroll_to_row(&mut self, row: usize, cx: &mut Context<Self>) {
        self.pending_row = Some((row, RowAlign::Top));
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn scroll_to_column(&mut self, column: usize, cx: &mut Context<Self>) {
        self.pending_column = Some(column);
        cx.notify();
    }

    /// A key: the active cell moves, or with `extend` the selection grows to it.
    pub(super) fn move_selection(&mut self, step: GridMove, extend: bool, cx: &mut Context<Self>) {
        self.follow_new_rows(cx);
        let extent = self.delegate.extent(cx);
        let Some(mut next) = self.selection.moved(step, extend, extent) else {
            return;
        };
        // @NOTE: keys step over hidden columns, and back from hidden ones at an end.
        let onwards = match step {
            GridMove::Right => GridMove::Right,
            GridMove::Left | GridMove::End => GridMove::Left,
            _ => GridMove::Right,
        };
        while self.is_hidden_at(&next) {
            match next.moved(onwards, extend, extent) {
                Some(further) if further != next => next = further,
                _ => return,
            }
        }
        if let Some((row, column)) = next.active() {
            // @NOTE: whole columns have no row to show, and whole rows no column.
            if !matches!(next, GridSelection::Columns { .. }) {
                self.pending_row = Some((row, RowAlign::Center));
            }
            if !matches!(next, GridSelection::Rows { .. }) {
                self.pending_column = Some(column);
            }
        }
        self.selection = next;
        cx.notify();
    }

    fn is_hidden_at(&self, selection: &GridSelection) -> bool {
        let column = selection.active().map(|(_, column)| column);
        column.is_some_and(|column| self.delegate.column(column).hidden)
    }

    /// Replaces the selection by what `change` makes of it, without scrolling.
    pub(super) fn change_selection(
        &mut self,
        change: fn(&GridSelection, Extent) -> GridSelection,
        cx: &mut Context<Self>,
    ) {
        self.follow_new_rows(cx);
        let selection = change(&self.selection, self.delegate.extent(cx));
        self.apply_selection(selection, cx);
    }

    pub(super) fn cell_corner(&self, row: usize, column: usize) -> Option<Point<Pixels>> {
        let layout = self.layout();
        if column >= layout.column_count() {
            return None;
        }
        let viewport = self.scroll.bounds();
        let offset = self.scroll.offset();
        let left = px(layout.column_left(column)) + offset.x;
        let first = px(layout.gutter());
        let bottom = px(layout.row_top(row + 1)) + offset.y;
        Some(point(
            viewport.left() + left.max(first),
            viewport.top() + bottom.clamp(px(0.), viewport.size.height.max(px(0.))),
        ))
    }

    pub(super) fn page_rows(&self) -> usize {
        self.layout()
            .page_rows(f32::from(self.scroll.bounds().size.height))
    }

    pub(super) fn set_width(&mut self, column: usize, width: f32, cx: &mut Context<Self>) {
        let (narrowest, widest) = COLUMN_WIDTHS;
        let width = width.clamp(narrowest, widest);
        let Some(current) = self.widths.get_mut(column) else {
            return;
        };
        if *current != width {
            *current = width;
            cx.notify();
        }
    }

    /// Fits a column to its header and cached cells.
    pub(super) fn fit_column(
        &mut self,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.delegate.column(column).hidden {
            return;
        }
        let Some(content) = self.delegate.fit_width(column, window, cx) else {
            return;
        };
        let padding = Size::default().table_cell_padding();
        let padding = (f32::from(padding.left), f32::from(padding.right));
        let width = fitted_width(content, padding, window.scale_factor());
        self.set_width(column, width, cx);
    }

    /// The rows in view, as the body found them: the delegate fetches what they need and the
    /// next portion of a table is asked for near the end.
    pub(super) fn rows_shown(
        &mut self,
        rows: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = self.delegate.rows_count(cx);
        if rows.end >= count.saturating_sub(LOAD_MORE_THRESHOLD) && self.delegate.has_more(cx) {
            self._load_more = cx.spawn_in(window, async move |view, window| {
                _ = view.update_in(window, |view, _, cx| view.delegate.load_more(cx));
            });
        }
        // @NOTE: a single row, or none of several, is a list still being laid out.
        let partial = (rows.len() <= 1 && count > 1) || (rows.is_empty() && count > 0);
        if partial || rows == self.shown_rows {
            return;
        }
        self.delegate.visible_rows_changed(rows.clone(), cx);
        self.shown_rows = rows;
    }

    /// Scrolls to what was asked for since the last frame.
    fn reveal(&mut self, rows: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_row.is_none() && self.pending_column.is_none() {
            return;
        }
        let viewport = self.scroll.bounds().size;
        if viewport.width <= px(0.) || viewport.height <= px(0.) {
            if !self.waited_for_size {
                self.waited_for_size = true;
                cx.on_next_frame(window, |_, _, cx| cx.notify());
            }
            return;
        }
        self.waited_for_size = false;
        let layout = self.layout();
        let room = self.scrollbar_room(window, rows);
        let bar = f32::from(Scrollbar::width());
        let mut offset = self.scroll.offset();
        if let Some((row, align)) = self.pending_row.take() {
            // @NOTE: a row under the horizontal scrollbar is not yet in sight.
            let height = f32::from(viewport.height) - room.height;
            let revealed = layout.reveal_row(row, align, f32::from(offset.y), height, rows);
            // @NOTE: whole pixels keep the text sharp; a row already in view stays put.
            if revealed != f32::from(offset.y) {
                offset.y = px(revealed.floor());
            }
        }
        if let Some(column) = self.pending_column.take() {
            let tall = layout.content_height(rows) > f32::from(viewport.height);
            let covered = if tall { bar } else { 0.0 };
            let width = f32::from(viewport.width) - covered;
            offset.x = px(layout.reveal_column(column, f32::from(offset.x), width));
        }
        self.scroll.set_offset(point(offset.x, offset.y));
    }

    /// What the content needs past its last column and row, so that the end of each can be
    /// scrolled clear of the scrollbar over it.
    fn scrollbar_room(&self, window: &Window, rows: usize) -> Room {
        let bar = f32::from(Scrollbar::width());
        let layout = self.layout();
        let viewport = self.scroll.bounds().size;
        let trailing = f32::from(window.rem_size()) * TRAILING_REMS;
        let tall = layout.content_height(rows) > f32::from(viewport.height);
        let width = if tall { trailing.max(bar) } else { trailing };
        let wide = layout.content_width() + width > f32::from(viewport.width);
        let height = if wide && viewport.width > px(0.) {
            bar
        } else {
            0.0
        };
        Room { width, height }
    }

    fn render_body(
        &self,
        rows: usize,
        width: Pixels,
        below: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = cx.entity();
        // @NOTE: an empty grid scrolls only sideways.
        let below = if rows == 0 { 0.0 } else { below };
        let height = self.heights.row * rows as f32 + px(below);
        let cells = div()
            .id("table-body")
            .size_full()
            .overflow_scroll()
            .track_scroll(&self.scroll)
            .text_sm()
            .whitespace_nowrap()
            .when(self.over_arrow, |cells| cells.cursor_pointer())
            .child(GridBody::new(view, width, height));
        let empty = (rows == 0).then(|| {
            h_flex()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child(
                    self.delegate
                        .empty_text()
                        .unwrap_or_else(|| SharedString::from(crate::i18n::text("result.no_rows"))),
                )
        });
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(self.listen_to_mouse(cells, cx))
            .children(empty)
    }

    fn render_scrollbars(&self, rows: usize) -> impl IntoElement + use<> {
        let vertical = (rows > 0).then(|| {
            div()
                .absolute()
                .top(self.heights.header)
                .right_0()
                .bottom_0()
                .w(Scrollbar::width())
                .child(
                    Scrollbar::vertical(&self.scroll)
                        .viewport_from_layout()
                        .mode(ScrollbarMode::Always)
                        .max_fps(60),
                )
        });
        let horizontal = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(Scrollbar::width())
            .child(
                Scrollbar::horizontal(&self.scroll)
                    .viewport_from_layout()
                    .mode(ScrollbarMode::Always),
            );
        div()
            .absolute()
            .top_0()
            .size_full()
            .child(horizontal)
            .children(vertical)
    }
}

impl Render for GridView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.delegate.rows_count(cx);
        let columns = self.delegate.columns_count();
        self.heights = Heights::new(window.rem_size(), cx);
        self.follow_new_rows(cx);
        self.gutter = if rows == 0 {
            0.0
        } else {
            gutter::width(self.delegate.total_rows(), window)
        };
        self.reveal(rows, window, cx);
        let room = self.scrollbar_room(window, rows);
        let width = px(self.layout().content_width() + room.width);
        let header = header::HeaderLayer::new(cx.entity());
        let body = self.render_body(rows, width, room.height, cx);
        let table = div()
            .id("table")
            .debug_selector(|| "grid-table".to_string())
            .role(gpui::Role::Grid)
            .aria_row_count(rows + 1)
            .aria_column_count(columns)
            .relative()
            .size_full()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .bg(cx.theme().tokens.table)
            .child(
                v_flex()
                    .relative()
                    .size_full()
                    .overflow_hidden()
                    .pt(self.heights.header)
                    .child(body)
                    .child(header),
            )
            .child(self.render_scrollbars(rows))
            .children(self.menu.as_ref().map(|menu| menu.element(cx)));
        self.listen_to_keys(table, cx)
    }
}
