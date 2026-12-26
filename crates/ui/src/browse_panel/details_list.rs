//! One list of a structure view: the virtualized table of docs/PROJECT.md 6.3 over rows held
//! in memory, so only what is on screen is built.

use gpui::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Size,
    table::{Column, TableDelegate, TableState},
};

use super::details_text::{List, Row};
use crate::icons::with_hint;

/// Roughly how wide a character of the interface font is, to size a column.
const CHARACTER_WIDTH: f32 = 7.5;
/// A narrow guess: a tooltip too many is better than cut text without one.
const NARROWEST_CHARACTER: f32 = 5.5;
const MINIMUM_WIDTH: f32 = 48.0;
const MAXIMUM_WIDTH: f32 = 420.0;

pub struct ListDelegate {
    columns: Vec<Column>,
    widths: Vec<f32>,
    rows: Vec<Row>,
}

impl ListDelegate {
    pub fn new(list: &List) -> Self {
        let widths: Vec<f32> = (0..list.headers.len())
            .map(|index| column_width(list, index))
            .collect();
        let columns = list
            .headers
            .iter()
            .zip(&widths)
            .enumerate()
            .map(|(index, (header, width))| {
                let title = crate::i18n::text(header);
                Column::new(format!("column-{index}"), title).width(px(*width))
            })
            .collect();
        Self {
            columns,
            widths,
            rows: list.rows.clone(),
        }
    }

    pub fn row(&self, row: usize) -> Option<&Row> {
        self.rows.get(row)
    }

    pub fn set_widths(&mut self, widths: Vec<f32>) {
        self.widths = widths;
    }

    pub fn text(&self, row: usize, column: usize) -> Option<&str> {
        let cell = self.rows.get(row)?.cells.get(column)?;
        Some(&cell.text)
    }
}

fn column_width(list: &List, index: usize) -> f32 {
    let header = crate::i18n::text(list.headers[index]).chars().count();
    let longest = list
        .rows
        .iter()
        .filter_map(|row| row.cells.get(index))
        .map(|cell| cell.text.chars().count())
        .max()
        .unwrap_or(0);
    let padding = Size::default().table_cell_padding();
    let around = f32::from(padding.left + padding.right) + 8.0;
    let width = header.max(longest) as f32 * CHARACTER_WIDTH + around;
    width.clamp(MINIMUM_WIDTH, MAXIMUM_WIDTH)
}

impl TableDelegate for ListDelegate {
    fn columns_count(&self, _cx: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, _cx: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, column: usize, _cx: &App) -> Column {
        self.columns[column].clone()
    }

    fn render_td(
        &mut self,
        row: usize,
        column: usize,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(cell) = self.rows.get(row).and_then(|row| row.cells.get(column)) else {
            return div().into_any_element();
        };
        let width = self.widths.get(column).copied().unwrap_or(MINIMUM_WIDTH);
        let may_be_cut = cell.text.chars().count() as f32 * NARROWEST_CHARACTER > width - 16.0;
        let text = div()
            .truncate()
            .when(cell.muted, |text| {
                text.text_color(cx.theme().muted_foreground)
            })
            .child(SharedString::from(cell.text.replace('\n', " ")));
        let hint = cell
            .hint
            .clone()
            .or_else(|| may_be_cut.then(|| cell.text.clone()));
        let Some(hint) = hint else {
            return text.into_any_element();
        };
        let id = SharedString::from(format!("detail-cell-{row}-{column}"));
        with_hint(id, hint, text)
            .debug_selector(move || format!("detail-hint-{row}-{column}"))
            .w_full()
            .into_any_element()
    }

    fn cell_text(&self, row: usize, column: usize, _cx: &App) -> String {
        self.text(row, column).unwrap_or_default().to_string()
    }
}
