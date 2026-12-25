use std::collections::HashSet;

use dbased_commands::{ObjectKind, ObjectName, ObjectNames};
use sqlx::sqlite::SqlitePool;

use super::super::object_names::NameCollector;
use super::errors::{is_generic_error, map_sqlx_error};
use super::shadow;
use crate::{Column, CoreError, Schema, TableRef, ViewRef};

pub(super) async fn list_schemas(pool: &SqlitePool) -> Result<Vec<Schema>, CoreError> {
    let names = sqlx::query_scalar::<_, String>(
        "SELECT name FROM pragma_database_list WHERE name <> 'temp' ORDER BY seq",
    )
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    Ok(names.into_iter().map(|name| Schema { name }).collect())
}

/// The only schema the pool's connections have besides `temp`.
const MAIN_SCHEMA: &str = "main";

pub(super) async fn list_tables(
    pool: &SqlitePool,
    schema: &str,
) -> Result<Vec<TableRef>, CoreError> {
    let names = sorted_names(pool, schema, ObjectKind::Table).await?;
    Ok(names
        .into_iter()
        .map(|name| TableRef {
            schema: schema.to_owned(),
            name,
        })
        .collect())
}

pub(super) async fn list_views(pool: &SqlitePool, schema: &str) -> Result<Vec<ViewRef>, CoreError> {
    let names = sorted_names(pool, schema, ObjectKind::View).await?;
    Ok(names
        .into_iter()
        .map(|name| ViewRef {
            schema: schema.to_owned(),
            name,
        })
        .collect())
}

pub(super) async fn object_names(
    pool: &SqlitePool,
    limit: usize,
) -> Result<ObjectNames, CoreError> {
    let mut collector = NameCollector::new(list_schemas(pool).await?, limit);
    let rows = main_relations(pool)
        .await?
        .into_iter()
        .map(|object| (MAIN_SCHEMA.to_owned(), object))
        .collect();
    collector.add(rows);
    let mut names = collector.finish();
    names.search_path = vec![MAIN_SCHEMA.to_owned()];
    Ok(names)
}

async fn sorted_names(
    pool: &SqlitePool,
    schema: &str,
    kind: ObjectKind,
) -> Result<Vec<String>, CoreError> {
    if schema != MAIN_SCHEMA {
        return Ok(Vec::new());
    }
    let mut names: Vec<String> = main_relations(pool)
        .await?
        .into_iter()
        .filter(|object| object.kind == kind)
        .map(|object| object.name)
        .collect();
    names.sort_unstable();
    Ok(names)
}

/// The tables, virtual ones included, and views of `main`.
// @NOTE: not `pragma_table_list`, which is quadratic on first use (docs/PROJECT.md 14.3).
async fn main_relations(pool: &SqlitePool) -> Result<Vec<ObjectName>, CoreError> {
    // @NOTE: a virtual table is a table without a root page; only its statement is needed.
    let rows = sqlx::query_as::<_, (String, bool, Option<String>)>(
        "SELECT name, type = 'view', \
         CASE WHEN type = 'table' AND rootpage = 0 THEN sql END \
         FROM main.sqlite_schema \
         WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite!_%' ESCAPE '!'",
    )
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    // @NOTE: SQLite compares these names without regard to ASCII case.
    let shadows: HashSet<String> = rows
        .iter()
        .filter_map(|(name, _, create_sql)| create_sql.as_deref().map(|sql| (name, sql)))
        .flat_map(|(name, sql)| {
            shadow::suffixes(sql)
                .iter()
                .map(move |suffix| format!("{name}_{suffix}").to_ascii_lowercase())
        })
        .collect();
    Ok(rows
        .into_iter()
        .filter(|(name, is_view, _)| *is_view || !shadows.contains(&name.to_ascii_lowercase()))
        .map(|(name, is_view, _)| {
            let kind = if is_view {
                ObjectKind::View
            } else {
                ObjectKind::Table
            };
            ObjectName { kind, name }
        })
        .collect())
}

/// One `list_columns` per table: in process, that costs less than a batched query.
pub(super) async fn columns_of(
    pool: &SqlitePool,
    tables: &[TableRef],
) -> Result<Vec<(TableRef, Vec<Column>)>, CoreError> {
    let mut found = Vec::new();
    for table in tables {
        match list_columns(pool, table).await {
            Ok(columns) if !columns.is_empty() => found.push((table.clone(), columns)),
            Ok(_) => {}
            // @NOTE: a broken view or an unknown schema must not fail the other tables.
            Err(CoreError::Database(error)) if is_generic_error(&error) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(found)
}

pub(super) async fn list_columns(
    pool: &SqlitePool,
    table: &TableRef,
) -> Result<Vec<Column>, CoreError> {
    // @NOTE: `hidden = 1` marks the hidden columns of virtual tables; generated columns stay.
    let rows = sqlx::query_as::<_, (String, String, bool)>(
        "SELECT name, type, \"notnull\" = 0 FROM pragma_table_xinfo(?, ?) \
         WHERE hidden <> 1 ORDER BY cid",
    )
    .bind(&table.name)
    .bind(&table.schema)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    Ok(rows
        .into_iter()
        .map(|(name, data_type, nullable)| Column {
            name,
            data_type,
            nullable,
        })
        .collect())
}
