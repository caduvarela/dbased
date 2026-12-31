use std::{ops::Range, sync::Arc};

use dbased_commands::{
    BrowseId, ColumnMeta, Command, CopySelection, EditValue, LimitKey, ResultId, SortKey, Value,
};
use gpui::{App, Entity, SharedString, TextRun, Window};
use gpui_component::{ActiveTheme as _, input::TextareaState};

use crate::{
    client::{self, CommandSink},
    state::{
        CellLookup, CopyStatus, Extent, FetchRequest, GridLinks, GridSelection, KeyLink,
        MEASURED_CELLS, RowRef, UiState, ValueKind, WindowCache, copy_selection,
        display_edit_value, fit_content_width, is_numeric_type, longest_texts, value_kind,
    },
};

/// What a grid shows, from a bounded window cache (docs/PROJECT.md 6.3). Rows are pulled with
/// `FetchRows` and arrive as `RowsWindow`; nothing is pushed.
pub struct GridDelegate {
    result: ResultId,
    columns: Vec<GridColumn>,
    cache: WindowCache,
    sink: CommandSink,
    state: Entity<UiState>,
    /// Set for a table browse: scrolling near the end loads the next portion.
    browse: Option<BrowseId>,
    key_columns: Vec<usize>,
    /// Where the foreign keys of the columns lead.
    links: Arc<GridLinks>,
    /// What an empty grid says instead of "No rows".
    empty_text: Option<SharedString>,
    /// The cell being edited: the grid row, the column and its text field.
    editor: Option<(usize, usize, Entity<TextareaState>)>,
    /// An edit is in progress, from the fetch of its row until its field closes.
    editing: bool,
    /// How many times a cell was asked what it shows.
    #[cfg(test)]
    asked: std::cell::Cell<usize>,
}

/// How a whole row stands against the staged changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowChange {
    New,
    Deleted,
    /// The last apply refused this row.
    Rejected,
}

pub struct GridColumn {
    pub name: SharedString,
    pub width: f32,
    pub numeric: bool,
    pub kind: ValueKind,
    /// Identifies a row of a table browse.
    pub key: bool,
    /// Left out of the grid and of what is copied from it.
    pub hidden: bool,
    /// Part of a foreign key, so its cells can have an arrow.
    pub linked: bool,
}

/// One cell as it is to be drawn.
pub struct CellView {
    /// None while the row is on its way.
    pub value: Option<ShownValue>,
    pub change: Option<RowChange>,
    /// A loaded cell with a staged value.
    pub edited: bool,
}

impl CellView {
    /// The text as shown; empty while the row is on its way.
    pub fn text(&self) -> String {
        self.value
            .as_ref()
            .map_or_else(String::new, |value| value.text.to_string())
    }
}

pub struct ShownValue {
    pub text: SharedString,
    /// NULL and DEFAULT, told apart from text that reads the same.
    pub muted: bool,
}

/// The room at the right end of a cell for the arrow of a foreign key.
pub(super) const ARROW_WIDTH: f32 = 20.0;

/// The room a header's icon and the gap after it take.
pub(super) const HEADER_ICON_ROOM: f32 = 20.0;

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
            links: Arc::default(),
            empty_text: None,
            editor: None,
            editing: false,
            #[cfg(test)]
            asked: Default::default(),
        }
    }

    /// Turns the grid into the one of a browse (docs/PROJECT.md 13.1): `key_columns` get a
    /// mark in their header and the end of the loaded rows asks for more.
    pub fn with_browse(mut self, browse: BrowseId, key_columns: &[u32]) -> Self {
        self.browse = Some(browse);
        self.key_columns = key_columns.iter().map(|index| *index as usize).collect();
        for index in &self.key_columns {
            if let Some(column) = self.columns.get_mut(*index) {
                column.key = true;
            }
        }
        self
    }

    pub fn set_links(&mut self, links: Arc<GridLinks>) {
        for (index, column) in self.columns.iter_mut().enumerate() {
            column.linked = links.has_keys(index);
        }
        self.links = links;
    }

    pub fn links(&self) -> &Arc<GridLinks> {
        &self.links
    }

    pub fn set_empty_text(&mut self, text: Option<SharedString>) {
        self.empty_text = text;
    }

    pub fn empty_text(&self) -> Option<SharedString> {
        self.empty_text.clone()
    }

    /// The keys a cell leads along: those whose columns all hold a whole value in its row.
    pub fn followable<'a>(
        &'a self,
        row_index: usize,
        column_index: usize,
        cx: &'a App,
    ) -> impl Iterator<Item = &'a KeyLink> {
        let keys = self.links.keys_of(column_index);
        keys.filter(move |key| {
            key.columns
                .iter()
                .all(|column| self.has_value(row_index, *column, true, cx))
        })
    }

    pub fn has_arrow(&self, row_index: usize, column_index: usize, cx: &App) -> bool {
        self.followable(row_index, column_index, cx)
            .next()
            .is_some()
    }

    /// Whether the cell holds a value that can pick rows; `whole` also asks that the grid has
    /// all of it.
    pub fn has_value(&self, row_index: usize, column_index: usize, whole: bool, cx: &App) -> bool {
        let row = self.row_ref(row_index, cx);
        match (self.staged_value(row, column_index, cx), row) {
            (Some(EditValue::Text(text)), _) => {
                !whole || text.chars().nth(self.cell_characters(cx)).is_none()
            }
            (Some(_), _) | (None, RowRef::New(_)) => false,
            (None, RowRef::Loaded(index)) => matches!(
                self.cache.cell(index, column_index),
                CellLookup::Ready(cell) if !cell.is_null && !(whole && cell.cut)
            ),
        }
    }

    pub fn extent(&self, cx: &App) -> Extent {
        Extent {
            rows: self.rows_count(cx),
            columns: self.columns_count(),
        }
    }

    /// The selection as the Core takes it.
    pub fn copy_selection(&self, selection: &GridSelection, cx: &App) -> CopySelection {
        let staging = self
            .browse
            .and_then(|id| self.state.read(cx).browse(id))
            .map(|model| &model.staging);
        let mut asked = copy_selection(selection, self.extent(cx), self.new_row_count(cx), staging);
        if self.shown_column_count() < self.columns_count() {
            self.leave_out_hidden(&mut asked);
        }
        asked
    }

    /// What is copied is what is seen.
    fn leave_out_hidden(&self, asked: &mut CopySelection) {
        let shown = |column: u32| {
            let column = self.columns.get(column as usize);
            column.is_some_and(|column| !column.hidden)
        };
        asked.columns.retain(|column| shown(*column));
        for change in &mut asked.staged {
            if let dbased_commands::RowChange::Insert { cells }
            | dbased_commands::RowChange::Update { cells, .. } = change
            {
                cells.retain(|cell| shown(cell.column));
            }
        }
    }

    pub fn shown_column_count(&self) -> usize {
        self.columns.iter().filter(|column| !column.hidden).count()
    }

    pub fn hidden_columns(&self) -> Vec<usize> {
        let columns = self.columns.iter().enumerate();
        let hidden = columns.filter(|(_, column)| column.hidden);
        hidden.map(|(index, _)| index).collect()
    }

    pub fn set_column_hidden(&mut self, column_index: usize, hidden: bool) {
        if let Some(column) = self.columns.get_mut(column_index) {
            column.hidden = hidden;
        }
    }

    /// The order the header marks.
    pub fn sort_mark(&self, cx: &App) -> Option<SortKey> {
        let state = self.state.read(cx);
        match self.browse {
            Some(browse) => state.browse(browse)?.marked_sort(),
            None => state.result(self.result)?.order.marked(),
        }
    }

    pub fn request_sort(&mut self, sort: Option<SortKey>, cx: &mut App) {
        let (browse, result, editing) = (self.browse, self.result, self.editing);
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            match browse {
                // @NOTE: the edit being typed is for the row in that place.
                Some(_) if editing => {
                    state.refuse_sort_of_staged_rows();
                    Vec::new()
                }
                Some(browse) => state.sort_browse(browse, sort),
                None => state.sort_result(result, sort),
            }
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    /// What is known about a copy of exactly this selection of this grid.
    pub fn copy_status<'a>(
        &self,
        selection: &GridSelection,
        cx: &'a App,
    ) -> Option<&'a CopyStatus> {
        self.state.read(cx).copy.status(self.result, selection)
    }

    /// Whether these are still the grid's columns.
    pub fn shows(&self, columns: &[ColumnMeta]) -> bool {
        let names = columns.iter().map(|column| column.name.as_str());
        names.eq(self.columns.iter().map(|column| column.name.as_ref()))
    }

    pub fn result(&self) -> ResultId {
        self.result
    }

    /// The value staged for a cell of a browse, if one is.
    pub fn staged_value(&self, row: RowRef, column_index: usize, cx: &App) -> Option<EditValue> {
        let model = self.state.read(cx).browse(self.browse?)?;
        model.staging.value(row, column_index as u32).cloned()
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
    pub(super) fn new_row_count(&self, cx: &App) -> usize {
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

    pub fn apply_window(&mut self, start: u64, rows: Vec<Vec<Value>>, cell_characters: usize) {
        self.cache.apply_window(start, rows, cell_characters);
    }

    pub fn columns_count(&self) -> usize {
        self.columns.len()
    }

    pub fn column(&self, column_index: usize) -> &GridColumn {
        &self.columns[column_index]
    }

    /// The loaded rows and the new ones above them.
    pub fn rows_count(&self, cx: &App) -> usize {
        let loaded = usize::try_from(self.cache.total_rows()).unwrap_or(usize::MAX);
        loaded.saturating_add(self.new_row_count(cx))
    }

    /// The tooltip of a column that identifies a row.
    pub fn key_label(&self, column_index: usize, cx: &App) -> Option<String> {
        let browse = self
            .browse
            .filter(|_| self.key_columns.contains(&column_index))?;
        self.state.read(cx).browse(browse)?.key_label()
    }

    /// The row and column that hold the text field.
    #[cfg(not(feature = "table-grid"))]
    pub fn editing_cell(&self) -> Option<(usize, usize)> {
        self.editor.as_ref().map(|(row, column, _)| (*row, *column))
    }

    /// The text field, if this is the cell being edited.
    pub fn editor_at(
        &self,
        row_index: usize,
        column_index: usize,
    ) -> Option<&Entity<TextareaState>> {
        let (row, column, input) = self.editor.as_ref()?;
        (*row == row_index && *column == column_index).then_some(input)
    }

    fn cell_characters(&self, cx: &App) -> usize {
        let limits = self.state.read(cx).limits;
        limits.count(LimitKey::CellCharacters)
    }

    pub fn cell_view(&self, row_index: usize, column_index: usize, cx: &App) -> CellView {
        #[cfg(test)]
        self.asked.set(self.asked.get() + 1);
        let row = self.row_ref(row_index, cx);
        let change = self.row_change(row, cx);
        let staged = self
            .browse
            .and_then(|id| self.state.read(cx).browse(id))
            .and_then(|model| model.staging.value(row, column_index as u32))
            .map(|value| display_edit_value(value, self.cell_characters(cx)));
        let edited = staged.is_some() && matches!(row, RowRef::Loaded(_));
        let value = match (staged, row) {
            (Some(shown), _) => Some((shown.text, shown.is_null)),
            // @NOTE: a new row's cell that was never typed in is at its default.
            (None, RowRef::New(_)) => Some(("DEFAULT".to_string(), true)),
            (None, RowRef::Loaded(index)) => match self.cache.cell(index, column_index) {
                CellLookup::Ready(cell) => Some((cell.text.clone(), cell.is_null)),
                CellLookup::Loading => None,
            },
        };
        CellView {
            value: value.map(|(text, muted)| ShownValue {
                text: text.into(),
                muted,
            }),
            change,
            edited,
        }
    }

    #[cfg(test)]
    pub fn take_asked(&self) -> usize {
        self.asked.take()
    }

    /// The text of a cell as shown.
    #[cfg(any(test, feature = "table-grid"))]
    pub fn cell_text(&self, row_index: usize, column_index: usize, cx: &App) -> String {
        self.cell_view(row_index, column_index, cx).text()
    }

    /// The width that shows the header and the cached cells of a column.
    pub fn fit_width(&self, column_index: usize, window: &Window, cx: &App) -> Option<f32> {
        let header = &self.columns.get(column_index)?.name;
        // @NOTE: only rows in the window cache are measured; the rest stay in the Core, so
        // the width can grow after a scroll loads longer values. Only the longest strings
        // are shaped, to keep the double-click instant.
        let candidates = longest_texts(self.cache.column_texts(column_index), MEASURED_CELLS);
        let header_width = self.text_width(header, window, cx) + HEADER_ICON_ROOM;
        let cell_widths = candidates
            .into_iter()
            .map(|text| self.text_width(text, window, cx));
        let linked = self
            .columns
            .get(column_index)
            .is_some_and(|column| column.linked);
        let arrow = if linked { ARROW_WIDTH } else { 0.0 };
        Some(fit_content_width(header_width, cell_widths) + arrow)
    }

    pub fn has_more(&self, cx: &App) -> bool {
        let state = self.state.read(cx);
        match self.browse {
            Some(browse) => !self.editing && state.browse_wants_more(browse),
            None => state.scroll_loads_more(self.result),
        }
    }

    pub fn load_more(&mut self, cx: &mut App) {
        // @NOTE: the grid calls this a frame after `has_more`, when an edit may have started
        // or the pause ended.
        if !self.has_more(cx) {
            return;
        }
        let (browse, result) = (self.browse, self.result);
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            match browse {
                Some(browse) => state.load_more_browse(browse),
                None => state.load_more_result(result, None),
            }
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    pub fn visible_rows_changed(&mut self, visible_range: Range<usize>, cx: &mut App) {
        let new_rows = self.new_row_count(cx);
        let start = visible_range.start.saturating_sub(new_rows) as u64;
        let end = visible_range.end.saturating_sub(new_rows) as u64;
        let range = start..end.max(start);
        let requests = self.cache.visible_changed(range);
        self.fetch(requests, cx);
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
                whole: false,
            })
            .collect();
        client::dispatch(&self.sink, &self.state, commands, cx);
    }
}

fn grid_column(meta: &ColumnMeta) -> GridColumn {
    GridColumn {
        name: meta.name.clone().into(),
        width: column_width(meta),
        numeric: is_numeric_type(&meta.type_name),
        kind: value_kind(&meta.type_name),
        key: false,
        hidden: false,
        linked: false,
    }
}

fn column_width(meta: &ColumnMeta) -> f32 {
    let name_width = meta.name.chars().count() as f32 * 8.0 + 32.0 + HEADER_ICON_ROOM;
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
