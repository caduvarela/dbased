//! The state of a painted grid and the element tree around its body: header, scrolling area,
//! scrollbars.

use std::{ops::Range, rc::Rc};

use gpui::{
    Context, EventEmitter, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Point, Render, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Task,
    Window, div, point, prelude::FluentBuilder as _, px,
};
use gpui_component::{ActiveTheme as _, Size, h_flex, scroll::Scrollbar, v_flex};

use super::{GridEvent, body::GridBody, delegate::GridDelegate, header};
use crate::{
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

pub(super) fn row_height() -> Pixels {
    Size::default().table_row_height()
}

/// What a right click marked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outline {
    Cell(usize, usize),
    Row(usize),
}

pub(super) struct GridView {
    pub(super) delegate: GridDelegate,
    pub(super) widths: Vec<f32>,
    pub(super) selection: GridSelection,
    /// The row selected last, which tells which way a row selection moves.
    last_row: Option<usize>,
    pub(super) outline: Option<Outline>,
    pub(super) hovered_row: Option<usize>,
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
            last_row: None,
            outline: None,
            hovered_row: None,
            scroll: ScrollHandle::new(),
            pending_row: None,
            pending_column: None,
            waited_for_size: false,
            shown_rows: 0..0,
            shown_columns: 0..0,
            resize: Default::default(),
            focus_handle: cx.focus_handle(),
            _load_more: Task::ready(()),
        }
    }

    /// Where the columns are now. The gutter of the row numbers has no width yet.
    pub(super) fn layout(&self) -> GridLayout {
        GridLayout::new(f32::from(row_height()), 0.0, &self.widths)
    }

    pub(super) fn scrolled(&self) -> Scrolled {
        Scrolled {
            vertical: Rc::new(self.scroll.clone()),
            horizontal: Some(Rc::new(self.scroll.clone())),
        }
    }

    pub(super) fn select_cell(&mut self, row: usize, column: usize, cx: &mut Context<Self>) {
        self.selection = GridSelection::cell(row, column);
        self.outline = None;
        self.pending_row = Some((row, RowAlign::Center));
        self.pending_column = Some(column);
        cx.notify();
    }

    pub(super) fn select_row(&mut self, row: usize, cx: &mut Context<Self>) {
        let downwards = self.last_row.is_none_or(|last| row > last);
        let align = if downwards {
            RowAlign::Bottom
        } else {
            RowAlign::Top
        };
        self.selection = GridSelection::row(row);
        self.last_row = Some(row);
        self.outline = None;
        self.pending_row = Some((row, align));
        cx.notify();
    }

    pub(super) fn select_column(&mut self, column: usize, cx: &mut Context<Self>) {
        self.selection = GridSelection::column(column);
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
        self.last_row = None;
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

    pub(super) fn move_selection(&mut self, step: GridMove, cx: &mut Context<Self>) {
        let extent = Extent {
            rows: self.delegate.rows_count(cx),
            columns: self.delegate.columns_count(),
        };
        let target = self.selection.moved(step, false, extent);
        if let Some((row, column)) = target.and_then(|target| target.active()) {
            self.select_cell(row, column, cx);
        }
    }

    pub(super) fn cell_corner(&self, row: usize, column: usize) -> Option<Point<Pixels>> {
        let layout = self.layout();
        if column >= layout.column_count() {
            return None;
        }
        let viewport = self.scroll.bounds();
        let offset = self.scroll.offset();
        let left = px(layout.column_left(column)) + offset.x;
        let bottom = px(layout.row_top(row + 1)) + offset.y;
        Some(point(
            viewport.left() + left.max(px(0.)),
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
        let mut offset = self.scroll.offset();
        if let Some((row, align)) = self.pending_row.take() {
            let height = f32::from(viewport.height);
            let revealed = layout.reveal_row(row, align, f32::from(offset.y), height, rows);
            // @NOTE: whole pixels keep the text sharp; a row already in view stays put.
            if revealed != f32::from(offset.y) {
                offset.y = px(revealed.floor());
            }
        }
        if let Some(column) = self.pending_column.take() {
            let width = f32::from(viewport.width);
            offset.x = px(layout.reveal_column(column, f32::from(offset.x), width));
        }
        self.scroll.set_offset(point(offset.x, offset.y));
    }

    fn render_body(
        &self,
        rows: usize,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = cx.entity();
        let height = row_height() * rows as f32;
        let cells = div()
            .id("table-body")
            .size_full()
            .overflow_scroll()
            .track_scroll(&self.scroll)
            .text_sm()
            .whitespace_nowrap()
            .child(GridBody::new(view, width, height));
        let empty = (rows == 0).then(|| {
            h_flex()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child(crate::i18n::text("result.no_rows"))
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
                .top(row_height())
                .right_0()
                .bottom_0()
                .w(Scrollbar::width())
                .child(
                    Scrollbar::vertical(&self.scroll)
                        .viewport_from_layout()
                        .max_fps(60),
                )
        });
        let horizontal = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(Scrollbar::width())
            .child(Scrollbar::horizontal(&self.scroll).viewport_from_layout());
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
        self.reveal(rows, window, cx);
        let trailing = window.rem_size() * TRAILING_REMS;
        let width = px(self.layout().content_width()) + trailing;
        let header = header::render(self, window, cx);
        let body = self.render_body(rows, width, cx);
        let table = div()
            .id("table")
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
                    .size_full()
                    .overflow_hidden()
                    .child(header)
                    .child(body),
            )
            .child(self.render_scrollbars(rows))
            .when(self.outline.is_some(), |this| {
                this.on_mouse_down_out(cx.listener(|view, _, _, cx| {
                    view.outline = None;
                    cx.notify();
                }))
            });
        self.listen_to_keys(table, cx)
    }
}
