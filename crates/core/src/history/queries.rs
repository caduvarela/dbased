//! The SQL of the history: fixed text and bound values only.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dbased_commands::{
    ConnectionId, HistoryCursor, HistoryEntry, HistoryId, HistoryOutcome, HistoryPage,
    HistoryQuery, HistoryRows, LocalTime, SavedConnection, SavedParameter,
};
use futures_util::TryStreamExt;
use sqlx::sqlite::SqliteRow;
use sqlx::{Connection, QueryBuilder, Row, Sqlite, SqliteConnection};

use super::schema::history_error;
use super::{NewRun, Retention};
use crate::CoreError;
use crate::saved_parameters::{parameters, records};

const PAGE_ENTRIES: usize = 100;
const PAGE_BYTES: i64 = 1024 * 1024;
const SEARCH_CHARACTERS: usize = 500;
const MESSAGE_CHARACTERS: usize = 1_000;

const COMPLETED: i64 = 0;
const FAILED: i64 = 1;
const CANCELLED: i64 = 2;

// @NOTE: the `+` keeps SQLite on the index of the text's hash.
pub(super) const FIND_REPEAT: &str = "select id from runs
    where connection_id = ?1 and sql_hash = ?2
    and +connection_name = ?3 and database_name is ?4 and sql = ?5";

pub(super) const CONNECTIONS: &str = "select connection_id, connection_name from runs
    group by connection_id, connection_name order by max(ran_at) desc, max(id) desc";

/// Looks each run up and writes it, in one transaction so that two copies cannot both insert
/// a text. Returns how many entries the limits removed.
pub(super) async fn write(
    connection: &mut SqliteConnection,
    runs: &[NewRun],
    trim: Option<Retention>,
) -> Result<u64, CoreError> {
    let mut transaction = connection
        .begin_with("begin immediate")
        .await
        .map_err(history_error)?;
    for run in runs {
        upsert(&mut transaction, run).await?;
    }
    let removed = match trim {
        Some(limits) => remove_over(&mut transaction, limits).await?,
        None => 0,
    };
    transaction.commit().await.map_err(history_error)?;
    Ok(removed)
}

/// How many entries `remove_over` would delete. Each limit cuts the oldest, so together they
/// keep the newest entries that fit all three.
pub(super) async fn count_over(
    connection: &mut SqliteConnection,
    limits: Retention,
) -> Result<u64, CoreError> {
    let age_ms = i64::try_from(limits.age.as_millis()).unwrap_or(i64::MAX);
    let sql_bytes = i64::try_from(limits.sql_bytes).unwrap_or(i64::MAX);
    let count: i64 = sqlx::query_scalar(
        "select count(*) from (select ran_at,
         row_number() over (order by ran_at desc, id desc) as place,
         sum(size) over (order by ran_at desc, id desc rows unbounded preceding) as total
         from runs) where ran_at < ? or place > ? or total > ?",
    )
    .bind(now_ms().saturating_sub(age_ms))
    .bind(i64::from(limits.entries))
    .bind(sql_bytes)
    .fetch_one(connection)
    .await
    .map_err(history_error)?;
    Ok(count.unsigned_abs())
}

/// The limits alone, for when they were just lowered.
pub(super) async fn trim(
    connection: &mut SqliteConnection,
    limits: Retention,
) -> Result<u64, CoreError> {
    let mut transaction = connection
        .begin_with("begin immediate")
        .await
        .map_err(history_error)?;
    let removed = remove_over(&mut transaction, limits).await?;
    transaction.commit().await.map_err(history_error)?;
    Ok(removed)
}

async fn upsert(connection: &mut SqliteConnection, run: &NewRun) -> Result<(), CoreError> {
    let connection_id = run.connection.id.0 as i64;
    let size = run.bytes() as i64;
    let parameters = encoded(&run.parameters)?;
    let hash = sql_hash(&run.sql);
    let repeated: Option<i64> = sqlx::query_scalar(FIND_REPEAT)
        .bind(connection_id)
        .bind(hash)
        .bind(run.connection.name.as_str())
        .bind(run.database.as_deref())
        .bind(run.sql.as_str())
        .fetch_optional(&mut *connection)
        .await
        .map_err(history_error)?;
    let statement = match repeated {
        Some(_) => {
            "update runs set run_count = run_count + 1, ran_at = ?1, statements = ?2,
             stopped_at = ?3, elapsed_ms = ?4, rows_returned = ?5, rows_affected = ?6,
             outcome = ?7, error = ?8, parameters = ?9, size = ?10 where id = ?11"
        }
        None => {
            "insert into runs (ran_at, statements, stopped_at, elapsed_ms, rows_returned,
             rows_affected, outcome, error, parameters, size, connection_id, connection_name,
             database_name, sql_hash, sql)
             values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)"
        }
    };
    let (outcome, stopped_at, message) = match &run.outcome {
        HistoryOutcome::Completed => (COMPLETED, None, None),
        HistoryOutcome::Failed { statement, message } => {
            let message: String = message.chars().take(MESSAGE_CHARACTERS).collect();
            (FAILED, Some(*statement), Some(message))
        }
        HistoryOutcome::Cancelled { statement } => (CANCELLED, Some(*statement), None),
    };
    let (returned, affected) = match run.rows {
        Some(HistoryRows::Returned(rows)) => (Some(rows as i64), None),
        Some(HistoryRows::Affected(rows)) => (None, Some(rows as i64)),
        None => (None, None),
    };
    let elapsed_ms = i64::try_from(run.elapsed.as_millis()).unwrap_or(i64::MAX);
    let query = sqlx::query(statement)
        .bind(run.ran_at_ms)
        .bind(run.statements)
        .bind(stopped_at)
        .bind(elapsed_ms)
        .bind(returned)
        .bind(affected)
        .bind(outcome)
        .bind(message)
        .bind(parameters)
        .bind(size);
    let query = match repeated {
        Some(id) => query.bind(id),
        None => query
            .bind(connection_id)
            .bind(run.connection.name.as_str())
            .bind(run.database.as_deref())
            .bind(hash)
            .bind(run.sql.as_str()),
    };
    query.execute(connection).await.map_err(history_error)?;
    Ok(())
}

fn encoded(parameters: &[SavedParameter]) -> Result<Option<String>, CoreError> {
    if parameters.is_empty() {
        return Ok(None);
    }
    serde_json::to_string(&records(parameters))
        .map(Some)
        .map_err(|error| CoreError::Internal(format!("cannot encode the parameters: {error}")))
}

// @NOTE: values that cannot be read, as after a hand edit, do not hide the entry.
fn decoded(column: Option<String>) -> Vec<SavedParameter> {
    let records = column.and_then(|json| serde_json::from_str(&json).ok());
    records.map(parameters).unwrap_or_default()
}

/// FNV-1a over the bytes. It is stored, so it must never change: the standard library's
/// hasher may between Rust versions.
pub(super) fn sql_hash(sql: &str) -> i64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in sql.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash.cast_signed()
}

/// The oldest go first: by age, then by count, then by the size of their SQL.
async fn remove_over(
    connection: &mut SqliteConnection,
    limits: Retention,
) -> Result<u64, CoreError> {
    let age_ms = i64::try_from(limits.age.as_millis()).unwrap_or(i64::MAX);
    let oldest_ms = now_ms().saturating_sub(age_ms);
    let sql_bytes = i64::try_from(limits.sql_bytes).unwrap_or(i64::MAX);
    let removals = [
        ("delete from runs where ran_at < ?", oldest_ms),
        (
            "delete from runs where id in
             (select id from runs order by ran_at desc, id desc limit -1 offset ?)",
            i64::from(limits.entries),
        ),
        (
            "delete from runs where id in (select id from
             (select id, sum(size) over (order by ran_at desc, id desc
             rows unbounded preceding) as total from runs) where total > ?)",
            sql_bytes,
        ),
    ];
    let mut removed = 0;
    for (statement, bound) in removals {
        let done = sqlx::query(statement)
            .bind(bound)
            .execute(&mut *connection)
            .await
            .map_err(history_error)?;
        removed += done.rows_affected();
    }
    Ok(removed)
}

fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| {
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    })
}

/// The ids and sizes a page starts from, one more than it holds.
pub(super) fn page_ids(prefix: &str, query: &HistoryQuery) -> QueryBuilder<Sqlite> {
    let mut builder = QueryBuilder::new(prefix);
    builder.push("select id, size, ran_at from runs where true");
    let text: String = query.text.chars().take(SEARCH_CHARACTERS).collect();
    for word in text.split_whitespace() {
        let escaped = word
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        builder.push(" and sql like ");
        builder.push_bind(format!("%{escaped}%"));
        builder.push(" escape '\\'");
    }
    if let Some(wanted) = &query.connection {
        builder.push(" and connection_id = ");
        builder.push_bind(wanted.id.0 as i64);
        builder.push(" and connection_name = ");
        builder.push_bind(wanted.name.clone());
    }
    if let Some(after) = query.after {
        builder.push(" and (ran_at, id) < (");
        builder.push_bind(after.ran_at_ms);
        builder.push(", ");
        builder.push_bind(after.id.0);
        builder.push(")");
    }
    builder.push(" order by ran_at desc, id desc limit ");
    builder.push_bind(PAGE_ENTRIES as i64 + 1);
    builder
}

struct Chosen {
    ids: Vec<i64>,
    next: Option<HistoryCursor>,
}

/// Takes entries until the page is full, at least one.
async fn choose(
    connection: &mut SqliteConnection,
    query: &HistoryQuery,
) -> Result<Chosen, CoreError> {
    let mut builder = page_ids("", query);
    let mut rows = builder.build().fetch(connection);
    let mut chosen = Chosen {
        ids: Vec::new(),
        next: None,
    };
    let mut bytes = 0;
    let mut last = None;
    while let Some(row) = rows.try_next().await.map_err(history_error)? {
        let id: i64 = row.try_get("id").map_err(history_error)?;
        bytes += row.try_get::<i64, _>("size").map_err(history_error)?;
        let full = chosen.ids.len() == PAGE_ENTRIES || bytes > PAGE_BYTES;
        if full && !chosen.ids.is_empty() {
            chosen.next = last;
            break;
        }
        let ran_at_ms = row.try_get("ran_at").map_err(history_error)?;
        chosen.ids.push(id);
        last = Some(HistoryCursor {
            ran_at_ms,
            id: HistoryId(id),
        });
    }
    Ok(chosen)
}

pub(super) async fn page(
    connection: &mut SqliteConnection,
    query: &HistoryQuery,
) -> Result<HistoryPage, CoreError> {
    let mut transaction = connection.begin().await.map_err(history_error)?;
    let chosen = choose(&mut transaction, query).await?;
    let entries = entries(&mut transaction, &chosen.ids).await?;
    let connections = match query.after {
        None => connections(&mut transaction).await?,
        Some(_) => Vec::new(),
    };
    let now: String = sqlx::query_scalar("select strftime('%Y-%m-%d %H:%M', 'now', 'localtime')")
        .fetch_one(&mut *transaction)
        .await
        .map_err(history_error)?;
    transaction.commit().await.map_err(history_error)?;
    Ok(HistoryPage {
        entries,
        next: chosen.next,
        connections,
        now: local_time(&now)?,
        notice: None,
    })
}

async fn entries(
    connection: &mut SqliteConnection,
    ids: &[i64],
) -> Result<Vec<HistoryEntry>, CoreError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut builder = QueryBuilder::<Sqlite>::new(
        "select id, sql, run_count, connection_id, connection_name, database_name, statements,
         stopped_at, elapsed_ms, rows_returned, rows_affected, outcome, error, parameters,
         strftime('%Y-%m-%d %H:%M', ran_at / 1000, 'unixepoch', 'localtime') as local
         from runs where id in (",
    );
    let mut list = builder.separated(", ");
    for id in ids {
        list.push_bind(*id);
    }
    builder.push(") order by ran_at desc, id desc");
    let rows = builder
        .build()
        .fetch_all(connection)
        .await
        .map_err(history_error)?;
    rows.iter().map(entry).collect()
}

fn entry(row: &SqliteRow) -> Result<HistoryEntry, CoreError> {
    let read = || -> Result<(HistoryEntry, String), sqlx::Error> {
        let statement: Option<u32> = row.try_get("stopped_at")?;
        let statement = statement.unwrap_or(1);
        let outcome = match row.try_get("outcome")? {
            FAILED => HistoryOutcome::Failed {
                statement,
                message: row
                    .try_get::<Option<String>, _>("error")?
                    .unwrap_or_default(),
            },
            CANCELLED => HistoryOutcome::Cancelled { statement },
            _ => HistoryOutcome::Completed,
        };
        let returned: Option<i64> = row.try_get("rows_returned")?;
        let affected: Option<i64> = row.try_get("rows_affected")?;
        let rows = returned
            .map(|rows| HistoryRows::Returned(rows as u64))
            .or_else(|| affected.map(|rows| HistoryRows::Affected(rows as u64)));
        let elapsed: i64 = row.try_get("elapsed_ms")?;
        let sql: String = row.try_get("sql")?;
        let entry = HistoryEntry {
            parameters: decoded(row.try_get("parameters")?),
            id: HistoryId(row.try_get("id")?),
            sql: Arc::from(sql),
            // @NOTE: written below, from the text SQLite formats.
            ran_at: LocalTime {
                year: 0,
                month: 1,
                day: 1,
                hour: 0,
                minute: 0,
            },
            run_count: row.try_get("run_count")?,
            connection: saved_connection(row)?,
            database: row.try_get("database_name")?,
            statements: row.try_get("statements")?,
            elapsed: Duration::from_millis(elapsed.unsigned_abs()),
            rows,
            outcome,
        };
        Ok((entry, row.try_get("local")?))
    };
    let (mut entry, local) = read().map_err(history_error)?;
    entry.ran_at = local_time(&local)?;
    Ok(entry)
}

fn saved_connection(row: &SqliteRow) -> Result<SavedConnection, sqlx::Error> {
    let id: i64 = row.try_get("connection_id")?;
    Ok(SavedConnection {
        id: ConnectionId(id as u64),
        name: row.try_get("connection_name")?,
    })
}

async fn connections(connection: &mut SqliteConnection) -> Result<Vec<SavedConnection>, CoreError> {
    let rows = sqlx::query(CONNECTIONS)
        .fetch_all(connection)
        .await
        .map_err(history_error)?;
    let connections: Result<Vec<_>, _> = rows.iter().map(saved_connection).collect();
    connections.map_err(history_error)
}

/// Reads `YYYY-MM-DD HH:MM`.
fn local_time(text: &str) -> Result<LocalTime, CoreError> {
    let mut numbers = text
        .split(['-', ' ', ':'])
        .map(|part| part.parse::<i32>().ok());
    let mut next = || {
        numbers
            .next()
            .flatten()
            .ok_or_else(|| CoreError::Internal("SQLite gave an unreadable time".to_owned()))
    };
    Ok(LocalTime {
        year: next()?,
        month: next()? as u8,
        day: next()? as u8,
        hour: next()? as u8,
        minute: next()? as u8,
    })
}

// @NOTE: `secure_delete` is not enough: when pages are rebalanced SQLite can leave old
// copies of a row in their free space. `VACUUM` writes every page anew.
pub(super) async fn delete(
    connection: &mut SqliteConnection,
    id: HistoryId,
) -> Result<(), CoreError> {
    sqlx::query("delete from runs where id = ?")
        .bind(id.0)
        .execute(&mut *connection)
        .await
        .map_err(history_error)?;
    vacuum(connection).await
}

pub(super) async fn clear(connection: &mut SqliteConnection) -> Result<(), CoreError> {
    sqlx::query("delete from runs")
        .execute(&mut *connection)
        .await
        .map_err(history_error)?;
    vacuum(connection).await
}

async fn vacuum(connection: &mut SqliteConnection) -> Result<(), CoreError> {
    sqlx::query("vacuum")
        .execute(connection)
        .await
        .map_err(history_error)?;
    Ok(())
}

/// False while another copy's read keeps part of the log in use.
pub(super) async fn checkpoint(connection: &mut SqliteConnection) -> Result<bool, CoreError> {
    let row = sqlx::query("pragma wal_checkpoint(truncate)")
        .fetch_one(connection)
        .await
        .map_err(history_error)?;
    let busy: i64 = row.try_get(0).map_err(history_error)?;
    Ok(busy == 0)
}

pub(super) async fn rename(
    connection: &mut SqliteConnection,
    renamed: &SavedConnection,
    new: &str,
) -> Result<(), CoreError> {
    sqlx::query(
        "update runs set connection_name = ? where connection_id = ? and connection_name = ?",
    )
    .bind(new)
    .bind(renamed.id.0 as i64)
    .bind(renamed.name.as_str())
    .execute(connection)
    .await
    .map_err(history_error)?;
    Ok(())
}
