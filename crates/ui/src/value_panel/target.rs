//! The cell the panel is about, and what line 1 says of it.

use dbased_commands::{EditValue, Value};
use gpui::{App, Entity};

use super::{Source, ValuePanel};
use crate::{
    grid::Grid,
    state::{CellKey, GridSelection, RowRef},
};

/// The active cell of a grid (docs/PROJECT.md 22.1), whatever is selected around it.
pub fn active_cell(grid: &Entity<Grid>, cx: &App) -> Option<(usize, usize)> {
    match grid.read(cx).selection(cx) {
        GridSelection::None => None,
        GridSelection::Cells { active, .. }
        | GridSelection::Rows { active, .. }
        | GridSelection::Columns { active, .. }
        | GridSelection::All { active } => Some(active),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub column: String,
    pub type_name: String,
    /// Counted from 1 as the grid numbers them; `None` for a new row.
    pub row_number: Option<u64>,
    pub is_edited: bool,
}

impl ValuePanel {
    /// The key and the header of the active cell, unless they are the ones wanted already.
    pub(super) fn changed_target(&self, cx: &App) -> Option<Option<(CellKey, Header)>> {
        let Some(found) = self.target(cx) else {
            return self.follow.wanted().is_some().then_some(None);
        };
        let (key, column) = found;
        if self.follow.wanted() == Some(&key) {
            return None;
        }
        let header = self.header_of(&key, column, cx)?;
        Some(Some((key, header)))
    }

    fn target(&self, cx: &App) -> Option<(CellKey, usize)> {
        let (grid_row, column) = active_cell(&self.grid, cx)?;
        let delegate = self.grid.read(cx).delegate(cx);
        if grid_row >= delegate.rows_count(cx) || column >= delegate.columns_count() {
            return None;
        }
        let row = delegate.row_ref(grid_row, cx);
        let staged = delegate.staged_value(row, column, cx);
        let reloads = match self.source {
            Source::Result(result) => {
                let model = self.state.read(cx).result(result)?;
                model.replaced + model.order.reorders
            }
            Source::Browse(browse) => self.state.read(cx).browse(browse)?.reloads,
        };
        let staged = match row {
            // @NOTE: a new row's cell that was never typed in is at its default.
            RowRef::New(_) => Some(staged.unwrap_or(EditValue::Default)),
            RowRef::Loaded(_) => staged,
        };
        let key = CellKey {
            result: delegate.result(),
            row,
            column: column as u32,
            staged,
            reloads,
        };
        Some((key, column))
    }

    fn header_of(&self, key: &CellKey, column: usize, cx: &App) -> Option<Header> {
        let state = self.state.read(cx);
        let meta = match self.source {
            Source::Result(result) => state.result(result)?.columns.get(column)?,
            Source::Browse(browse) => {
                let info = state.browse(browse)?.info.as_ref()?;
                &info.columns.get(column)?.meta
            }
        };
        let row_number = match key.row {
            RowRef::Loaded(index) => Some(index + 1),
            RowRef::New(_) => None,
        };
        Some(Header {
            column: meta.name.clone(),
            type_name: meta.type_name.clone(),
            row_number,
            is_edited: key.staged.is_some() && row_number.is_some(),
        })
    }

    /// The name of the table, or "result", for the file a value is saved as.
    pub(super) fn source_name(&self, cx: &App) -> String {
        match self.source {
            Source::Result(_) => crate::i18n::text("value.result_name").to_string(),
            Source::Browse(browse) => {
                let model = self.state.read(cx).browse(browse);
                model.map_or_else(String::new, |model| model.table.name.clone())
            }
        }
    }
}

/// The value a staged edit stands for; `None` for the column's default.
pub(super) fn staged_value(staged: &EditValue) -> Option<Value> {
    match staged {
        EditValue::Text(text) => Some(Value::Text(text.clone())),
        EditValue::Null => Some(Value::Null),
        EditValue::Default => None,
    }
}
