use dbased_commands::{ColumnMeta, Value};
use sqlx::sqlite::{SqliteColumn, SqliteRow};
use sqlx::{Column as _, Row as _, TypeInfo as _, ValueRef as _};

use crate::{ColumnSource, CoreError, SourceColumn, SourceTable};

/// The declared type as sqlx coarsely derives it; empty for expressions and unrecognized types.
pub(super) fn column_metadata(columns: &[SqliteColumn]) -> Vec<ColumnMeta> {
    columns
        .iter()
        .map(|column| {
            let type_info = column.type_info();
            let type_name = if type_info.is_null() {
                String::new()
            } else {
                type_info.name().to_owned()
            };
            ColumnMeta {
                name: column.name().to_owned(),
                type_name,
                nullable: None,
            }
        })
        .collect()
}

/// The storage class of each cell picks its variant, never the declared type (12.7).
pub(super) fn convert_row(row: &SqliteRow) -> Result<Vec<Value>, CoreError> {
    (0..row.columns().len())
        .map(|index| convert_cell(row, index))
        .collect()
}

fn convert_cell(row: &SqliteRow, index: usize) -> Result<Value, CoreError> {
    let unreadable = |error| CoreError::Protocol(format!("cannot read column {index}: {error}"));
    let raw = row.try_get_raw(index).map_err(unreadable)?;
    if raw.is_null() {
        return Ok(Value::Null);
    }
    // @NOTE: for a value that is not NULL, this is the storage class of the value itself.
    let storage_class = raw.type_info().name().to_owned();
    let value = match storage_class.as_str() {
        "INTEGER" => Value::Int(row.try_get_unchecked(index).map_err(unreadable)?),
        "REAL" => Value::Float(row.try_get_unchecked(index).map_err(unreadable)?),
        "TEXT" => match row.try_get_unchecked::<String, _>(index) {
            Ok(text) => Value::Text(text),
            // @NOTE: text that is not valid UTF-8 shows its bytes, never a lossy copy.
            Err(_) => Value::Bytes(row.try_get_unchecked(index).map_err(unreadable)?),
        },
        _ => Value::Bytes(row.try_get_unchecked(index).map_err(unreadable)?),
    };
    Ok(value)
}

/// Approximate in-memory size of a row, for the memory cap (2.3).
pub(super) fn estimated_size(row: &[Value]) -> usize {
    row.iter()
        .map(|value| {
            std::mem::size_of::<Value>()
                + match value {
                    Value::Decimal(text)
                    | Value::Text(text)
                    | Value::Timestamp(text)
                    | Value::Date(text)
                    | Value::Time(text)
                    | Value::Uuid(text)
                    | Value::Json(text)
                    | Value::Unknown(text) => text.len(),
                    Value::Bytes(bytes) => bytes.len(),
                    Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) => 0,
                }
        })
        .sum()
}

/// SQLite says the table and column behind a column, also through a view.
pub(super) fn column_origins(columns: &[SqliteColumn]) -> Vec<Option<ColumnSource>> {
    columns.iter().map(column_origin).collect()
}

fn column_origin(column: &SqliteColumn) -> Option<ColumnSource> {
    let origin = column.origin();
    let table_column = origin.table_column()?;
    // @NOTE: a dot is an attached database joined to the table, or part of a name, so it
    // cannot be read.
    if table_column.table.contains('.') {
        return None;
    }
    Some(ColumnSource {
        table: SourceTable::Named {
            schema: None,
            name: table_column.table.to_string(),
        },
        column: SourceColumn::Named(table_column.name.to_string()),
    })
}
