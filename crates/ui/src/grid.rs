use std::ops::Range;

use dbased_commands::{BrowseId, ColumnMeta, Command, ResultId, Value};
use gpui::{
    App, Context, Entity, IntoElement, ParentElement as _, Pixels, SharedString, Styled as _,
    TextRun, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, h_flex,
    table::{Column, TableDelegate, TableState},
};

use crate::{
    client::{self, CommandSink},
    state::{
        CellLookup, FetchRequest, MEASURED_CELLS, UiState, WindowCache, fit_content_width,
        is_numeric_type, longest_texts,
    },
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
        }
    }

    /// Turns the grid into the one of a browse (docs/PROJECT.md 13.1): `key_columns` get a
    /// mark in their header and the end of the loaded rows asks for more.
    pub fn with_browse(mut self, browse: BrowseId, key_columns: &[u32]) -> Self {
        self.browse = Some(browse);
        for index in key_columns {
            let Some(column) = self.columns.get_mut(*index as usize) else {
                continue;
            };
            column.name = format!("{KEY_MARK}{}", column.name).into();
        }
        self
    }

    pub fn total_rows(&self) -> u64 {
        self.cache.total_rows()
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
        for request in requests {
            let command = Command::FetchRows {
                result: self.result,
                start: request.start,
                count: request.count,
            };
            if let Err(failure) = self.sink.send(command) {
                self.state.update(cx, |state, cx| {
                    state.send_failed(failure);
                    cx.notify();
                });
                return;
            }
        }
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

    fn rows_count(&self, _cx: &App) -> usize {
        usize::try_from(self.cache.total_rows()).unwrap_or(usize::MAX)
    }

    fn column(&self, column_index: usize, _cx: &App) -> Column {
        self.columns[column_index].clone()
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
        self.state.read(cx).browse_wants_more(browse)
    }

    fn load_more(&mut self, _window: &mut Window, cx: &mut Context<TableState<Self>>) {
        let Some(browse) = self.browse else {
            return;
        };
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
        let range = visible_range.start as u64..visible_range.end as u64;
        let requests = self.cache.visible_changed(range);
        self.fetch(requests, cx);
    }

    fn render_td(
        &mut self,
        row_index: usize,
        column_index: usize,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        match self.cache.cell(row_index as u64, column_index) {
            CellLookup::Ready(cell) if cell.is_null => div()
                .italic()
                .text_color(cx.theme().muted_foreground)
                .child(SharedString::from(cell.text.clone())),
            CellLookup::Ready(cell) => div().child(SharedString::from(cell.text.clone())),
            CellLookup::Loading => div().child(
                h_flex().h_full().items_center().child(
                    div()
                        .h(px(8.0))
                        .w(px(48.0))
                        .rounded_sm()
                        .bg(cx.theme().skeleton),
                ),
            ),
        }
    }

    fn cell_text(&self, row_index: usize, column_index: usize, _cx: &App) -> String {
        match self.cache.cell(row_index as u64, column_index) {
            CellLookup::Ready(cell) => cell.text.clone(),
            CellLookup::Loading => String::new(),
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
            .child("No rows")
    }
}
