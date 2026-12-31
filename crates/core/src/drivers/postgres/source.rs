//! Which table each column of a result comes from (docs/PROJECT.md 22.5). The server reports
//! numbers; their names are read only when an `INSERT` is copied.

use sqlx::Row as _;
use sqlx::postgres::types::Oid;
use sqlx::postgres::{PgColumn, PgPool};

use crate::{
    ColumnSource, CoreError, NamedColumn, NamedSource, SourceColumn, SourceTable, TableRef,
};

use super::errors::map_sqlx_error;

pub(super) fn column_origins(columns: &[PgColumn]) -> Vec<Option<ColumnSource>> {
    columns.iter().map(column_origin).collect()
}

fn column_origin(column: &PgColumn) -> Option<ColumnSource> {
    let table = column.relation_id()?;
    // @NOTE: system columns have negative numbers and cannot be written.
    let number = column
        .relation_attribute_no()
        .filter(|number| *number > 0)?;
    Some(ColumnSource {
        table: SourceTable::Oid(table.0),
        column: SourceColumn::Number(number),
    })
}

const NAMES: &str = "SELECT n.nspname::text, c.relname::text, a.attnum, a.attname::text, \
        a.attgenerated <> '', a.attidentity = 'a' \
    FROM pg_catalog.pg_class c \
    JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
    JOIN pg_catalog.pg_attribute a ON a.attrelid = c.oid \
    WHERE c.oid = $1 AND a.attnum = ANY($2) AND NOT a.attisdropped";

const COLUMN_NAMES: &str = "\
    SELECT asked.position, n.nspname::text, c.relname::text, a.attname::text \
    FROM unnest($1::oid[], $2::int2[]) WITH ORDINALITY AS asked(relation, number, position) \
    JOIN pg_attribute a ON a.attrelid = asked.relation AND a.attnum = asked.number \
        AND NOT a.attisdropped \
    JOIN pg_class c ON c.oid = a.attrelid \
    JOIN pg_namespace n ON n.oid = c.relnamespace";

pub(super) async fn name_columns(
    pool: &PgPool,
    columns: &[(u32, i16)],
) -> Result<Vec<Option<(TableRef, String)>>, CoreError> {
    let tables: Vec<Oid> = columns.iter().map(|(table, _)| Oid(*table)).collect();
    let numbers: Vec<i16> = columns.iter().map(|(_, number)| *number).collect();
    let rows = sqlx::query(COLUMN_NAMES)
        .bind(tables)
        .bind(numbers)
        .fetch_all(pool)
        .await
        .map_err(map_sqlx_error)?;
    let mut named = vec![None; columns.len()];
    for row in &rows {
        let position: i64 = row.try_get(0).map_err(map_sqlx_error)?;
        let table = TableRef {
            schema: typed_schema(row.try_get(1).map_err(map_sqlx_error)?),
            name: row.try_get(2).map_err(map_sqlx_error)?,
        };
        let column = row.try_get(3).map_err(map_sqlx_error)?;
        let slot = usize::try_from(position - 1)
            .ok()
            .and_then(|position| named.get_mut(position));
        if let Some(slot) = slot {
            *slot = Some((table, column));
        }
    }
    Ok(named)
}

// @NOTE: each session has a numbered temporary schema, which `pg_temp` stands for.
fn typed_schema(schema: String) -> String {
    if schema.starts_with("pg_temp_") {
        "pg_temp".to_owned()
    } else {
        schema
    }
}

pub(super) async fn name_source(
    pool: &PgPool,
    table: u32,
    numbers: &[i16],
) -> Result<Option<NamedSource>, CoreError> {
    let rows = sqlx::query(NAMES)
        .bind(Oid(table))
        .bind(numbers)
        .fetch_all(pool)
        .await
        .map_err(map_sqlx_error)?;
    let Some(first) = rows.first() else {
        return Ok(None);
    };
    let schema: String = first.try_get(0).map_err(map_sqlx_error)?;
    let schema = typed_schema(schema);
    let name = first.try_get(1).map_err(map_sqlx_error)?;
    let mut columns = Vec::with_capacity(rows.len());
    for row in &rows {
        columns.push(NamedColumn {
            number: row.try_get(2).map_err(map_sqlx_error)?,
            name: row.try_get(3).map_err(map_sqlx_error)?,
            generated: row.try_get(4).map_err(map_sqlx_error)?,
            identity_always: row.try_get(5).map_err(map_sqlx_error)?,
        });
    }
    Ok(Some(NamedSource {
        table: TableRef { schema, name },
        columns,
    }))
}
