#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! What the servers' timeouts do to a statement whose client stops reading for a while, which
//! is what a pause is (docs/PROJECT.md 26.1). Plain clients, no DBased code: these are the
//! facts the rule of `portion_timeouts.rs` rests on.

mod support;

use std::time::Duration;

use futures_util::TryStreamExt as _;
use sqlx::{Connection as _, MySqlConnection, PgConnection};
use support::mysql;

const BIG: &str = "SELECT n, filler FROM big ORDER BY n";
const ROWS: u64 = 40_000;
/// The timeout under test, and a silence well past it.
const TIMEOUT_MS: u64 = 1_500;
const SILENCE: Duration = Duration::from_secs(4);

/// Reads one row, stays silent, then reads the rest. `Err` is what the statement ended with.
async fn pause_postgres(connection: &mut PgConnection) -> Result<u64, sqlx::Error> {
    let mut rows = sqlx::raw_sql(BIG).fetch(connection);
    rows.try_next().await?;
    tokio::time::sleep(SILENCE).await;
    let mut read = 1;
    while rows.try_next().await?.is_some() {
        read += 1;
    }
    Ok(read)
}

async fn pause_mysql(connection: &mut MySqlConnection) -> Result<u64, sqlx::Error> {
    let mut rows = sqlx::raw_sql(BIG).fetch(connection);
    rows.try_next().await?;
    tokio::time::sleep(SILENCE).await;
    let mut read = 1;
    while rows.try_next().await?.is_some() {
        read += 1;
    }
    Ok(read)
}

fn code(error: &sqlx::Error) -> String {
    error
        .as_database_error()
        .and_then(|error| error.code())
        .map_or_else(|| "no code".to_owned(), |code| code.into_owned())
}

async fn postgres_with_big() -> (support::TestDatabase, PgConnection) {
    let database = support::TestDatabase::create().await;
    let mut connection = database.connection().await;
    sqlx::raw_sql(
        "CREATE TABLE big AS SELECT g AS n, repeat('x', 1000) AS filler \
         FROM generate_series(1, 40000) g",
    )
    .execute(&mut connection)
    .await
    .unwrap();
    (database, connection)
}

async fn postgres_set(connection: &mut PgConnection, name: &str) {
    let statement = format!("SET {name} = {TIMEOUT_MS}");
    sqlx::raw_sql(sqlx::AssertSqlSafe(statement))
        .execute(connection)
        .await
        .unwrap();
}

#[tokio::test]
async fn postgres_statement_timeout_counts_the_pause() {
    let (_database, mut connection) = postgres_with_big().await;
    postgres_set(&mut connection, "statement_timeout").await;

    let outside = pause_postgres(&mut connection).await.unwrap_err();
    assert_eq!(code(&outside), "57014");

    sqlx::raw_sql("BEGIN")
        .execute(&mut connection)
        .await
        .unwrap();
    let inside = pause_postgres(&mut connection).await.unwrap_err();
    assert_eq!(code(&inside), "57014");
    let after = sqlx::raw_sql("SELECT 1")
        .execute(&mut connection)
        .await
        .unwrap_err();
    assert_eq!(code(&after), "25P02", "the transaction is aborted");
}

#[tokio::test]
async fn postgres_transaction_timeout_counts_the_pause_and_ends_the_session() {
    let (database, mut connection) = postgres_with_big().await;
    for begin in [None, Some("BEGIN")] {
        postgres_set(&mut connection, "transaction_timeout").await;
        if let Some(begin) = begin {
            sqlx::raw_sql(begin).execute(&mut connection).await.unwrap();
        }
        assert!(pause_postgres(&mut connection).await.is_err(), "{begin:?}");
        assert!(connection.ping().await.is_err(), "the session is gone");
        connection = database.connection().await;
    }
}

#[tokio::test]
async fn postgres_idle_in_transaction_timeout_does_not_count_the_pause() {
    let (_database, mut connection) = postgres_with_big().await;
    postgres_set(&mut connection, "idle_in_transaction_session_timeout").await;

    assert_eq!(pause_postgres(&mut connection).await.unwrap(), ROWS);

    sqlx::raw_sql("BEGIN")
        .execute(&mut connection)
        .await
        .unwrap();
    assert_eq!(pause_postgres(&mut connection).await.unwrap(), ROWS);
    sqlx::raw_sql("COMMIT")
        .execute(&mut connection)
        .await
        .unwrap();
}

#[tokio::test]
async fn mysql_max_execution_time_counts_the_pause() {
    let database = mysql::TestDatabase::create().await;
    database.create_numbers(40_000).await;
    database
        .setup(&[
            "CREATE TABLE big (n INT NOT NULL PRIMARY KEY, filler VARCHAR(1000) NOT NULL)",
            "INSERT INTO big SELECT n, REPEAT('x', 1000) FROM nums",
        ])
        .await;
    let mut connection = database.connection().await;
    let set = format!("SET SESSION max_execution_time = {TIMEOUT_MS}");
    sqlx::raw_sql(sqlx::AssertSqlSafe(set))
        .execute(&mut connection)
        .await
        .unwrap();

    for begin in [None, Some("START TRANSACTION")] {
        if let Some(begin) = begin {
            sqlx::raw_sql(begin).execute(&mut connection).await.unwrap();
        }
        let failed = pause_mysql(&mut connection).await;
        let error = failed.expect_err("the statement was stopped");
        // ER_QUERY_TIMEOUT.
        assert_eq!(code(&error), "HY000", "{begin:?}: {error}");
        assert!(
            error
                .to_string()
                .contains("maximum statement execution time")
        );
    }
}
