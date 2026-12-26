use dbased_commands::{ObjectKind, ObjectName, ObjectNames};
use sqlx::mysql::MySqlPool;

use super::super::column_rows::{ColumnRow, group_by_table};
use super::super::object_names::{NameCollector, NameRow};
use super::errors::map_sqlx_error;
use crate::{Column, CoreError, Routine, RoutineKind, Schema, TableRef, ViewRef};

// @NOTE: every information_schema column is cast to CHAR: the catalog reports some of them as
// binary strings, which sqlx refuses to read as text.

/// Databases that belong to the server, hidden like Postgres' catalogs.
pub(super) async fn list_schemas(pool: &MySqlPool) -> Result<Vec<Schema>, CoreError> {
    let names = sqlx::query_scalar::<_, String>(
        "SELECT CAST(SCHEMA_NAME AS CHAR) FROM information_schema.SCHEMATA \
         WHERE SCHEMA_NAME NOT IN ('information_schema', 'mysql', 'performance_schema', 'sys') \
         ORDER BY SCHEMA_NAME",
    )
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    Ok(names.into_iter().map(|name| Schema { name }).collect())
}

pub(super) async fn list_tables(
    pool: &MySqlPool,
    schema: &str,
) -> Result<Vec<TableRef>, CoreError> {
    let names = sqlx::query_scalar::<_, String>(
        "SELECT CAST(TABLE_NAME AS CHAR) FROM information_schema.TABLES \
         WHERE TABLE_SCHEMA = ? AND TABLE_TYPE = 'BASE TABLE' ORDER BY TABLE_NAME",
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

pub(super) async fn list_views(pool: &MySqlPool, schema: &str) -> Result<Vec<ViewRef>, CoreError> {
    let names = sqlx::query_scalar::<_, String>(
        "SELECT CAST(TABLE_NAME AS CHAR) FROM information_schema.TABLES \
         WHERE TABLE_SCHEMA = ? AND TABLE_TYPE IN ('VIEW', 'SYSTEM VIEW') ORDER BY TABLE_NAME",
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
    pool: &MySqlPool,
    table: &TableRef,
) -> Result<Vec<Column>, CoreError> {
    let rows = sqlx::query_as::<_, (String, String, String)>(
        "SELECT CAST(COLUMN_NAME AS CHAR), CAST(COLUMN_TYPE AS CHAR), CAST(IS_NULLABLE AS CHAR) \
         FROM information_schema.COLUMNS \
         WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? ORDER BY ORDINAL_POSITION",
    )
    .bind(&table.schema)
    .bind(&table.name)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    Ok(rows
        .into_iter()
        .map(|(name, data_type, nullable)| Column {
            name,
            data_type,
            nullable: nullable == "YES",
        })
        .collect())
}

// @NOTE: the names answered are the ones asked, so a server that ignores case still answers
// in the caller's spelling. The wanted names take the catalog's character set so that its
// collation decides whether case matters; a wider one would ignore case and the index.
pub(super) async fn columns_of(
    pool: &MySqlPool,
    tables: &[TableRef],
) -> Result<Vec<(TableRef, Vec<Column>)>, CoreError> {
    let pairs: Vec<[&str; 2]> = tables
        .iter()
        .map(|table| [table.schema.as_str(), table.name.as_str()])
        .collect();
    let wanted =
        serde_json::to_string(&pairs).map_err(|error| CoreError::Protocol(error.to_string()))?;
    let rows = sqlx::query_as::<_, (String, String, String, String, bool)>(
        "SELECT CAST(wanted.s AS CHAR), CAST(wanted.t AS CHAR), CAST(c.COLUMN_NAME AS CHAR), \
             CAST(c.COLUMN_TYPE AS CHAR), c.IS_NULLABLE = 'YES' \
         FROM JSON_TABLE(?, '$[*]' COLUMNS (s VARCHAR(64) CHARACTER SET utf8mb3 PATH '$[0]', \
             t VARCHAR(64) CHARACTER SET utf8mb3 PATH '$[1]')) wanted \
         JOIN information_schema.COLUMNS c \
             ON c.TABLE_SCHEMA = wanted.s AND c.TABLE_NAME = wanted.t \
         ORDER BY c.TABLE_SCHEMA, c.TABLE_NAME, c.ORDINAL_POSITION",
    )
    .bind(wanted)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    let rows: Vec<ColumnRow> = rows
        .into_iter()
        .map(|(schema, table, name, data_type, nullable)| {
            let column = Column {
                name,
                data_type,
                nullable,
            };
            (
                TableRef {
                    schema,
                    name: table,
                },
                column,
            )
        })
        .collect();
    Ok(group_by_table(rows))
}

/// Name, type, return type, then the mode, name and type of one parameter. A routine without
/// parameters yields a single row whose parameter columns are NULL.
type RoutineRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

pub(super) async fn list_routines(
    pool: &MySqlPool,
    schema: &str,
) -> Result<Vec<Routine>, CoreError> {
    // @NOTE: the argument list is joined here because `GROUP_CONCAT` silently truncates.
    // @NOTE: position 0 is a function's return value, which `ROUTINES` already reports.
    let rows = sqlx::query_as::<_, RoutineRow>(
        "SELECT CAST(r.ROUTINE_NAME AS CHAR), CAST(r.ROUTINE_TYPE AS CHAR), \
             CAST(r.DTD_IDENTIFIER AS CHAR), CAST(p.PARAMETER_MODE AS CHAR), \
             CAST(p.PARAMETER_NAME AS CHAR), CAST(p.DTD_IDENTIFIER AS CHAR) \
         FROM information_schema.ROUTINES r \
         LEFT JOIN information_schema.PARAMETERS p \
             ON p.SPECIFIC_SCHEMA = r.ROUTINE_SCHEMA AND p.SPECIFIC_NAME = r.SPECIFIC_NAME \
             AND p.ROUTINE_TYPE = r.ROUTINE_TYPE AND p.ORDINAL_POSITION > 0 \
         WHERE r.ROUTINE_SCHEMA = ? AND r.ROUTINE_TYPE IN ('FUNCTION', 'PROCEDURE') \
         ORDER BY r.ROUTINE_NAME, r.ROUTINE_TYPE, p.ORDINAL_POSITION",
    )
    .bind(schema)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    Ok(rows
        .chunk_by(|left, right| left.0 == right.0 && left.1 == right.1)
        .filter_map(|parameters| routine_from_rows(schema, parameters))
        .collect())
}

fn routine_from_rows(schema: &str, parameters: &[RoutineRow]) -> Option<Routine> {
    let (name, routine_type, return_type, ..) = parameters.first()?;
    let is_procedure = routine_type == "PROCEDURE";
    let arguments: Vec<String> = parameters
        .iter()
        .filter_map(|row| argument(row, is_procedure))
        .collect();
    let kind = if is_procedure {
        RoutineKind::Procedure
    } else {
        RoutineKind::Function {
            return_type: return_type.clone().unwrap_or_default(),
        }
    };
    Some(Routine {
        schema: schema.to_owned(),
        name: name.clone(),
        arguments: arguments.join(", "),
        kind,
    })
}

// @NOTE: only procedure parameters are shown with their mode, as Postgres prints them.
fn argument(row: &RoutineRow, is_procedure: bool) -> Option<String> {
    let (.., mode, name, parameter_type) = row;
    let name = name.as_deref()?;
    let parameter_type = parameter_type.as_deref()?;
    match mode.as_deref() {
        Some(mode) if is_procedure => Some(format!("{mode} {name} {parameter_type}")),
        _ => Some(format!("{name} {parameter_type}")),
    }
}

pub(super) async fn object_names(pool: &MySqlPool, limit: usize) -> Result<ObjectNames, CoreError> {
    let mut collector = NameCollector::new(list_schemas(pool).await?, limit);
    collector.add(relation_names(pool, collector.query_limit()).await?);
    collector
        .add_routines(|query_limit| routine_names(pool, query_limit))
        .await;
    let mut names = collector.finish();
    names.search_path = default_database(pool).await?.into_iter().collect();
    Ok(names)
}

async fn default_database(pool: &MySqlPool) -> Result<Option<String>, CoreError> {
    sqlx::query_scalar::<_, Option<String>>("SELECT CAST(DATABASE() AS CHAR)")
        .fetch_one(pool)
        .await
        .map_err(map_sqlx_error)
}

async fn relation_names(pool: &MySqlPool, limit: i64) -> Result<Vec<NameRow>, CoreError> {
    let rows = sqlx::query_as::<_, (String, String, bool)>(
        "SELECT CAST(TABLE_SCHEMA AS CHAR), CAST(TABLE_NAME AS CHAR), TABLE_TYPE = 'VIEW' \
         FROM information_schema.TABLES \
         WHERE TABLE_SCHEMA NOT IN ('information_schema', 'mysql', 'performance_schema', 'sys') \
         AND TABLE_TYPE IN ('BASE TABLE', 'VIEW') \
         LIMIT ?",
    )
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    Ok(rows
        .into_iter()
        .map(|(schema, name, is_view)| {
            let kind = if is_view {
                ObjectKind::View
            } else {
                ObjectKind::Table
            };
            (schema, ObjectName { kind, name })
        })
        .collect())
}

async fn routine_names(pool: &MySqlPool, limit: i64) -> Result<Vec<NameRow>, CoreError> {
    let rows = sqlx::query_as::<_, (String, String, bool)>(
        "SELECT CAST(ROUTINE_SCHEMA AS CHAR), CAST(ROUTINE_NAME AS CHAR), \
         ROUTINE_TYPE = 'PROCEDURE' \
         FROM information_schema.ROUTINES \
         WHERE ROUTINE_SCHEMA NOT IN ('information_schema', 'mysql', 'performance_schema', 'sys') \
         AND ROUTINE_TYPE IN ('FUNCTION', 'PROCEDURE') \
         LIMIT ?",
    )
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    Ok(rows
        .into_iter()
        .map(|(schema, name, is_procedure)| {
            let kind = if is_procedure {
                ObjectKind::Procedure
            } else {
                ObjectKind::Function
            };
            (schema, ObjectName { kind, name })
        })
        .collect())
}
