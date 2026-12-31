//! Which table each column of a result comes from (docs/PROJECT.md 22.5).

use sqlx::Column as _;
use sqlx::mysql::MySqlColumn;

use crate::{ColumnSource, SourceColumn, SourceTable};

pub(super) fn column_origins(columns: &[MySqlColumn]) -> Vec<Option<ColumnSource>> {
    columns.iter().map(column_origin).collect()
}

fn column_origin(column: &MySqlColumn) -> Option<ColumnSource> {
    let origin = column.origin();
    let table_column = origin.table_column()?;
    Some(ColumnSource {
        table: source_table(&table_column.table)?,
        column: SourceColumn::Named(table_column.name.to_string()),
    })
}

// @NOTE: sqlx joins database and table with a dot, so a dot in a name leaves it unknown.
fn source_table(joined: &str) -> Option<SourceTable> {
    let (schema, name) = match joined.split_once('.') {
        Some((schema, name)) => (Some(schema), name),
        None => (None, joined),
    };
    if name.contains('.') {
        return None;
    }
    Some(SourceTable::Named {
        schema: schema.map(str::to_owned),
        name: name.to_owned(),
    })
}
