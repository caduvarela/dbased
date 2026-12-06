use sqlx::sqlite::SqlitePool;

use super::errors::map_sqlx_error;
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

pub(super) async fn list_tables(
    pool: &SqlitePool,
    schema: &str,
) -> Result<Vec<TableRef>, CoreError> {
    // @NOTE: `shadow` tables, the private storage of virtual tables, are left out on purpose.
    let names = sqlx::query_scalar::<_, String>(
        "SELECT name FROM pragma_table_list \
         WHERE schema = ? AND type IN ('table', 'virtual') AND name NOT LIKE 'sqlite!_%' ESCAPE '!' \
         ORDER BY name",
    )
    .bind(schema)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    Ok(names
        .into_iter()
        .map(|name| TableRef {
            schema: schema.to_owned(),
            name,
        })
        .collect())
}

pub(super) async fn list_views(pool: &SqlitePool, schema: &str) -> Result<Vec<ViewRef>, CoreError> {
    let names = sqlx::query_scalar::<_, String>(
        "SELECT name FROM pragma_table_list WHERE schema = ? AND type = 'view' ORDER BY name",
    )
    .bind(schema)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    Ok(names
        .into_iter()
        .map(|name| ViewRef {
            schema: schema.to_owned(),
            name,
        })
        .collect())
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
