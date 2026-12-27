//! Opening the file: its permissions, pragmas, versions, and what its errors mean.

use std::fs::OpenOptions;
use std::io;
use std::path::Path;
use std::time::Duration;

use dbased_commands::{HistoryProblem, StorageProblem};
use sqlx::sqlite::{SqliteConnectOptions, SqliteSynchronous};
use sqlx::{ConnectOptions, Connection, SqliteConnection};

use super::failure;
use crate::CoreError;
use crate::files::{create_private_directory, owner_only, storage_problem};

const VERSION: i64 = 2;
const BUSY_TIMEOUT: Duration = Duration::from_secs(2);

const VERSION_1: [&str; 5] = [
    "create table runs (
        id integer primary key autoincrement,
        ran_at integer not null,
        run_count integer not null default 1,
        connection_id integer not null,
        connection_name text not null,
        database_name text,
        statements integer not null,
        stopped_at integer,
        elapsed_ms integer not null,
        rows_returned integer,
        rows_affected integer,
        outcome integer not null,
        error text,
        size integer not null,
        sql_hash integer not null,
        sql text not null
    ) strict",
    "create index runs_by_time on runs (ran_at desc, id desc, size)",
    "create index runs_by_connection on runs (connection_id, connection_name, ran_at desc, id desc)",
    "create index runs_by_text on runs (connection_id, sql_hash)",
    "pragma user_version = 1",
];

/// The values of a run's parameters, as JSON; null without any.
const VERSION_2: [&str; 2] = [
    "alter table runs add column parameters text",
    "pragma user_version = 2",
];

pub(super) async fn open(path: &Path) -> Result<SqliteConnection, CoreError> {
    create_file(path).map_err(|error| {
        let problem = HistoryProblem::Storage(storage_problem(&error));
        failure(problem, format!("cannot create the history: {error}"))
    })?;
    let mut connection = connect(path).await?;
    // @NOTE: before anything that writes, as a newer file is left untouched.
    let version = user_version(&mut connection).await?;
    if version > VERSION {
        connection.close().await.ok();
        let context = format!("the history has version {version}");
        return Err(failure(HistoryProblem::NewerVersion, context));
    }
    // @NOTE: a network disk may not do it; the default mode then stays.
    sqlx::query("pragma journal_mode = wal")
        .execute(&mut connection)
        .await
        .ok();
    if version < VERSION {
        migrate(&mut connection).await?;
    }
    Ok(connection)
}

/// Whether the file, if there is one, passes SQLite's own check.
pub(super) async fn is_sound(path: &Path) -> bool {
    if !path.exists() {
        return true;
    }
    let Ok(mut connection) = connect(path).await else {
        return false;
    };
    let check: Result<String, _> = sqlx::query_scalar("pragma quick_check(1)")
        .fetch_one(&mut connection)
        .await;
    connection.close().await.ok();
    match check {
        Ok(answer) => answer == "ok",
        // @NOTE: a busy file proves nothing, and is not moved aside.
        Err(error) => problem_of(&error) != HistoryProblem::Damaged,
    }
}

/// Creates it empty and private before SQLite does, which gives `-wal` and `-shm` its mode.
fn create_file(path: &Path) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        create_private_directory(directory)?;
    }
    if path.exists() {
        return Ok(());
    }
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    owner_only(&mut options).open(path)?;
    Ok(())
}

async fn connect(path: &Path) -> Result<SqliteConnection, CoreError> {
    SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(false)
        .busy_timeout(BUSY_TIMEOUT)
        .synchronous(SqliteSynchronous::Normal)
        .pragma("secure_delete", "ON")
        .disable_statement_logging()
        .connect()
        .await
        .map_err(history_error)
}

async fn user_version(connection: &mut SqliteConnection) -> Result<i64, CoreError> {
    sqlx::query_scalar("pragma user_version")
        .fetch_one(connection)
        .await
        .map_err(history_error)
}

async fn migrate(connection: &mut SqliteConnection) -> Result<(), CoreError> {
    let mut transaction = connection
        .begin_with("begin immediate")
        .await
        .map_err(history_error)?;
    // @NOTE: read again under the write lock, as another copy may have just done it.
    let found = user_version(&mut transaction).await?;
    let steps = [VERSION_1.as_slice(), VERSION_2.as_slice()];
    // @NOTE: a version is the number of steps already taken.
    let done = usize::try_from(found).unwrap_or(0);
    for statement in steps.into_iter().skip(done).flatten().copied() {
        sqlx::query(statement)
            .execute(&mut *transaction)
            .await
            .map_err(history_error)?;
    }
    transaction.commit().await.map_err(history_error)
}

/// The message is SQLite's, which never holds bound values.
pub(super) fn history_error(error: sqlx::Error) -> CoreError {
    failure(problem_of(&error), error.to_string())
}

fn problem_of(error: &sqlx::Error) -> HistoryProblem {
    let other = StorageProblem::Other { code: None };
    let storage = match error {
        sqlx::Error::Io(error) => storage_problem(error),
        sqlx::Error::Database(database) => {
            let extended = database.code().and_then(|code| code.parse::<i32>().ok());
            // @NOTE: the low byte is SQLite's primary result code.
            match extended.map(|code| code & 0xff) {
                Some(5 | 6) => return HistoryProblem::Busy,
                Some(11 | 26) => return HistoryProblem::Damaged,
                Some(13) => StorageProblem::DiskFull,
                Some(8) => StorageProblem::ReadOnly,
                Some(3 | 14 | 23) => StorageProblem::PermissionDenied,
                _ => other,
            }
        }
        _ => other,
    };
    HistoryProblem::Storage(storage)
}
