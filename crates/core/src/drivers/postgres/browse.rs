//! Describing, paging and editing a table on the pool (docs/PROJECT.md Part 13).

use dbased_commands::{BrowseReadOnly, ChangeCounts, ChangeRejection, ColumnReadOnly, Value};
use sqlx::postgres::{PgPool, PgRow};
use sqlx::{Postgres, Row as _};

use super::dialect::DIALECT;
use super::errors::{database_error_info, map_sqlx_error};
use super::values::value_from_browse_text;
use crate::browse::{
    ApplyReport, BrowsePage, BrowseRow, EditDialect as _, EditPlan, LOCK_TIMEOUT_HINT, PageCursor,
    ShapeColumn, TableKind, TableShape, choose_identity, export_template, finish_page,
    page_template,
};
use crate::drivers::binding::query_builder;
use crate::drivers::session_support::{browse_stopped, close_connection, run_stoppable, send_rows};
use crate::service::database_error;
use tokio_util::sync::CancellationToken;

use crate::{Canceller, RowSink, SessionId};
use crate::{CoreError, DatabaseErrorInfo, TableRef};

const LOCK_NOT_AVAILABLE: &str = "55P03";
const UNDEFINED_TABLE: &str = "42P01";
/// Longest chain of domains over domains that is followed.
const DOMAIN_DEPTH: usize = 16;

type ColumnRecord = (
    String,
    String,
    String,
    String,
    String,
    i64,
    bool,
    bool,
    String,
    String,
);

// @NOTE: the browse shows the rows of partitions and child tables too, so their estimates are
// added up; one never analyzed (`reltuples` = -1) leaves no estimate at all. The walk reads
// `pg_inherits` only, which locks none of them.
const RELATION_SQL: &str = "\
    SELECT c.oid::int8, c.relkind::text, ( \
        WITH RECURSIVE tree AS (SELECT c.oid AS oid UNION SELECT i.inhrelid \
            FROM pg_inherits i JOIN tree t ON t.oid = i.inhparent) \
        SELECT CASE WHEN c.relkind = 'v' OR bool_or(l.reltuples < 0) THEN NULL \
            ELSE COALESCE(sum(l.reltuples), 0)::float8 END \
        FROM tree t JOIN pg_class l ON l.oid = t.oid AND l.relkind <> 'p') \
    FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
    WHERE n.nspname = $1 AND c.relname = $2 AND c.relkind IN ('r', 'p', 'v', 'm', 'f')";

pub(super) async fn describe_table(
    pool: &PgPool,
    table: &TableRef,
) -> Result<TableShape, CoreError> {
    let relation = sqlx::query_as::<_, (i64, String, Option<f64>)>(RELATION_SQL)
        .bind(&table.schema)
        .bind(&table.name)
        .fetch_optional(pool)
        .await
        .map_err(map_sqlx_error)?;
    let Some((oid, relkind, row_estimate)) = relation else {
        return Err(missing_table(table));
    };
    let kind = match relkind.as_str() {
        "v" | "m" => TableKind::View,
        "f" => TableKind::ForeignTable,
        _ => TableKind::Table,
    };
    // @NOTE: a `NOT NULL` not yet validated (Postgres 18) leaves old `NULL`s, so such a column
    // cannot identify a row.
    let records = sqlx::query_as::<_, ColumnRecord>(
        "SELECT a.attname::text, format_type(a.atttypid, a.atttypmod), format_type(a.atttypid, NULL), \
                t.typname::text, t.typtype::text, t.typbasetype::int8, \
                NOT a.attnotnull OR EXISTS (SELECT 1 FROM pg_constraint k \
                    WHERE k.conrelid = a.attrelid AND k.contype = 'n' AND NOT k.convalidated \
                    AND a.attnum = ANY (k.conkey)), a.atthasdef OR a.attidentity <> '', \
                a.attgenerated::text, a.attidentity::text \
         FROM pg_attribute a JOIN pg_type t ON t.oid = a.atttypid \
         WHERE a.attrelid = ($1::int8)::oid AND a.attnum > 0 AND NOT a.attisdropped \
         ORDER BY a.attnum",
    )
    .bind(oid)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    let mut columns = Vec::with_capacity(records.len());
    for record in records {
        columns.push(shape_column(pool, record).await?);
    }
    // @NOTE: a partitioned table also has children, but its keys hold across them.
    let rows_from_children = relkind == "r" && has_children(pool, oid).await?;
    let identity = match kind {
        TableKind::Table if !rows_from_children => {
            let (primary, unique) = identity_candidates(pool, oid, &columns).await?;
            choose_identity(primary, unique, &columns)
        }
        _ => crate::browse::ShapeIdentity::None,
    };
    let read_only = match kind {
        TableKind::Table => None,
        TableKind::View | TableKind::VirtualTable => Some(BrowseReadOnly::View),
        TableKind::ForeignTable => Some(BrowseReadOnly::ForeignTable),
    };
    Ok(TableShape {
        table: table.clone(),
        kind,
        columns,
        identity,
        read_only,
        rows_from_children,
        row_estimate: row_estimate.map(|rows| rows.max(0.0).round() as u64),
        filter: Vec::new(),
    })
}

async fn has_children(pool: &PgPool, oid: i64) -> Result<bool, CoreError> {
    sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM pg_inherits WHERE inhparent = ($1::int8)::oid)",
    )
    .bind(oid)
    .fetch_one(pool)
    .await
    .map_err(map_sqlx_error)
}

fn missing_table(table: &TableRef) -> CoreError {
    CoreError::Database(DatabaseErrorInfo::new(
        UNDEFINED_TABLE,
        format!(
            "the table \"{}\".\"{}\" does not exist",
            table.schema, table.name
        ),
    ))
}

async fn shape_column(pool: &PgPool, record: ColumnRecord) -> Result<ShapeColumn, CoreError> {
    let (
        name,
        declared_type,
        assign_type,
        type_name,
        type_kind,
        base,
        nullable,
        has_default,
        generated,
        identity,
    ) = record;
    // @NOTE: an explicit `CAST` to a domain applies the domain's length and silently cuts the
    // value, so it is bound as the base type and the assignment does the checking (13.3).
    let (decode_type, assign_type) = if type_kind == "d" {
        base_type(pool, base).await?
    } else {
        (type_name, assign_type)
    };
    // @NOTE: stored (`s`) or virtual (`v`).
    let read_only = if !generated.is_empty() {
        Some(ColumnReadOnly::Generated)
    } else if identity == "a" {
        Some(ColumnReadOnly::IdentityAlways)
    } else if decode_type == "bytea" {
        Some(ColumnReadOnly::Binary)
    } else {
        None
    };
    Ok(ShapeColumn {
        name,
        declared_type,
        nullable,
        has_default,
        read_only,
        decode_type,
        assign_type: Some(cast_target(assign_type)),
        collation: None,
    })
}

/// `format_type` without a modifier names `character` and `bit`, which a `CAST` reads as
/// `character(1)` and `bit(1)` and silently truncates to one character. The bare forms below
/// keep the whole text, and the column's own length still applies on assignment (13.3).
fn cast_target(formatted: String) -> String {
    match formatted.as_str() {
        "character" => "bpchar".to_owned(),
        "character[]" => "bpchar[]".to_owned(),
        "bit" => "bit varying".to_owned(),
        "bit[]" => "bit varying[]".to_owned(),
        _ => formatted,
    }
}

/// Follows a domain to the type it is built on: its name, and its name in SQL without a
/// modifier.
async fn base_type(pool: &PgPool, mut oid: i64) -> Result<(String, String), CoreError> {
    let mut names = (String::new(), String::new());
    for _ in 0..DOMAIN_DEPTH {
        let (name, formatted, kind, base) = sqlx::query_as::<_, (String, String, String, i64)>(
            "SELECT typname::text, format_type(oid, NULL), typtype::text, typbasetype::int8 \
             FROM pg_type WHERE oid = ($1::int8)::oid",
        )
        .bind(oid)
        .fetch_one(pool)
        .await
        .map_err(map_sqlx_error)?;
        names = (name, formatted);
        if kind != "d" {
            break;
        }
        oid = base;
    }
    Ok(names)
}

/// The primary key and the usable unique indexes, as indexes into `columns` (13.2). Partial and
/// expression indexes and indexes not yet valid are left out by the query.
async fn identity_candidates(
    pool: &PgPool,
    oid: i64,
    columns: &[ShapeColumn],
) -> Result<(Option<Vec<u32>>, Vec<(String, Vec<u32>)>), CoreError> {
    let attnums = sqlx::query_scalar::<_, i32>(
        "SELECT a.attnum::int4 FROM pg_attribute a \
         WHERE a.attrelid = ($1::int8)::oid AND a.attnum > 0 AND NOT a.attisdropped \
         ORDER BY a.attnum",
    )
    .bind(oid)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    let indexes = sqlx::query_as::<_, (String, bool, Vec<i32>)>(
        "SELECT ic.relname::text, i.indisprimary, \
                ARRAY(SELECT k::int4 FROM unnest(i.indkey::int2[]) WITH ORDINALITY AS u(k, position) \
                      WHERE u.position <= i.indnkeyatts ORDER BY u.position) \
         FROM pg_index i JOIN pg_class ic ON ic.oid = i.indexrelid \
         WHERE i.indrelid = ($1::int8)::oid AND i.indisunique \
           AND i.indpred IS NULL AND i.indexprs IS NULL AND i.indisvalid AND i.indisready",
    )
    .bind(oid)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    let position_of = |attnum: i32| {
        attnums
            .iter()
            .position(|found| *found == attnum)
            .and_then(|position| u32::try_from(position).ok())
    };
    let mut primary = None;
    let mut unique = Vec::new();
    for (name, is_primary, keys) in indexes {
        let positions: Option<Vec<u32>> = keys.into_iter().map(position_of).collect();
        let Some(positions) = positions else {
            continue;
        };
        if positions
            .iter()
            .any(|position| columns.get(*position as usize).is_none())
        {
            continue;
        }
        if is_primary {
            primary = Some(positions);
        } else {
            unique.push((name, positions));
        }
    }
    Ok((primary, unique))
}

pub(super) async fn fetch_page(
    pool: &PgPool,
    canceller: &dyn Canceller,
    shape: &TableShape,
    cursor: &PageCursor,
    limit: u64,
    stop: &CancellationToken,
) -> Result<BrowsePage, CoreError> {
    let mut connection = pool.acquire().await.map_err(map_sqlx_error)?;
    let backend = sqlx::query_scalar::<_, i32>("SELECT pg_backend_pid()")
        .fetch_one(&mut *connection)
        .await
        .map_err(map_sqlx_error)?;
    let session = SessionId(
        u64::try_from(backend).map_err(|_| CoreError::Protocol("negative backend pid".into()))?,
    );
    let template = page_template(&DIALECT, shape, cursor, limit);
    let mut builder = query_builder::<Postgres>(&template);
    let fetching = builder.build().fetch_all(&mut *connection);
    let Some(fetched) = run_stoppable(fetching, stop, canceller, session).await else {
        drop(connection.detach());
        return Err(browse_stopped());
    };
    let rows = fetched.map_err(map_sqlx_error)?;
    let hidden = DIALECT.hidden_select_items(shape);
    let mut decoded = Vec::with_capacity(rows.len());
    for row in &rows {
        let origin = if shape.rows_from_children {
            let origin = row.try_get::<i64, _>(0).map_err(map_sqlx_error)?;
            Some(origin)
        } else {
            None
        };
        decoded.push(BrowseRow {
            values: decode_row(shape, row, hidden)?,
            rowid: origin,
        });
    }
    Ok(finish_page(shape, cursor, decoded, limit))
}

/// Streams every row from `cursor` on, on a connection taken out of the pool so that a long
/// export does not hold one of its places. `false` when `stop` ended it.
pub(super) async fn stream_rows(
    pool: &PgPool,
    canceller: &dyn Canceller,
    shape: &TableShape,
    cursor: &PageCursor,
    sink: RowSink,
    stop: &CancellationToken,
) -> Result<bool, CoreError> {
    let mut connection = pool.acquire().await.map_err(map_sqlx_error)?.detach();
    let backend = sqlx::query_scalar::<_, i32>("SELECT pg_backend_pid()")
        .fetch_one(&mut connection)
        .await
        .map_err(map_sqlx_error)?;
    let session = SessionId(
        u64::try_from(backend).map_err(|_| CoreError::Protocol("negative backend pid".into()))?,
    );
    let template = export_template(&DIALECT, shape, cursor);
    let mut builder = query_builder::<Postgres>(&template);
    let rows = builder.build().fetch(&mut connection);
    let decode = |row: &PgRow| decode_row(shape, row, DIALECT.hidden_select_items(shape));
    let sending = send_rows(rows, decode, map_sqlx_error, &sink);
    let Some(sent) = run_stoppable(sending, stop, canceller, session).await else {
        return Ok(false);
    };
    close_connection(connection).await;
    sent.map(|()| true)
}

/// Every cell has the `Value` an ad-hoc `SELECT *` gives it: casts to text decode with the same
/// text decoder, keyed by the catalog type (docs/PROJECT.md 13.1).
fn decode_row(shape: &TableShape, row: &PgRow, hidden: usize) -> Result<Vec<Value>, CoreError> {
    let mut values = Vec::with_capacity(shape.columns.len());
    for (index, column) in shape.columns.iter().enumerate() {
        values.push(decode_cell(row, hidden + index, column)?);
    }
    Ok(values)
}

fn decode_cell(row: &PgRow, index: usize, column: &ShapeColumn) -> Result<Value, CoreError> {
    let unreadable =
        |error: sqlx::Error| CoreError::Protocol(format!("cannot read column {index}: {error}"));
    if column.decode_type == "bytea" {
        let bytes = row
            .try_get_unchecked::<Option<Vec<u8>>, _>(index)
            .map_err(unreadable)?;
        return Ok(bytes.map_or(Value::Null, Value::Bytes));
    }
    let text = match row.try_get_unchecked::<Option<String>, _>(index) {
        Ok(text) => text,
        Err(_) => {
            // @NOTE: server text that is not valid UTF-8 must still render.
            let bytes = row
                .try_get_unchecked::<Option<&[u8]>, _>(index)
                .map_err(unreadable)?;
            bytes.map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        }
    };
    Ok(match text {
        None => Value::Null,
        Some(text) => value_from_browse_text(&column.decode_type, text),
    })
}

/// Runs the plan in one transaction on one pool connection (13.6).
pub(super) async fn apply_edits(pool: &PgPool, plan: &EditPlan) -> Result<ApplyReport, CoreError> {
    let mut connection = pool.acquire().await.map_err(map_sqlx_error)?;
    sqlx::raw_sql("BEGIN")
        .execute(&mut *connection)
        .await
        .map_err(map_sqlx_error)?;
    let lock_limit = sqlx::raw_sql("SET LOCAL lock_timeout = '5s'")
        .execute(&mut *connection)
        .await;
    if let Err(error) = lock_limit {
        rollback(connection).await;
        return Err(map_sqlx_error(error));
    }
    let mut counts = ChangeCounts::default();
    for statement in &plan.statements {
        let mut builder = query_builder::<Postgres>(&statement.template);
        let executed = builder.build().execute(&mut *connection).await;
        let affected = match executed {
            Ok(done) => done.rows_affected(),
            Err(sqlx::Error::Database(error)) => {
                let reason = ChangeRejection::Database(database_error(&with_hint(
                    database_error_info(error.as_ref()),
                )));
                rollback(connection).await;
                return Ok(ApplyReport::RolledBack {
                    change: Some(statement.change),
                    reason,
                });
            }
            Err(error) => {
                drop(connection.detach());
                return Err(map_sqlx_error(error));
            }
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
            let reason =
                ChangeRejection::Database(database_error(&database_error_info(error.as_ref())));
            rollback(connection).await;
            Ok(ApplyReport::RolledBack {
                change: None,
                reason,
            })
        }
        Err(error) => {
            drop(connection.detach());
            Ok(ApplyReport::Unknown {
                message: map_sqlx_error(error).to_string(),
            })
        }
    }
}

/// Errors that come from the session or the server going away, or that say outright that the
/// outcome is not known. They do not prove that a `COMMIT` did not happen.
fn ends_the_session(error: &dyn sqlx::error::DatabaseError) -> bool {
    error.code().is_some_and(|code| {
        let connection_or_shutdown = ["08", "57P", "58", "XX"]
            .iter()
            .any(|class| code.starts_with(class));
        connection_or_shutdown || code == "40003"
    })
}

fn with_hint(mut info: DatabaseErrorInfo) -> DatabaseErrorInfo {
    if info.sqlstate == LOCK_NOT_AVAILABLE && info.hint.is_none() {
        info.hint = Some(LOCK_TIMEOUT_HINT.to_owned());
    }
    info
}

/// A connection that cannot roll back is closed instead of returned to the pool.
async fn rollback(mut connection: sqlx::pool::PoolConnection<Postgres>) {
    if sqlx::raw_sql("ROLLBACK")
        .execute(&mut *connection)
        .await
        .is_err()
    {
        drop(connection.detach());
    }
}
