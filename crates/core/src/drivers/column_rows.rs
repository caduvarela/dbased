//! Turns the rows of a batched column query back into one column list per table.

use crate::{Column, TableRef};

/// One column and the table it belongs to.
pub(super) type ColumnRow = (TableRef, Column);

// @NOTE: rows of two tables may interleave when the server matches two asked names to one
// table, so grouping does not rely on their order. A batch is small (docs/PROJECT.md 15.3).
pub(super) fn group_by_table(rows: Vec<ColumnRow>) -> Vec<(TableRef, Vec<Column>)> {
    let mut tables: Vec<(TableRef, Vec<Column>)> = Vec::new();
    for (table, column) in rows {
        match tables.iter_mut().find(|(known, _)| *known == table) {
            Some((_, columns)) => columns.push(column),
            None => tables.push((table, vec![column])),
        }
    }
    tables
}
