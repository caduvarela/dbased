//! [`Grid`](super::Grid) drawn by gpui-component's virtual table. The only file that names the
//! library's table types for a grid.

use std::ops::Range;

use gpui::{
    App, AppContext as _, Context, Div, Entity, EntityId, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point, Stateful, Styled as _,
    Subscription, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, FocusableExt as _, Size, h_flex,
    input::Textarea,
    table::{Column, DataTable, TableDelegate, TableEvent, TableSelection, TableState},
};

use super::{
    Grid, GridEvent,
    delegate::{CellView, GridDelegate, RowChange},
};
use crate::{icons::with_hint, smooth_scroll::Scrolled, state::GridSelection};

pub(super) struct LibraryGrid {
    table: Entity<TableState<GridDelegate>>,
}

impl LibraryGrid {
    pub(super) fn new(
        delegate: GridDelegate,
        window: &mut Window,
        cx: &mut Context<Grid>,
    ) -> (Self, Subscription) {
        let table = cx.new(|cx| {
            TableState::new(delegate, window, cx)
                .sortable(false)
                .col_movable(false)
                .loop_selection(false)
                .cell_selectable(true)
                .row_header(false)
        });
        let events = cx.subscribe(&table, |_, table, event: &TableEvent, cx| match *event {
            TableEvent::DoubleClickedCell(row, column) => {
                cx.emit(GridEvent::DoubleClickedCell(row, column));
            }
            TableEvent::RightClickedCell(row, column) => {
                // @NOTE: the menu acts on the selection, which must hold what was clicked.
                table.update(cx, |table, cx| {
                    if !matches!(table.selection(), TableSelection::Cell(at_row, at_column) if (at_row, at_column) == (row, column))
                    {
                        table.set_selected_cell(row, column, cx);
                    }
                });
                cx.emit(GridEvent::RightClickedCell(row, column));
            }
            _ => {}
        });
        let changes = cx.observe(&table, |_, _, cx| cx.notify());
        (Self { table }, Subscription::join(events, changes))
    }

    pub(super) fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.table.focus_handle(cx)
    }

    pub(super) fn delegate<'a>(&self, cx: &'a App) -> &'a GridDelegate {
        self.table.read(cx).delegate()
    }

    pub(super) fn update_delegate(
        &self,
        cx: &mut App,
        change: impl FnOnce(&mut GridDelegate, &mut App),
    ) {
        self.table.update(cx, |table, cx| {
            change(table.delegate_mut(), cx);
            cx.notify();
        });
    }

    pub(super) fn selection(&self, cx: &App) -> GridSelection {
        match self.table.read(cx).selection() {
            TableSelection::None => GridSelection::None,
            TableSelection::Cell(row, column) => GridSelection::cell(row, column),
            TableSelection::Row(row) => GridSelection::row(row),
            TableSelection::Column(column) => GridSelection::column(column),
        }
    }

    pub(super) fn set_selected_cell(&self, row: usize, column: usize, cx: &mut App) {
        self.table
            .update(cx, |table, cx| table.set_selected_cell(row, column, cx));
    }

    pub(super) fn clear_selection(&self, cx: &mut App) {
        self.table.update(cx, |table, cx| table.clear_selection(cx));
    }

    // @NOTE: the library's table selects no more than one of anything.
    pub(super) fn select_rows(&self, _cx: &mut App) {}

    pub(super) fn select_columns(&self, _cx: &mut App) {}

    // @NOTE: the library does not say where its cells are.
    pub(super) fn cell_corner(
        &self,
        _row: usize,
        _column: usize,
        _cx: &App,
    ) -> Option<Point<Pixels>> {
        None
    }

    pub(super) fn scroll_to_row(&self, row: usize, cx: &mut App) {
        self.table
            .update(cx, |table, cx| table.scroll_to_row(row, cx));
    }

    pub(super) fn fit_col(&self, column: usize, window: &mut Window, cx: &mut App) {
        self.table.update(cx, |table, cx| {
            table.fit_col(column, window, cx);
        });
    }

    pub(super) fn element(&self) -> impl IntoElement + use<> {
        DataTable::new(&self.table)
            .stripe(true)
            .bordered(false)
            .focus_ring(false)
    }

    pub(super) fn scrolled(&self, cx: &App) -> Scrolled {
        Scrolled::table(&self.table, cx)
    }

    pub(super) fn view_id(&self) -> EntityId {
        self.table.entity_id()
    }

    #[cfg(feature = "perf")]
    pub(super) fn visible_range(&self, cx: &App) -> (Range<usize>, Range<usize>) {
        let visible = self.table.read(cx).visible_range();
        (visible.rows().clone(), visible.cols().clone())
    }

    #[cfg(test)]
    pub(super) fn hidden_width(&self, cx: &App) -> Pixels {
        self.table.read(cx).horizontal_scroll_handle.max_offset().x
    }

    #[cfg(test)]
    pub(super) fn col_width(&self, column: usize, cx: &App) -> Option<Pixels> {
        self.table.read(cx).col_width(column)
    }

    // @NOTE: the library's table has no row numbers here.
    #[cfg(test)]
    pub(super) fn gutter_width(&self, _cx: &App) -> Pixels {
        px(0.)
    }

    #[cfg(test)]
    pub(super) fn scroll_to_col(&self, column: usize, cx: &mut App) {
        self.table
            .update(cx, |table, cx| table.scroll_to_col(column, cx));
    }
}

impl TableDelegate for GridDelegate {
    fn columns_count(&self, _cx: &App) -> usize {
        self.columns_count()
    }

    fn rows_count(&self, cx: &App) -> usize {
        self.rows_count(cx)
    }

    fn column(&self, column_index: usize, _cx: &App) -> Column {
        let shown = self.column(column_index);
        let column = Column::new(shown.name.clone(), shown.name.clone()).width(px(shown.width));
        if shown.numeric {
            column.text_right()
        } else {
            column
        }
    }

    fn render_th(
        &mut self,
        column_index: usize,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let name = self.column(column_index).name.clone();
        let header = div().w_full().child(name);
        let Some(key_label) = self.key_label(column_index, cx) else {
            return header.into_any_element();
        };
        with_hint(("key-column", column_index), key_label, header)
            .debug_selector(move || format!("key-column-{column_index}"))
            .w_full()
            .into_any_element()
    }

    fn fit_column(
        &mut self,
        column_index: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Option<Pixels> {
        self.fit_width(column_index, window, cx).map(px)
    }

    fn has_more(&self, cx: &App) -> bool {
        self.has_more(cx)
    }

    fn load_more(&mut self, _window: &mut Window, cx: &mut Context<TableState<Self>>) {
        self.load_more(cx);
    }

    fn visible_rows_changed(
        &mut self,
        visible_range: Range<usize>,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        self.visible_rows_changed(visible_range, cx);
    }

    fn render_tr(
        &mut self,
        row_index: usize,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let row = div().id(("row", row_index));
        let change = self.row_change(self.row_ref(row_index, cx), cx);
        let theme = cx.theme();
        match change {
            Some(RowChange::New) => row.bg(theme.success.opacity(0.14)),
            Some(RowChange::Deleted) => row.bg(theme.danger.opacity(0.10)),
            Some(RowChange::Rejected) => row.bg(theme.danger.opacity(0.16)),
            None => row,
        }
    }

    fn render_td(
        &mut self,
        row_index: usize,
        column_index: usize,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        if let Some(input) = self.editor_at(row_index, column_index) {
            return div()
                .debug_selector(|| "cell-editor".to_string())
                .size_full()
                .child(Textarea::new(input).appearance(false).bordered(false))
                .into_any_element();
        }
        let CellView {
            value,
            change,
            edited,
        } = self.cell_view(row_index, column_index, cx);
        let Some(value) = value else {
            return div()
                .child(
                    h_flex().h_full().items_center().child(
                        div()
                            .h(px(8.0))
                            .w(px(48.0))
                            .rounded_sm()
                            .bg(cx.theme().skeleton),
                    ),
                )
                .into_any_element();
        };
        let (text, muted) = (value.text, value.muted);
        let bar_here = change == Some(RowChange::Rejected) && column_index == 0;
        // @NOTE: nearly every cell is a plain one, and each wrapper costs layout on every
        // frame, so those are the text alone.
        if !muted && !edited && !bar_here && change != Some(RowChange::Deleted) {
            return text.into_any_element();
        }
        let mut content = div().relative().child(text);
        if muted {
            content = content.italic().text_color(cx.theme().muted_foreground);
        }
        if change == Some(RowChange::Deleted) {
            content = content.line_through().text_color(cx.theme().danger);
        }
        // @NOTE: marks bleed over the cell padding, so they fill the cell and join up.
        let padding = Size::default().table_cell_padding();
        let fill = edited.then(|| {
            div()
                .absolute()
                .top(-padding.top)
                .bottom(-padding.bottom)
                .left(-padding.left)
                .right(-padding.right)
                .bg(cx.theme().primary.opacity(0.28))
        });
        let bar = bar_here.then(|| {
            div()
                .absolute()
                .top(-padding.top)
                .bottom(-padding.bottom)
                .left(-padding.left)
                .w(px(3.0))
                .bg(cx.theme().danger)
        });
        div()
            .relative()
            .size_full()
            .children(fill)
            .children(bar)
            .child(content)
            .into_any_element()
    }

    fn cell_text(&self, row_index: usize, column_index: usize, cx: &App) -> String {
        self.cell_text(row_index, column_index, cx)
    }

    fn render_empty(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        h_flex()
            .size_full()
            .items_center()
            .justify_center()
            .text_color(cx.theme().muted_foreground)
            .child(
                self.empty_text()
                    .unwrap_or_else(|| crate::i18n::text("result.no_rows").into()),
            )
    }
}
