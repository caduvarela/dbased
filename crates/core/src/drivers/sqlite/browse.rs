//! Describing, paging and editing a table on the pool (docs/PROJECT.md Part 13).

use dbased_commands::{BrowseReadOnly, ChangeCounts, ChangeRejection, ColumnReadOnly, Value};
use sqlx::sqlite::{SqlitePool, SqliteRow};
use sqlx::{Connection as _, Row as _, Sqlite, SqliteConnection};

use super::dialect::DIALECT;
use super::errors::{database_error_info, map_sqlx_error};
use super::interrupt::Interrupt;
use super::values::convert_row;
use crate::browse::{
    ApplyReport, BrowsePage, BrowseRow, EditDialect as _, EditPlan, PageCursor, ShapeColumn,
    ShapeIdentity, TableKind, TableShape, choose_identity, export_template, finish_page,
    page_template,
};
use crate::drivers::binding::query_builder;
use crate::drivers::session_support::{browse_stopped, close_connection, run_stoppable, send_rows};
use crate::service::database_error;
use crate::{CoreError, DatabaseErrorInfo, RowSink, SessionId, TableRef};
use tokio_util::sync::CancellationToken;

/// One row of `table_xinfo`.
pub(super) struct ColumnRecord {
    pub(super) name: String,
    pub(super) declared_type: String,
    not_null: bool,
    pub(super) default: Option<String>,
    pub(super) primary_position: i64,
    pub(super) hidden: i64,
}

pub(super) async fn describe_table(
    pool: &SqlitePool,
    table: &TableRef,
    read_only_connection: bool,
) -> Result<TableShape, CoreError> {
    let kind = table_kind(pool, table).await?;
    let records = column_records(pool, table).await?;
    let rowid_table = kind == TableKind::Table && !is_without_rowid(pool, table).await?;
    let mut columns = shape_columns(&records, rowid_table, kind == TableKind::Table);
    let identity = if kind == TableKind::Table {
        identity_of(pool, table, &records, &columns, rowid_table).await?
    } else {
        ShapeIdentity::None
    };
    record_key_collations(pool, table, &identity, &mut columns).await?;
    let read_only = match kind {
        TableKind::View => Some(BrowseReadOnly::View),
        TableKind::VirtualTable => Some(BrowseReadOnly::VirtualTable),
        _ if read_only_connection => Some(BrowseReadOnly::ReadOnlyConnection),
        _ => None,
    };
    Ok(TableShape {
        table: table.clone(),
        kind,
        columns,
        identity,
        read_only,
        rows_from_children: false,
        row_estimate: None,
        filter: Vec::new(),
    })
}

/// The only schema of a pool connection that holds objects.
pub(super) const MAIN_SCHEMA: &str = "main";

// @NOTE: not `pragma_table_list`, which is quadratic on first use (docs/PROJECT.md 14.3).
pub(super) async fn table_kind(
    pool: &SqlitePool,
    table: &TableRef,
) -> Result<TableKind, CoreError> {
    if table.schema != MAIN_SCHEMA {
        return Err(missing_table(table));
    }
    let listed = sqlx::query_as::<_, (bool, bool)>(
        "SELECT type = 'view', rootpage = 0 FROM main.sqlite_schema \
         WHERE type IN ('table', 'view') AND name = ?",
    )
    .bind(&table.name)
    .fetch_optional(pool)
    .await
    .map_err(map_sqlx_error)?;
    let Some((is_view, has_no_root_page)) = listed else {
        return Err(missing_table(table));
    };
    // @NOTE: a view has no root page either; among tables only a virtual one has none.
    Ok(if is_view {
        TableKind::View
    } else if has_no_root_page {
        TableKind::VirtualTable
    } else {
        TableKind::Table
    })
}

/// The index that enforces the primary key. An `INTEGER PRIMARY KEY` of a rowid table has none.
async fn primary_key_index(
    pool: &SqlitePool,
    table: &TableRef,
) -> Result<Option<String>, CoreError> {
    sqlx::query_scalar::<_, String>("SELECT name FROM pragma_index_list(?, ?) WHERE origin = 'pk'")
        .bind(&table.name)
        .bind(&table.schema)
        .fetch_optional(pool)
        .await
        .map_err(map_sqlx_error)
}

/// Every entry of an index of a rowid table carries the rowid, which `index_xinfo` lists as
/// column -1. A `WITHOUT ROWID` table always has a primary key index, and it carries none.
pub(super) async fn is_without_rowid(
    pool: &SqlitePool,
    table: &TableRef,
) -> Result<bool, CoreError> {
    let Some(index) = primary_key_index(pool, table).await? else {
        return Ok(false);
    };
    sqlx::query_scalar::<_, bool>(
        "SELECT NOT EXISTS (SELECT 1 FROM pragma_index_xinfo(?, ?) WHERE cid = -1)",
    )
    .bind(&index)
    .bind(&table.schema)
    .fetch_one(pool)
    .await
    .map_err(map_sqlx_error)
}

fn missing_table(table: &TableRef) -> CoreError {
    // @NOTE: SQLite has no SQLSTATE; the field carries the generic result code (12.7).
    CoreError::Database(DatabaseErrorInfo::new(
        "1",
        format!(
            "the table \"{}\".\"{}\" does not exist",
            table.schema, table.name
        ),
    ))
}

pub(super) async fn column_records(
    pool: &SqlitePool,
    table: &TableRef,
) -> Result<Vec<ColumnRecord>, CoreError> {
    let rows = sqlx::query(
        "SELECT name, type, \"notnull\", dflt_value, pk, hidden \
         FROM pragma_table_xinfo(?, ?) ORDER BY cid",
    )
    .bind(&table.name)
    .bind(&table.schema)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    let mut records = Vec::with_capacity(rows.len());
    for row in &rows {
        records.push(ColumnRecord {
            name: row.try_get("name").map_err(map_sqlx_error)?,
            declared_type: row.try_get("type").map_err(map_sqlx_error)?,
            not_null: row.try_get::<i64, _>("notnull").map_err(map_sqlx_error)? != 0,
            default: row.try_get("dflt_value").map_err(map_sqlx_error)?,
            primary_position: row.try_get("pk").map_err(map_sqlx_error)?,
            hidden: row.try_get("hidden").map_err(map_sqlx_error)?,
        });
    }
    Ok(records)
}

/// Whether a single `INTEGER PRIMARY KEY` makes this column the alias of the rowid.
fn is_rowid_alias(records: &[ColumnRecord], record: &ColumnRecord, rowid_table: bool) -> bool {
    rowid_table
        && record.primary_position == 1
        && record.declared_type.eq_ignore_ascii_case("INTEGER")
        && records
            .iter()
            .filter(|other| other.primary_position > 0)
            .count()
            == 1
}

/// A primary key column of a rowid table accepts NULL unless it is the alias of the rowid.
pub(super) fn never_null(
    records: &[ColumnRecord],
    record: &ColumnRecord,
    rowid_table: bool,
    is_table: bool,
) -> bool {
    let in_key = record.primary_position > 0;
    record.not_null
        || is_rowid_alias(records, record, rowid_table)
        || (in_key && !rowid_table && is_table)
}

/// The columns `SELECT *` returns: hidden virtual table columns (hidden = 1) are not among them.
fn shape_columns(records: &[ColumnRecord], rowid_table: bool, is_table: bool) -> Vec<ShapeColumn> {
    records
        .iter()
        .filter(|record| record.hidden != 1)
        .map(|record| {
            let alias = is_rowid_alias(records, record, rowid_table);
            let never_null = never_null(records, record, rowid_table, is_table);
            let generated = matches!(record.hidden, 2 | 3);
            ShapeColumn {
                name: record.name.clone(),
                declared_type: record.declared_type.clone(),
                nullable: !never_null,
                has_default: record.default.is_some() || alias,
                read_only: generated.then_some(ColumnReadOnly::Generated),
                decode_type: record.declared_type.clone(),
                assign_type: None,
                collation: None,
            }
        })
        .collect()
}

async fn identity_of(
    pool: &SqlitePool,
    table: &TableRef,
    records: &[ColumnRecord],
    columns: &[ShapeColumn],
    rowid_table: bool,
) -> Result<ShapeIdentity, CoreError> {
    let mut key: Vec<(i64, u32)> = records
        .iter()
        .filter(|record| record.primary_position > 0)
        .filter_map(|record| Some((record.primary_position, position_of(columns, &record.name)?)))
        .collect();
    key.sort_unstable();
    let primary: Vec<u32> = key.into_iter().map(|(_, position)| position).collect();
    // @NOTE: a key that may hold NULL is no exact identity; it falls through to the next tier.
    let primary_is_exact = !primary.is_empty()
        && primary.iter().all(|position| {
            columns
                .get(*position as usize)
                .is_some_and(|column| !column.nullable)
        });
    let unique = unique_indexes(pool, table, columns).await?;
    let chosen = choose_identity(primary_is_exact.then_some(primary), unique, columns);
    if chosen != ShapeIdentity::None || !rowid_table {
        return Ok(chosen);
    }
    Ok(match rowid_alias(columns) {
        Some(alias) => ShapeIdentity::RowId { alias },
        None => ShapeIdentity::None,
    })
}

/// Reads how the index behind the identity collates its columns: it can differ from the
/// column's own collation, and only the index's one keeps the keys distinct.
async fn record_key_collations(
    pool: &SqlitePool,
    table: &TableRef,
    identity: &ShapeIdentity,
    columns: &mut [ShapeColumn],
) -> Result<(), CoreError> {
    let index = match identity {
        ShapeIdentity::UniqueIndex { name, .. } => Some(name.clone()),
        // @NOTE: an `INTEGER PRIMARY KEY` is the rowid and has no index.
        ShapeIdentity::PrimaryKey { .. } => primary_key_index(pool, table).await?,
        ShapeIdentity::RowId { .. } | ShapeIdentity::None => None,
    };
    let Some(index) = index else {
        return Ok(());
    };
    let parts = sqlx::query_as::<_, (String, String)>(
        "SELECT name, coll FROM pragma_index_xinfo(?, ?) WHERE key = 1 AND name IS NOT NULL",
    )
    .bind(&index)
    .bind(&table.schema)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    for (name, collation) in parts {
        if let Some(column) = columns.iter_mut().find(|column| column.name == name) {
            column.collation = Some(collation);
        }
    }
    Ok(())
}

fn position_of(columns: &[ShapeColumn], name: &str) -> Option<u32> {
    let position = columns.iter().position(|column| column.name == name)?;
    u32::try_from(position).ok()
}

/// The first of the three rowid names no real column shadows.
fn rowid_alias(columns: &[ShapeColumn]) -> Option<String> {
    ["rowid", "_rowid_", "oid"]
        .into_iter()
        .find(|alias| {
            !columns
                .iter()
                .any(|column| column.name.eq_ignore_ascii_case(alias))
        })
        .map(str::to_owned)
}

/// Unique indexes that are not partial and have no expression parts (13.2).
async fn unique_indexes(
    pool: &SqlitePool,
    table: &TableRef,
    columns: &[ShapeColumn],
) -> Result<Vec<(String, Vec<u32>)>, CoreError> {
    let indexes = sqlx::query_scalar::<_, String>(
        "SELECT name FROM pragma_index_list(?, ?) \
         WHERE \"unique\" = 1 AND partial = 0 AND origin <> 'pk'",
    )
    .bind(&table.name)
    .bind(&table.schema)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    let mut found = Vec::new();
    for index in indexes {
        let parts = sqlx::query_as::<_, (Option<String>,)>(
            "SELECT name FROM pragma_index_xinfo(?, ?) WHERE key = 1 ORDER BY seqno",
        )
        .bind(&index)
        .bind(&table.schema)
        .fetch_all(pool)
        .await
        .map_err(map_sqlx_error)?;
        let positions: Option<Vec<u32>> = parts
            .iter()
            .map(|(name,)| position_of(columns, name.as_deref()?))
            .collect();
        if let Some(positions) = positions {
            found.push((index, positions));
        }
    }
    Ok(found)
}

pub(super) async fn fetch_page(
    pool: &SqlitePool,
    shape: &TableShape,
    cursor: &PageCursor,
    limit: u64,
    stop: &CancellationToken,
) -> Result<BrowsePage, CoreError> {
    let mut connection = pool.acquire().await.map_err(map_sqlx_error)?;
    let interrupt = Interrupt::default();
    interrupt
        .install(&mut connection)
        .await
        .map_err(map_sqlx_error)?;
    let template = page_template(&DIALECT, shape, cursor, limit);
    let mut builder = query_builder::<Sqlite>(&template);
    let fetching = builder.build().fetch_all(&mut *connection);
    // @NOTE: each connection has its own flag, so the id names nothing.
    let Some(fetched) = run_stoppable(fetching, stop, &interrupt, SessionId(0)).await else {
        connection.detach().close_hard().await.ok();
        return Err(browse_stopped());
    };
    // @NOTE: back to the pool without the flag, or a later read would carry this one's.
    let mut handle = connection.lock_handle().await.map_err(map_sqlx_error)?;
    handle.remove_progress_handler();
    drop(handle);
    let rows = fetched.map_err(map_sqlx_error)?;
    let mut decoded = Vec::with_capacity(rows.len());
    for row in &rows {
        decoded.push(decode_row(shape, row)?);
    }
    Ok(finish_page(shape, cursor, decoded, limit))
}

/// Streams every row from `cursor` on, on a connection taken out of the pool so that a long
/// export does not hold one of its two places. `false` when `stop` ended it.
pub(super) async fn stream_rows(
    pool: &SqlitePool,
    shape: &TableShape,
    cursor: &PageCursor,
    sink: RowSink,
    stop: &CancellationToken,
) -> Result<bool, CoreError> {
    let mut connection = pool.acquire().await.map_err(map_sqlx_error)?.detach();
    let interrupt = Interrupt::default();
    interrupt
        .install(&mut connection)
        .await
        .map_err(map_sqlx_error)?;
    let template = export_template(&DIALECT, shape, cursor);
    let mut builder = query_builder::<Sqlite>(&template);
    let rows = builder.build().fetch(&mut connection);
    let decode = |row: &SqliteRow| decode_row(shape, row).map(|row| row.values);
    let sending = send_rows(rows, decode, map_sqlx_error, &sink);
    let Some(sent) = run_stoppable(sending, stop, &interrupt, SessionId(0)).await else {
        connection.close_hard().await.ok();
        return Ok(false);
    };
    close_connection(connection).await;
    sent.map(|()| true)
}

fn decode_row(shape: &TableShape, row: &SqliteRow) -> Result<BrowseRow, CoreError> {
    let hidden = DIALECT.hidden_select_items(shape);
    let mut values = convert_row(row)?;
    let visible = values.split_off(hidden.min(values.len()));
    let rowid = match values.first() {
        Some(Value::Int(rowid)) => Some(*rowid),
        _ => None,
    };
    Ok(BrowseRow {
        values: visible,
        rowid,
    })
}

/// Runs the plan in one `BEGIN IMMEDIATE` transaction (13.6): the write lock is taken up front,
/// so a busy database fails at once instead of after some statements.
pub(super) async fn apply_edits(
    pool: &SqlitePool,
    plan: &EditPlan,
) -> Result<ApplyReport, CoreError> {
    let mut pooled = pool.acquire().await.map_err(map_sqlx_error)?;
    let mut clean = true;
    let report = run_transaction(&mut pooled, plan, &mut clean).await;
    if !clean {
        // @NOTE: a connection that may still hold the transaction must not go back to the pool.
        pooled.detach().close_hard().await.ok();
    }
    report
}

async fn run_transaction(
    connection: &mut SqliteConnection,
    plan: &EditPlan,
    clean: &mut bool,
) -> Result<ApplyReport, CoreError> {
    // @NOTE: a busy database stops here, before there is a transaction to report on.
    sqlx::raw_sql("BEGIN IMMEDIATE")
        .execute(&mut *connection)
        .await
        .map_err(map_sqlx_error)?;
    let mut counts = ChangeCounts::default();
    for statement in &plan.statements {
        let mut builder = query_builder::<Sqlite>(&statement.template);
        let affected = match builder.build().execute(&mut *connection).await {
            Ok(done) => done.rows_affected(),
            Err(sqlx::Error::Database(error)) => {
                let info = database_error_info(error.as_ref());
                *clean = rollback(connection).await;
                return Ok(ApplyReport::RolledBack {
                    change: Some(statement.change),
                    reason: ChangeRejection::Database(database_error(&info)),
                });
            }
            Err(error) => {
                *clean = false;
                return Err(map_sqlx_error(error));
            }
        };
        if affected != 1 {
            *clean = rollback(connection).await;
            return Ok(ApplyReport::RolledBack {
                change: Some(statement.change),
                reason: ChangeRejection::Conflict { matched: affected },
            });
        }
        counts.record(statement.kind);
    }
    match sqlx::raw_sql("COMMIT").execute(&mut *connection).await {
        Ok(_) => Ok(ApplyReport::Committed(counts)),
        Err(sqlx::Error::Database(error)) if !is_io_error(error.as_ref()) => {
            let info = database_error_info(error.as_ref());
            *clean = rollback(connection).await;
            Ok(ApplyReport::RolledBack {
                change: None,
                reason: ChangeRejection::Database(database_error(&info)),
            })
        }
        Err(error) => {
            *clean = false;
            Ok(ApplyReport::Unknown {
                message: map_sqlx_error(error).to_string(),
            })
        }
    }
}

/// `SQLITE_IOERR` and its extended codes: a failed write or sync can leave the commit on disk.
fn is_io_error(error: &dyn sqlx::error::DatabaseError) -> bool {
    error
        .code()
        .and_then(|code| code.parse::<u32>().ok())
        .is_some_and(|code| code & 0xff == 10)
}

/// Whether the connection is clean afterwards. An error already ended the transaction in some
/// cases, which makes this `ROLLBACK` fail harmlessly.
async fn rollback(connection: &mut SqliteConnection) -> bool {
    match sqlx::raw_sql("ROLLBACK").execute(connection).await {
        Ok(_) => true,
        Err(sqlx::Error::Database(error)) => error.message().contains("no transaction is active"),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every way of declaring a key that moves where SQLite keeps the rows.
    const SCHEMA: [&str; 23] = [
        "create table alias_key (id integer primary key, note text)",
        "create table alias_without (id integer primary key, note text) without rowid",
        "create table pair (a text, b int, primary key (a, b))",
        "create table pair_without (a text, b int, primary key (a, b)) without rowid",
        "create table named_rowid (id text primary key, rowid int, _rowid_ int)",
        "create table named_rowid_without (id text primary key, rowid int) without rowid",
        "create table descending (id integer primary key desc)",
        "create table only_unique (a int unique, b int)",
        "create table no_key (a int)",
        "create table strict_key (a text primary key) strict",
        "create table strict_without (a text primary key) strict, without rowid",
        "create table spaced (a text primary key) WiThOuT   RoWiD",
        "create table ordered (a text, b text, c int, \
         primary key (b desc, a collate nocase)) without rowid",
        "create table unique_first (a text unique primary key)",
        "create table unique_first_without (a text unique primary key) without rowid",
        "create table unique_after (a text, unique (a), primary key (a)) without rowid",
        "create table extra_index (id int primary key, b int unique) without rowid",
        "create table \"Odd name\" (\"a b\" text primary key) without rowid",
        "create table computed (a int primary key, b int as (a * 2) stored)",
        "create view a_view as select a from no_key",
        "create virtual table notes using fts5(body)",
        "create virtual table places using rtree(id, low, high)",
        "create table auto_key (id integer primary key autoincrement)",
    ];

    #[tokio::test]
    async fn kind_and_rowid_agree_with_pragma_table_list() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        for statement in SCHEMA {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }
        let listed = sqlx::query_as::<_, (String, String, bool)>(
            "SELECT name, type, wr FROM pragma_table_list \
             WHERE schema = 'main' AND name <> 'sqlite_schema'",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert!(listed.len() > SCHEMA.len(), "shadow tables are listed too");

        for (name, listed_type, without_rowid) in listed {
            let table = TableRef {
                schema: MAIN_SCHEMA.to_owned(),
                name,
            };
            let kind = table_kind(&pool, &table).await.unwrap();
            let expected = match listed_type.as_str() {
                "view" => TableKind::View,
                "virtual" => TableKind::VirtualTable,
                _ => TableKind::Table,
            };
            assert_eq!(kind, expected, "{}", table.name);
            if kind == TableKind::Table {
                let found = is_without_rowid(&pool, &table).await.unwrap();
                assert_eq!(found, without_rowid, "{}", table.name);
            }
        }
    }

    #[tokio::test]
    async fn a_missing_table_or_another_schema_is_an_error() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query("create table t (a int)")
            .execute(&pool)
            .await
            .unwrap();

        for (schema, name) in [
            ("main", "nope"),
            ("main", "T"),
            ("temp", "t"),
            ("other", "t"),
        ] {
            let table = TableRef {
                schema: schema.to_owned(),
                name: name.to_owned(),
            };
            assert!(table_kind(&pool, &table).await.is_err(), "{schema}.{name}");
        }
    }
}
