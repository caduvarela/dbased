use dbased_commands::CoreSentence;
use std::collections::HashSet;

use dbased_commands::{ChangeSet, EditValue, KeyMode, RowChange, Value};

use super::builder::LoadedRow;
use super::dialect::EditDialect;
use super::shape::TableShape;
use crate::CoreError;

/// The checks of docs/PROJECT.md 13.6 step 1. Every violation is a UI bug, not a user error,
/// and fails before any SQL runs.
pub fn validate_changes(
    dialect: &dyn EditDialect,
    shape: &TableShape,
    changes: &ChangeSet,
    loaded_count: u64,
    loaded: &dyn Fn(u64) -> Option<LoadedRow>,
) -> Result<(), CoreError> {
    if shape.read_only.is_some() {
        return Err(invalid("the browse is read-only"));
    }
    match changes.key {
        KeyMode::Identity if !shape.has_identity() => {
            return Err(invalid("the table has no row identity"));
        }
        KeyMode::AllColumns if shape.has_identity() => {
            return Err(invalid(
                "the all-columns key is only for tables without a row identity",
            ));
        }
        KeyMode::Identity | KeyMode::AllColumns => {}
    }
    if changes.changes.is_empty() {
        return Err(invalid("the change set is empty"));
    }
    let mut named_rows = HashSet::new();
    for change in &changes.changes {
        validate_change(
            dialect,
            shape,
            change,
            loaded_count,
            loaded,
            &mut named_rows,
        )?;
    }
    Ok(())
}

fn validate_change(
    dialect: &dyn EditDialect,
    shape: &TableShape,
    change: &RowChange,
    loaded_count: u64,
    loaded: &dyn Fn(u64) -> Option<LoadedRow>,
    named_rows: &mut HashSet<u64>,
) -> Result<(), CoreError> {
    let (row, cells, is_insert) = match change {
        RowChange::Update { row, cells } => (Some(*row), cells.as_slice(), false),
        RowChange::Insert { cells } => (None, cells.as_slice(), true),
        RowChange::Delete { row } => (Some(*row), [].as_slice(), false),
    };
    let loaded_row = match row {
        Some(row) => {
            if row >= loaded_count {
                return Err(invalid(CoreSentence::RowNotLoaded.english()));
            }
            if !named_rows.insert(row) {
                return Err(invalid("a row is named twice"));
            }
            Some(loaded(row).ok_or_else(|| invalid(CoreSentence::RowNotLoaded.english()))?)
        }
        None => None,
    };
    if matches!(change, RowChange::Update { .. }) && cells.is_empty() {
        return Err(invalid("an update names no cells"));
    }
    let mut named_columns = HashSet::new();
    for cell in cells {
        if !named_columns.insert(cell.column) {
            return Err(invalid("a column is named twice in one change"));
        }
        let Some(column) = shape.columns.get(cell.column as usize) else {
            return Err(invalid(CoreSentence::ColumnNotEditable.english()));
        };
        if column.read_only.is_some() {
            return Err(invalid(CoreSentence::ColumnNotEditable.english()));
        }
        if cell.value == EditValue::Default && !is_insert {
            return Err(invalid(CoreSentence::DefaultOnlyNewRow.english()));
        }
        let holds_blob = loaded_row
            .as_ref()
            .and_then(|row| row.values.get(cell.column as usize))
            .is_some_and(|value| matches!(value, Value::Bytes(_)));
        if holds_blob && dialect.blob_cells_are_read_only() {
            return Err(invalid("the cell holds a BLOB and cannot be edited"));
        }
    }
    Ok(())
}

fn invalid(reason: &'static str) -> CoreError {
    CoreError::InvalidChange(reason)
}
