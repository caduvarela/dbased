#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! A stop the user did not ask for never cuts short a statement that may write
//! (docs/PROJECT.md 3.2.4).

mod support;

use std::time::Duration;

use dbased_commands::Value;
use dbased_core::drivers::mysql::MysqlDriver;
use dbased_core::{
    Driver, DriverFactory, RowSink, Session, SessionHealth, SessionLimits, StatementStatus, UserSql,
};
use support::mysql::TestDatabase;
use support::{run, run_with};
use tokio_util::sync::CancellationToken;

/// A write, a large result, then another write that only happens if the call runs to its end.
const PROCEDURE: &str = "CREATE PROCEDURE write_and_report() BEGIN \
                         INSERT INTO t VALUES (1); \
                         SELECT a.n, REPEAT('x', 500) FROM nums a CROSS JOIN nums b; \
                         INSERT INTO t VALUES (2); \
                         END";

async fn prepared_database() -> TestDatabase {
    let database = TestDatabase::create().await;
    database.create_numbers(500).await;
    database.setup(&["CREATE TABLE t (v INT)", PROCEDURE]).await;
    database
}

async fn open(
    database: &TestDatabase,
    limits: SessionLimits,
) -> (Box<dyn Driver>, Box<dyn Session>) {
    let mut config = database.config();
    config.limits = limits;
    let driver = MysqlDriver::connect(config).await.unwrap();
    let session = driver.open_session().await.unwrap();
    (driver, session)
}

fn row_cap() -> SessionLimits {
    SessionLimits {
        max_rows: 10,
        ..SessionLimits::default()
    }
}

/// Read through another session, so only committed rows count.
async fn written(driver: &dyn Driver) -> Vec<Vec<Value>> {
    let mut other = driver.open_session().await.unwrap();
    let result = run(&mut other, "SELECT v FROM t ORDER BY v").await;
    other.close().await;
    result.rows
}

fn both_writes() -> Vec<Vec<Value>> {
    vec![vec![Value::Int(1)], vec![Value::Int(2)]]
}

#[tokio::test]
async fn a_row_cap_lets_a_writing_procedure_finish() {
    let database = prepared_database().await;
    let (driver, mut session) = open(&database, row_cap()).await;

    let result = run(&mut session, "CALL write_and_report()").await;

    assert_eq!(written(&*driver).await, both_writes());
    assert_eq!(result.outcome.status, StatementStatus::Truncated);
    assert_eq!(result.rows.len(), 10);
    assert_eq!(result.outcome.server_error, None);
    assert_eq!(result.outcome.session, SessionHealth::Healthy);
}

#[tokio::test]
async fn a_call_that_returns_rows_is_a_single_statement() {
    let database = prepared_database().await;
    database
        .setup(&["CREATE PROCEDURE two_reports() BEGIN SELECT 1; SELECT 2; END"])
        .await;
    let (_driver, mut session) = open(&database, SessionLimits::default()).await;

    let result = run(&mut session, "CALL two_reports()").await;

    assert_eq!(result.outcome.status, StatementStatus::Completed);
    assert!(!result.outcome.extra_statements_discarded);
    assert_eq!(result.rows, vec![vec![Value::Int(1)]]);
}

#[tokio::test]
async fn a_memory_cap_lets_a_writing_procedure_finish() {
    let database = prepared_database().await;
    let limits = SessionLimits {
        max_bytes: 4096,
        ..SessionLimits::default()
    };
    let (driver, mut session) = open(&database, limits).await;

    let result = run(&mut session, "CALL write_and_report()").await;

    assert_eq!(written(&*driver).await, both_writes());
    assert_eq!(result.outcome.status, StatementStatus::Truncated);
}

#[tokio::test]
async fn a_dropped_receiver_lets_a_writing_procedure_finish() {
    let database = prepared_database().await;
    let (driver, mut session) = open(&database, SessionLimits::default()).await;
    let (sink, mut receiver) = RowSink::channel(1);
    let consume_a_little = async move {
        for _ in 0..3 {
            receiver.recv().await.unwrap();
        }
    };

    let executing = session.execute(
        UserSql::new("CALL write_and_report()"),
        sink,
        CancellationToken::new(),
    );
    let (executed, ()) = tokio::join!(executing, consume_a_little);

    let outcome = executed.unwrap();
    assert_eq!(written(&*driver).await, both_writes());
    assert_eq!(outcome.status, StatementStatus::Cancelled);
    assert_eq!(outcome.server_error, None);
    assert_eq!(outcome.session, SessionHealth::Healthy);
}

#[tokio::test]
async fn an_explicit_cancel_still_stops_a_capped_procedure() {
    let database = prepared_database().await;
    // @NOTE: a killed `SLEEP` reports success and the procedure goes on, so the slow step is a
    // join that fails when killed.
    database
        .setup(&["CREATE PROCEDURE slow_report() BEGIN \
                  SELECT n FROM nums; \
                  SELECT SUM(a.n * b.n % 7 + c.n * d.n % 11) INTO @total \
                  FROM nums a, nums b, nums c, nums d; \
                  INSERT INTO t VALUES (2); END"])
        .await;
    let (driver, mut session) = open(&database, row_cap()).await;
    let token = CancellationToken::new();
    let canceller = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(700)).await;
        canceller.cancel();
    });
    let started = std::time::Instant::now();

    let result = run_with(&mut session, "CALL slow_report()", token).await;

    assert!(started.elapsed() < Duration::from_secs(15));
    assert_eq!(result.outcome.status, StatementStatus::Cancelled);
    assert!(written(&*driver).await.is_empty());
}
