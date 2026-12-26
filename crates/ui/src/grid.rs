use std::ops::Range;

use dbased_commands::{BrowseId, ColumnMeta, Command, ResultId, Value};
use gpui::{
    App, Context, Div, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    SharedString, Stateful, Styled as _, TextRun, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Size, h_flex,
    input::{Textarea, TextareaState},
    menu::PopupMenu,
    table::{Column, TableDelegate, TableState},
};

use crate::{
    client::{self, CommandSink},
    icons::with_hint,
    registry::ActionId,
    state::{
        CellLookup, FetchRequest, MEASURED_CELLS, RowRef, UiState, WindowCache, display_edit_value,
        fit_content_width, is_numeric_type, longest_texts,
    },
    toolbar,
};

/// Feeds gpui-component's virtual `Table` from a bounded window cache (docs/PROJECT.md 6.3).
/// Rows are pulled with `FetchRows` and arrive as `RowsWindow`; nothing is pushed.
pub struct GridDelegate {
    result: ResultId,
    columns: Vec<Column>,
    cache: WindowCache,
    sink: CommandSink,
    state: Entity<UiState>,
    /// Set for a table browse: scrolling near the end loads the next portion.
    browse: Option<BrowseId>,
    key_columns: Vec<usize>,
    /// The cell being edited: the grid row, the column and its text field.
    editor: Option<(usize, usize, Entity<TextareaState>)>,
    /// An edit is in progress, from the fetch of its row until its field closes.
    editing: bool,
}

/// How a whole row stands against the staged changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowChange {
    New,
    Deleted,
    /// The last apply refused this row.
    Rejected,
}

/// Marks a column that identifies a row in a table browse.
const KEY_MARK: &str = "◆ ";

impl GridDelegate {
    pub fn new(
        result: ResultId,
        columns: &[ColumnMeta],
        sink: CommandSink,
        state: Entity<UiState>,
    ) -> Self {
        Self {
            result,
            columns: columns.iter().map(grid_column).collect(),
            cache: WindowCache::default(),
            sink,
            state,
            browse: None,
            key_columns: Vec::new(),
            editor: None,
            editing: false,
        }
    }

    /// Turns the grid into the one of a browse (docs/PROJECT.md 13.1): `key_columns` get a
    /// mark in their header and the end of the loaded rows asks for more.
    pub fn with_browse(mut self, browse: BrowseId, key_columns: &[u32]) -> Self {
        self.browse = Some(browse);
        self.key_columns = key_columns.iter().map(|index| *index as usize).collect();
        for index in &self.key_columns {
            let Some(column) = self.columns.get_mut(*index) else {
                continue;
            };
            column.name = format!("{KEY_MARK}{}", column.name).into();
        }
        self
    }

    /// Loaded rows only; the new rows pinned above them are counted by the grid.
    pub fn total_rows(&self) -> u64 {
        self.cache.total_rows()
    }

    /// Shows a text field in place of one cell, or none.
    pub fn set_editor(&mut self, editor: Option<(usize, usize, Entity<TextareaState>)>) {
        self.editor = editor;
    }

    // @NOTE: a load-more makes the browse busy, which refuses the edit being typed.
    pub fn set_editing(&mut self, editing: bool) {
        self.editing = editing;
    }

    /// New rows pinned above the loaded ones (docs/PROJECT.md 13.4).
    fn new_row_count(&self, cx: &App) -> usize {
        let Some(browse) = self.browse else {
            return 0;
        };
        self.state
            .read(cx)
            .browse(browse)
            .map_or(0, |model| model.staging.new_row_count())
    }

    /// What a grid row is: one of the new rows, or a loaded row.
    pub fn row_ref(&self, row_index: usize, cx: &App) -> RowRef {
        let new_rows = self.new_row_count(cx);
        if row_index < new_rows {
            return RowRef::New(row_index);
        }
        RowRef::Loaded((row_index - new_rows) as u64)
    }

    pub fn row_change(&self, row: RowRef, cx: &App) -> Option<RowChange> {
        let staging = &self.state.read(cx).browse(self.browse?)?.staging;
        if staging.mark_of(row).is_some() {
            return Some(RowChange::Rejected);
        }
        match row {
            RowRef::New(_) => Some(RowChange::New),
            RowRef::Loaded(index) if staging.is_deleted(index) => Some(RowChange::Deleted),
            RowRef::Loaded(_) => None,
        }
    }

    /// The grid row that shows `row`.
    pub fn grid_row(&self, row: RowRef, cx: &App) -> usize {
        match row {
            RowRef::New(index) => index,
            RowRef::Loaded(index) => index as usize + self.new_row_count(cx),
        }
    }

    /// Forgets the cached rows after the buffer was reloaded and asks for the visible ones.
    pub fn reload(&mut self, total_rows: u64, cx: &mut App) {
        let requests = self.cache.reset(total_rows);
        self.fetch(requests, cx);
    }

    #[cfg(test)]
    pub fn cached_windows(&self) -> usize {
        self.cache.cached_windows()
    }

    pub fn set_total_rows(&mut self, total_rows: u64, cx: &mut App) {
        let requests = self.cache.set_total_rows(total_rows);
        self.fetch(requests, cx);
    }

    pub fn apply_window(&mut self, start: u64, rows: Vec<Vec<Value>>) {
        self.cache.apply_window(start, rows);
    }

    fn text_width(&self, text: &str, window: &Window, cx: &App) -> f32 {
        let font_size = cx.theme().font_size;
        let mut font = window.text_style().font();
        font.family = cx.theme().font_family.clone();
        let run = TextRun {
            len: text.len(),
            font,
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window.text_system().shape_line(
            SharedString::from(text.to_owned()),
            font_size,
            &[run],
            None,
        );
        f32::from(line.width)
    }

    fn fetch(&mut self, requests: Vec<FetchRequest>, cx: &mut App) {
        let commands = requests
            .into_iter()
            .map(|request| Command::FetchRows {
                result: self.result,
                start: request.start,
                count: request.count,
            })
            .collect();
        client::dispatch(&self.sink, &self.state, commands, cx);
    }
}

fn grid_column(meta: &ColumnMeta) -> Column {
    let column = Column::new(meta.name.clone(), meta.name.clone()).width(px(column_width(meta)));
    if is_numeric_type(&meta.type_name) {
        column.text_right()
    } else {
        column
    }
}

fn column_width(meta: &ColumnMeta) -> f32 {
    let name_width = meta.name.chars().count() as f32 * 8.0 + 32.0;
    let type_width = match meta.type_name.as_str() {
        "boolean" | "bool" => 80.0,
        "bigint" | "integer" | "int" | "smallint" => 100.0,
        "timestamp" | "timestamptz" | "datetime" => 180.0,
        "uuid" => 300.0,
        "text" | "jsonb" | "json" | "varchar" => 220.0,
        _ => 140.0,
    };
    name_width.max(type_width).min(420.0)
}

impl TableDelegate for GridDelegate {
    fn columns_count(&self, _cx: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, cx: &App) -> usize {
        let loaded = usize::try_from(self.cache.total_rows()).unwrap_or(usize::MAX);
        loaded.saturating_add(self.new_row_count(cx))
    }

    fn column(&self, column_index: usize, _cx: &App) -> Column {
        self.columns[column_index].clone()
    }

    // @NOTE: only query results come through here: a browse grid selects cells, and the
    // table gives those no menu, so its panel opens one itself.
    fn context_menu(
        &mut self,
        _row_index: usize,
        menu: PopupMenu,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        if self.browse.is_some() {
            return menu;
        }
        let exportable = self.state.read(cx).export_origin(self.result).is_some();
        let menu = toolbar::menu_entry(menu, ActionId::AutosizeColumns, true);
        toolbar::menu_entry(menu, ActionId::ExportCsv, exportable)
    }

    fn render_th(
        &mut self,
        column_index: usize,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let name = self.columns[column_index].name.clone();
        let key_label = self
            .browse
            .filter(|_| self.key_columns.contains(&column_index))
            .and_then(|id| self.state.read(cx).browse(id)?.key_label());
        let header = div().w_full().child(name);
        let Some(key_label) = key_label else {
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
        let header = self.columns.get(column_index)?.name.clone();
        // @NOTE: only rows in the window cache are measured; the rest stay in the Core, so
        // the width can grow after a scroll loads longer values. Only the longest strings
        // are shaped, to keep the double-click instant.
        let candidates = longest_texts(self.cache.column_texts(column_index), MEASURED_CELLS);
        let header_width = self.text_width(&header, window, cx);
        let cell_widths = candidates
            .into_iter()
            .map(|text| self.text_width(text, window, cx));
        Some(px(fit_content_width(header_width, cell_widths)))
    }

    fn has_more(&self, cx: &App) -> bool {
        let Some(browse) = self.browse else {
            return false;
        };
        !self.editing && self.state.read(cx).browse_wants_more(browse)
    }

    fn load_more(&mut self, _window: &mut Window, cx: &mut Context<TableState<Self>>) {
        let Some(browse) = self.browse else {
            return;
        };
        // @NOTE: the table calls this a frame after `has_more`, when an edit may have started.
        if self.editing {
            return;
        }
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.load_more_browse(browse)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    fn visible_rows_changed(
        &mut self,
        visible_range: Range<usize>,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let new_rows = self.new_row_count(cx);
        let start = visible_range.start.saturating_sub(new_rows) as u64;
        let end = visible_range.end.saturating_sub(new_rows) as u64;
        let range = start..end.max(start);
        let requests = self.cache.visible_changed(range);
        self.fetch(requests, cx);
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
        if let Some((row, column, input)) = &self.editor
            && *row == row_index
            && *column == column_index
        {
            return div()
                .debug_selector(|| "cell-editor".to_string())
                .size_full()
                .child(Textarea::new(input).appearance(false).bordered(false))
                .into_any_element();
        }
        let row = self.row_ref(row_index, cx);
        let change = self.row_change(row, cx);
        let staged = self
            .browse
            .and_then(|id| self.state.read(cx).browse(id))
            .and_then(|model| model.staging.value(row, column_index as u32))
            .map(display_edit_value);
        let edited = staged.is_some() && matches!(row, RowRef::Loaded(_));
        let cell = match (staged, row) {
            (Some(shown), _) => Some((shown.text, shown.is_null)),
            // @NOTE: a new row's cell that was never typed in is at its default.
            (None, RowRef::New(_)) => Some(("DEFAULT".to_string(), true)),
            (None, RowRef::Loaded(index)) => match self.cache.cell(index, column_index) {
                CellLookup::Ready(cell) => Some((cell.text.clone(), cell.is_null)),
                CellLookup::Loading => None,
            },
        };
        let Some((text, muted)) = cell else {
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
        let mut content = div().relative().child(SharedString::from(text));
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
        let bar = (change == Some(RowChange::Rejected) && column_index == 0).then(|| {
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
        let row = self.row_ref(row_index, cx);
        let staged = self
            .browse
            .and_then(|id| self.state.read(cx).browse(id))
            .and_then(|model| model.staging.value(row, column_index as u32))
            .map(display_edit_value);
        if let Some(shown) = staged {
            return shown.text;
        }
        match row {
            RowRef::New(_) => "DEFAULT".to_string(),
            RowRef::Loaded(index) => match self.cache.cell(index, column_index) {
                CellLookup::Ready(cell) => cell.text.clone(),
                CellLookup::Loading => String::new(),
            },
        }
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
            .child(crate::i18n::text("result.no_rows"))
    }
}
