//! Describing, paging and editing a table on the pool (docs/PROJECT.md Part 13).

use dbased_commands::{BrowseReadOnly, ChangeCounts, ChangeRejection, ColumnReadOnly};
use sqlx::mysql::{MySqlDatabaseError, MySqlPool, MySqlRow};
use sqlx::{MySql, MySqlConnection, Row as _};

use super::dialect::DIALECT;
use super::errors::{database_error_info, map_sqlx_error};
use super::values::value_from_bytes;
use crate::browse::{
    ApplyReport, BrowsePage, BrowseRow, EditPlan, LOCK_TIMEOUT_HINT, PageCursor, ShapeColumn,
    ShapeIdentity, TableKind, TableShape, choose_identity, export_template, finish_page,
    page_template,
};
use crate::drivers::binding::query_builder;
use crate::drivers::session_support::close_connection;
use crate::drivers::session_support::{browse_stopped, run_stoppable, send_rows};
use crate::service::database_error;
use tokio_util::sync::CancellationToken;

use crate::{Canceller, RowSink, SessionId};
use crate::{CoreError, DatabaseErrorInfo, TableRef};

const LOCK_WAIT_TIMEOUT_DETAIL: &str = "MySQL error 1205";
const NO_SUCH_TABLE: &str = "42S02";

type ColumnRecord = (String, String, String, String, Option<String>, String);

pub(super) async fn describe_table(
    pool: &MySqlPool,
    table: &TableRef,
) -> Result<TableShape, CoreError> {
    let found = sqlx::query_as::<_, (String, Option<String>, Option<u64>)>(
        "SELECT CAST(TABLE_TYPE AS CHAR), CAST(ENGINE AS CHAR), CAST(TABLE_ROWS AS UNSIGNED) \
         FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?",
    )
    .bind(&table.schema)
    .bind(&table.name)
    .fetch_optional(pool)
    .await
    .map_err(map_sqlx_error)?;
    let Some((table_type, engine, table_rows)) = found else {
        return Err(missing_table(table));
    };
    let kind = if table_type == "BASE TABLE" {
        TableKind::Table
    } else {
        TableKind::View
    };
    let records = sqlx::query_as::<_, ColumnRecord>(
        "SELECT CAST(COLUMN_NAME AS CHAR), CAST(DATA_TYPE AS CHAR), CAST(COLUMN_TYPE AS CHAR), \
                CAST(IS_NULLABLE AS CHAR), CAST(COLUMN_DEFAULT AS CHAR), CAST(EXTRA AS CHAR) \
         FROM information_schema.COLUMNS \
         WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? ORDER BY ORDINAL_POSITION",
    )
    .bind(&table.schema)
    .bind(&table.name)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    let columns: Vec<ShapeColumn> = records.into_iter().map(shape_column).collect();
    let timestamps_repeat = kind == TableKind::Table
        && columns.iter().any(is_timestamp)
        && !timestamps_are_exact(pool).await?;
    let identity = match kind {
        TableKind::Table => {
            let (mut primary, mut unique) = identity_candidates(pool, table, &columns).await?;
            if timestamps_repeat {
                primary = primary.filter(|key| !has_timestamp(key, &columns));
                unique.retain(|(_, key)| !has_timestamp(key, &columns));
            }
            choose_identity(primary, unique, &columns)
        }
        _ => ShapeIdentity::None,
    };
    let read_only = match kind {
        TableKind::Table if !engine.as_deref().is_some_and(rolls_back) => {
            Some(BrowseReadOnly::NonTransactional)
        }
        // @NOTE: matching every column would compare the same ambiguous text.
        TableKind::Table if timestamps_repeat && identity == ShapeIdentity::None => {
            Some(BrowseReadOnly::InexactKey)
        }
        TableKind::Table => None,
        _ => Some(BrowseReadOnly::View),
    };
    Ok(TableShape {
        table: table.clone(),
        kind,
        columns,
        identity,
        read_only,
        rows_from_children: false,
        // @NOTE: 0 is also what statistics not yet gathered or still cached say, and a table
        // that is really empty is known from its first page.
        row_estimate: table_rows.filter(|rows| *rows > 0),
        filter: Vec::new(),
    })
}

/// Only engines known to be transactional are edited: apply relies on `ROLLBACK` (13.6).
fn rolls_back(engine: &str) -> bool {
    ["InnoDB", "ndbcluster", "ROCKSDB"]
        .iter()
        .any(|known| engine.eq_ignore_ascii_case(known))
}

fn is_timestamp(column: &ShapeColumn) -> bool {
    column.decode_type == "TIMESTAMP"
}

fn has_timestamp(key: &[u32], columns: &[ShapeColumn]) -> bool {
    key.iter()
        .any(|position| columns.get(*position as usize).is_some_and(is_timestamp))
}

/// A `TIMESTAMP` is an instant shown in the session's time zone, so it identifies a row only
/// where no wall clock time happens twice. Pool sessions run in the server's global zone.
async fn timestamps_are_exact(pool: &MySqlPool) -> Result<bool, CoreError> {
    let (zone, system_zone) = sqlx::query_as::<_, (String, String)>(
        "SELECT CAST(@@session.time_zone AS CHAR), CAST(@@system_time_zone AS CHAR)",
    )
    .fetch_one(pool)
    .await
    .map_err(map_sqlx_error)?;
    Ok(zone_is_fixed(&zone, &system_zone))
}

/// Whether a zone is an offset from UTC that never changes. A named zone is not trusted.
fn zone_is_fixed(zone: &str, system_zone: &str) -> bool {
    // @NOTE: the system zone is only an abbreviation: `GMT` is also London in winter and `-03`
    // is also a zone that used to change its clocks.
    if zone.eq_ignore_ascii_case("SYSTEM") {
        return system_zone.eq_ignore_ascii_case("UTC");
    }
    let is_utc = ["UTC", "Etc/UTC"]
        .iter()
        .any(|name| zone.eq_ignore_ascii_case(name));
    is_utc || zone.starts_with(['+', '-'])
}

pub(super) fn missing_table(table: &TableRef) -> CoreError {
    CoreError::Database(DatabaseErrorInfo::new(
        NO_SUCH_TABLE,
        format!(
            "the table `{}`.`{}` does not exist",
            table.schema, table.name
        ),
    ))
}

fn shape_column(record: ColumnRecord) -> ShapeColumn {
    let (name, data_type, column_type, nullable, default, extra) = record;
    let data_type = data_type.to_ascii_lowercase();
    // @NOTE: the member names of `ENUM` and `SET` keep their case: paging looks them up.
    let shown_type = column_type.clone();
    let column_type = column_type.to_ascii_lowercase();
    let extra = extra.to_ascii_lowercase();
    let generated = extra.contains("generated") && !extra.contains("default_generated");
    let has_default = default.is_some()
        || extra.contains("auto_increment")
        || extra.contains("default_generated");
    let read_only = if generated {
        Some(ColumnReadOnly::Generated)
    } else if is_binary_data_type(&data_type) {
        Some(ColumnReadOnly::Binary)
    } else if is_spatial_data_type(&data_type) {
        Some(ColumnReadOnly::Unsupported)
    } else {
        None
    };
    ShapeColumn {
        name,
        declared_type: shown_type,
        nullable: nullable == "YES",
        has_default,
        read_only,
        decode_type: decode_type(&data_type, &column_type),
        assign_type: cast_target(&data_type, &column_type),
        collation: None,
    }
}

fn is_binary_data_type(data_type: &str) -> bool {
    matches!(
        data_type,
        "binary" | "varbinary" | "tinyblob" | "blob" | "mediumblob" | "longblob" | "bit"
    )
}

fn is_spatial_data_type(data_type: &str) -> bool {
    matches!(
        data_type,
        "geometry"
            | "point"
            | "linestring"
            | "polygon"
            | "multipoint"
            | "multilinestring"
            | "multipolygon"
            | "geometrycollection"
    )
}

/// The name a column of this catalog type has in a result set, which the value decoder keys on
/// (docs/PROJECT.md 13.1).
fn decode_type(data_type: &str, column_type: &str) -> String {
    let unsigned = column_type.contains("unsigned");
    let integer = |signed: &str, unsigned_name: &str| {
        if unsigned { unsigned_name } else { signed }.to_owned()
    };
    match data_type {
        // @NOTE: the result set names `TINYINT(1)` BOOLEAN.
        "tinyint" if column_type.starts_with("tinyint(1)") => "BOOLEAN".to_owned(),
        "tinyint" => integer("TINYINT", "TINYINT UNSIGNED"),
        "smallint" => integer("SMALLINT", "SMALLINT UNSIGNED"),
        "mediumint" => integer("MEDIUMINT", "MEDIUMINT UNSIGNED"),
        "int" | "integer" => integer("INT", "INT UNSIGNED"),
        "bigint" => integer("BIGINT", "BIGINT UNSIGNED"),
        "decimal" | "numeric" => "DECIMAL".to_owned(),
        point if is_spatial_data_type(point) => "GEOMETRY".to_owned(),
        other => other.to_ascii_uppercase(),
    }
}

/// The `CAST` target of docs/PROJECT.md 13.3; strings and binary types compare as they are.
fn cast_target(data_type: &str, column_type: &str) -> Option<String> {
    let unsigned = column_type.contains("unsigned");
    let arguments = column_type
        .split_once('(')
        .and_then(|(_, rest)| rest.split_once(')'))
        .map(|(inside, _)| inside);
    let with_arguments = |name: &str| match arguments {
        Some(inside) => format!("{name}({inside})"),
        None => name.to_owned(),
    };
    match data_type {
        // @NOTE: in a prepared statement `CAST(? AS UNSIGNED)` saturates a string above
        // 2^63 - 1, so the full unsigned range goes through an exact decimal.
        "bigint" if unsigned => Some("DECIMAL(20,0)".to_owned()),
        "tinyint" | "smallint" | "mediumint" | "int" | "integer" | "bigint" => {
            Some(if unsigned { "UNSIGNED" } else { "SIGNED" }.to_owned())
        }
        "year" => Some("SIGNED".to_owned()),
        "decimal" | "numeric" => Some(with_arguments("DECIMAL")),
        // @NOTE: a `FLOAT` is read and compared widened to `DOUBLE`, which is exact.
        "float" | "double" => Some("DOUBLE".to_owned()),
        "datetime" | "timestamp" => Some(with_arguments("DATETIME")),
        "date" => Some("DATE".to_owned()),
        "time" => Some(with_arguments("TIME")),
        "json" => Some("JSON".to_owned()),
        _ => None,
    }
}

/// The primary key and the usable unique indexes (13.2); functional key parts disqualify an
/// index.
async fn identity_candidates(
    pool: &MySqlPool,
    table: &TableRef,
    columns: &[ShapeColumn],
) -> Result<(Option<Vec<u32>>, Vec<(String, Vec<u32>)>), CoreError> {
    let rows = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT CAST(INDEX_NAME AS CHAR), CAST(COLUMN_NAME AS CHAR) \
         FROM information_schema.STATISTICS \
         WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? AND NON_UNIQUE = 0 \
         ORDER BY INDEX_NAME, SEQ_IN_INDEX",
    )
    .bind(&table.schema)
    .bind(&table.name)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    let mut primary = None;
    let mut unique = Vec::new();
    for group in rows.chunk_by(|left, right| left.0 == right.0) {
        let Some((name, _)) = group.first() else {
            continue;
        };
        let positions: Option<Vec<u32>> = group
            .iter()
            .map(|(_, column)| {
                let column = column.as_deref()?;
                let position = columns.iter().position(|known| known.name == column)?;
                u32::try_from(position).ok()
            })
            .collect();
        let Some(positions) = positions else {
            continue;
        };
        if name == "PRIMARY" {
            primary = Some(positions);
        } else {
            unique.push((name.clone(), positions));
        }
    }
    Ok((primary, unique))
}

pub(super) async fn fetch_page(
    pool: &MySqlPool,
    canceller: &dyn Canceller,
    shape: &TableShape,
    cursor: &PageCursor,
    limit: u64,
    stop: &CancellationToken,
) -> Result<BrowsePage, CoreError> {
    let mut connection = pool.acquire().await.map_err(map_sqlx_error)?;
    let backend = sqlx::query_scalar::<_, u64>("SELECT CONNECTION_ID()")
        .fetch_one(&mut *connection)
        .await
        .map_err(map_sqlx_error)?;
    let session = SessionId(backend);
    let template = page_template(&DIALECT, shape, cursor, limit);
    let mut builder = query_builder::<MySql>(&template);
    let fetching = builder.build().fetch_all(&mut *connection);
    let Some(fetched) = run_stoppable(fetching, stop, canceller, session).await else {
        drop(connection.detach());
        return Err(browse_stopped());
    };
    let rows = fetched.map_err(map_sqlx_error)?;
    let mut decoded = Vec::with_capacity(rows.len());
    for row in &rows {
        decoded.push(BrowseRow {
            values: decode_row(shape, row)?,
            rowid: None,
        });
    }
    Ok(finish_page(shape, cursor, decoded, limit))
}

/// Streams every row from `cursor` on, on a connection taken out of the pool so that a long
/// export does not hold one of its places. `false` when `stop` ended it.
pub(super) async fn stream_rows(
    pool: &MySqlPool,
    canceller: &dyn Canceller,
    shape: &TableShape,
    cursor: &PageCursor,
    sink: RowSink,
    stop: &CancellationToken,
) -> Result<bool, CoreError> {
    let mut connection = pool.acquire().await.map_err(map_sqlx_error)?.detach();
    let backend = sqlx::query_scalar::<_, u64>("SELECT CONNECTION_ID()")
        .fetch_one(&mut connection)
        .await
        .map_err(map_sqlx_error)?;
    let session = SessionId(backend);
    let template = export_template(&DIALECT, shape, cursor);
    let mut builder = query_builder::<MySql>(&template);
    let rows = builder.build().fetch(&mut connection);
    let decode = |row: &MySqlRow| decode_row(shape, row);
    let sending = send_rows(rows, decode, map_sqlx_error, &sink);
    let Some(sent) = run_stoppable(sending, stop, canceller, session).await else {
        return Ok(false);
    };
    close_connection(connection).await;
    sent.map(|()| true)
}

/// A cast to `CHAR` arrives as text, a binary column as raw bytes; both decode with the catalog
/// type, like an ad-hoc cell does with the result's (docs/PROJECT.md 13.1).
fn decode_row(
    shape: &TableShape,
    row: &MySqlRow,
) -> Result<Vec<dbased_commands::Value>, CoreError> {
    let mut values = Vec::with_capacity(shape.columns.len());
    for (index, column) in shape.columns.iter().enumerate() {
        let bytes = row
            .try_get_unchecked::<Option<&[u8]>, _>(index)
            .map_err(|error| CoreError::Protocol(format!("cannot read column {index}: {error}")))?;
        values.push(value_from_bytes(&column.decode_type, bytes));
    }
    Ok(values)
}

/// Runs the plan in one transaction on a connection of its own (13.6). The session settings it
/// changes must not reach other work, so the connection leaves the pool and is closed.
pub(super) async fn apply_edits(
    pool: &MySqlPool,
    plan: &EditPlan,
) -> Result<ApplyReport, CoreError> {
    let mut connection = pool.acquire().await.map_err(map_sqlx_error)?.detach();
    let report = run_transaction(&mut connection, plan).await;
    close_connection(connection).await;
    report
}

async fn run_transaction(
    connection: &mut MySqlConnection,
    plan: &EditPlan,
) -> Result<ApplyReport, CoreError> {
    for setting in [
        "SET SESSION innodb_lock_wait_timeout = 5",
        "SET SESSION sql_mode = CONCAT_WS(',', @@SESSION.sql_mode, 'STRICT_ALL_TABLES')",
        "BEGIN",
    ] {
        sqlx::raw_sql(setting)
            .execute(&mut *connection)
            .await
            .map_err(map_sqlx_error)?;
    }
    let mut counts = ChangeCounts::default();
    for statement in &plan.statements {
        let mut builder = query_builder::<MySql>(&statement.template);
        let affected = match builder.build().execute(&mut *connection).await {
            Ok(done) => done.rows_affected(),
            Err(sqlx::Error::Database(error)) => {
                let info = with_hint(database_error_info(error.as_ref()));
                rollback(connection).await;
                return Ok(ApplyReport::RolledBack {
                    change: Some(statement.change),
                    reason: ChangeRejection::Database(database_error(&info)),
                });
            }
            Err(error) => return Err(map_sqlx_error(error)),
        };
        if affected != 1 {
            rollback(connection).await;
            return Ok(ApplyReport::RolledBack {
                change: Some(statement.change),
                reason: ChangeRejection::Conflict { matched: affected },
            });
        }
        counts.record(statement.kind);
    }
    match sqlx::raw_sql("COMMIT").execute(&mut *connection).await {
        Ok(_) => Ok(ApplyReport::Committed(counts)),
        Err(sqlx::Error::Database(error)) if !ends_the_session(error.as_ref()) => {
            let info = database_error_info(error.as_ref());
            rollback(connection).await;
            Ok(ApplyReport::RolledBack {
                change: None,
                reason: ChangeRejection::Database(database_error(&info)),
            })
        }
        Err(error) => Ok(ApplyReport::Unknown {
            message: map_sqlx_error(error).to_string(),
        }),
    }
}

/// Server shutdown, a killed connection or an interrupted statement: none of them proves that
/// a `COMMIT` did not happen.
fn ends_the_session(error: &dyn sqlx::error::DatabaseError) -> bool {
    error
        .try_downcast_ref::<MySqlDatabaseError>()
        .is_some_and(|error| matches!(error.number(), 1053 | 1317 | 1927 | 2013))
}

fn with_hint(mut info: DatabaseErrorInfo) -> DatabaseErrorInfo {
    if info.detail.as_deref() == Some(LOCK_WAIT_TIMEOUT_DETAIL) && info.hint.is_none() {
        info.hint = Some(LOCK_TIMEOUT_HINT.to_owned());
    }
    info
}

// @NOTE: the connection is closed right after, which rolls back whatever is left open.
async fn rollback(connection: &mut MySqlConnection) {
    sqlx::raw_sql("ROLLBACK").execute(connection).await.ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_zones_without_clock_changes_are_fixed() {
        assert!(zone_is_fixed("+00:00", "CET"));
        assert!(zone_is_fixed("-03:00", "CET"));
        assert!(zone_is_fixed("SYSTEM", "UTC"));
        assert!(zone_is_fixed("UTC", "CET"));
        assert!(!zone_is_fixed("SYSTEM", "CET"));
        assert!(!zone_is_fixed("SYSTEM", "GMT"));
        assert!(!zone_is_fixed("SYSTEM", "-03"));
        assert!(!zone_is_fixed("America/New_York", "UTC"));
    }
}
