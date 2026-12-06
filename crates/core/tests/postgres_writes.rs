#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! A stop the user did not ask for never undoes a statement that may write
//! (docs/PROJECT.md 3.2.4).

mod support;

use std::time::Duration;

use dbased_commands::Value;
use dbased_core::drivers::postgres::PostgresDriver;
use dbased_core::{
    Driver, DriverFactory, RowSink, Session, SessionHealth, SessionLimits, StatementOutcome,
    StatementStatus, UserSql,
};
use support::{TestDatabase, run, run_with};
use tokio_util::sync::CancellationToken;

const ROWS: i64 = 100_000;
const CAP: u64 = 10;
// @NOTE: wide rows keep the server busy sending, so a cancel reliably lands mid-statement.
const FILL: &str = "INSERT INTO t SELECT g, repeat('x', 500) FROM generate_series(1, 100000) g";

async fn open(
    database: &TestDatabase,
    limits: SessionLimits,
) -> (Box<dyn Driver>, Box<dyn Session>) {
    let mut config = database.config();
    config.limits = limits;
    let driver = PostgresDriver::connect(config).await.unwrap();
    let mut session = driver.open_session().await.unwrap();
    run(&mut session, "CREATE TABLE t (v int, pad text)").await;
    (driver, session)
}

fn row_cap() -> SessionLimits {
    SessionLimits {
        max_rows: CAP,
        ..SessionLimits::default()
    }
}

/// Read through another session, so only committed rows count.
async fn committed(driver: &dyn Driver, query: &str) -> i64 {
    let mut other = driver.open_session().await.unwrap();
    let result = run(&mut other, query).await;
    other.close().await;
    let Value::Int(count) = result.rows[0][0] else {
        panic!("count(*) is an integer");
    };
    count
}

fn assert_truncated_and_finished(outcome: &StatementOutcome) {
    assert_eq!(outcome.status, StatementStatus::Truncated, "{outcome:?}");
    assert_eq!(outcome.server_error, None, "{outcome:?}");
    assert_eq!(outcome.session, SessionHealth::Healthy);
}

#[tokio::test]
async fn a_row_cap_keeps_every_row_of_an_insert_returning() {
    let database = TestDatabase::create().await;
    let (driver, mut session) = open(&database, row_cap()).await;

    let result = run(&mut session, &format!("{FILL} RETURNING *")).await;

    assert_eq!(committed(&*driver, "SELECT count(*) FROM t").await, ROWS);
    assert_eq!(result.rows.len(), CAP as usize);
    assert_truncated_and_finished(&result.outcome);
}

#[tokio::test]
async fn a_row_cap_keeps_every_change_of_an_update_and_a_delete_returning() {
    let database = TestDatabase::create().await;
    let (driver, mut session) = open(&database, row_cap()).await;
    run(&mut session, FILL).await;

    let updated = run(&mut session, "UPDATE t SET v = 0 RETURNING *").await;
    let zeroed = committed(&*driver, "SELECT count(*) FROM t WHERE v = 0").await;
    assert_eq!(zeroed, ROWS);
    assert_truncated_and_finished(&updated.outcome);

    let deleted = run(&mut session, "DELETE FROM t RETURNING *").await;
    assert_eq!(committed(&*driver, "SELECT count(*) FROM t").await, 0);
    assert_truncated_and_finished(&deleted.outcome);
}

#[tokio::test]
async fn a_row_cap_keeps_the_insert_of_a_data_modifying_cte() {
    let database = TestDatabase::create().await;
    let (driver, mut session) = open(&database, row_cap()).await;

    let result = run(
        &mut session,
        &format!("WITH x AS ({FILL} RETURNING *) SELECT * FROM x"),
    )
    .await;

    assert_eq!(committed(&*driver, "SELECT count(*) FROM t").await, ROWS);
    assert_truncated_and_finished(&result.outcome);
}

#[tokio::test]
async fn a_memory_cap_keeps_every_row_of_an_insert_returning() {
    let database = TestDatabase::create().await;
    let limits = SessionLimits {
        max_bytes: 4096,
        ..SessionLimits::default()
    };
    let (driver, mut session) = open(&database, limits).await;

    let result = run(&mut session, &format!("{FILL} RETURNING *")).await;

    assert_eq!(committed(&*driver, "SELECT count(*) FROM t").await, ROWS);
    assert_truncated_and_finished(&result.outcome);
}

#[tokio::test]
async fn a_dropped_receiver_keeps_every_row_of_a_writing_statement() {
    let database = TestDatabase::create().await;
    let (driver, mut session) = open(&database, SessionLimits::default()).await;

    for statement in [
        format!("{FILL} RETURNING *"),
        format!("WITH x AS ({FILL} RETURNING *) SELECT * FROM x"),
    ] {
        run(&mut session, "TRUNCATE t").await;
        let (sink, mut receiver) = RowSink::channel(1);
        let consume_a_little = async move {
            for _ in 0..3 {
                receiver.recv().await.unwrap();
            }
        };
        let executing = session.execute(UserSql::new(&statement), sink, CancellationToken::new());
        let (executed, ()) = tokio::join!(executing, consume_a_little);

        let outcome = executed.unwrap();
        assert_eq!(committed(&*driver, "SELECT count(*) FROM t").await, ROWS);
        assert_eq!(outcome.status, StatementStatus::Cancelled);
        assert_eq!(outcome.server_error, None);
        assert_eq!(outcome.session, SessionHealth::Healthy);
    }
}

#[tokio::test]
async fn a_write_that_fails_after_the_cap_is_reported_as_failed() {
    let database = TestDatabase::create().await;
    let (driver, mut session) = open(&database, row_cap()).await;

    let result = run(
        &mut session,
        "INSERT INTO t SELECT 1 / (g - 50000), '' FROM generate_series(1, 100000) g RETURNING *",
    )
    .await;

    assert_eq!(result.outcome.status, StatementStatus::Failed);
    assert_eq!(result.outcome.server_error.unwrap().sqlstate, "22012");
    assert_eq!(committed(&*driver, "SELECT count(*) FROM t").await, 0);
}

#[tokio::test]
async fn an_explicit_cancel_still_stops_a_capped_write() {
    let database = TestDatabase::create().await;
    let (driver, mut session) = open(&database, row_cap()).await;
    let token = CancellationToken::new();
    let canceller = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        canceller.cancel();
    });

    let result = run_with(
        &mut session,
        "INSERT INTO t SELECT g, pg_sleep(0.001)::text FROM generate_series(1, 100000) g \
         RETURNING *",
        token,
    )
    .await;

    assert_eq!(result.outcome.status, StatementStatus::Cancelled);
    assert_eq!(committed(&*driver, "SELECT count(*) FROM t").await, 0);
}

// @NOTE: deferred checks run at commit, after the last row was sent, and do look at a pending
// cancel.
#[tokio::test]
async fn a_row_cap_keeps_a_returning_insert_with_a_deferred_foreign_key() {
    let database = TestDatabase::create().await;
    let (driver, mut session) = open(&database, row_cap()).await;
    run(&mut session, "CREATE TABLE parent (id int PRIMARY KEY)").await;
    run(
        &mut session,
        "INSERT INTO parent SELECT generate_series(1, 100000)",
    )
    .await;
    run(
        &mut session,
        "CREATE TABLE child (id int REFERENCES parent DEFERRABLE INITIALLY DEFERRED, pad text)",
    )
    .await;

    let result = run(
        &mut session,
        "INSERT INTO child SELECT g, repeat('x', 500) FROM generate_series(1, 100000) g \
         RETURNING *",
    )
    .await;

    assert_eq!(
        committed(&*driver, "SELECT count(*) FROM child").await,
        ROWS
    );
    assert_truncated_and_finished(&result.outcome);
}

#[tokio::test]
async fn a_deferred_check_that_fails_after_the_cap_is_reported_as_failed() {
    let database = TestDatabase::create().await;
    let (driver, mut session) = open(&database, row_cap()).await;
    run(&mut session, "CREATE TABLE parent (id int PRIMARY KEY)").await;
    run(
        &mut session,
        "CREATE TABLE child (id int REFERENCES parent DEFERRABLE INITIALLY DEFERRED)",
    )
    .await;

    let result = run(
        &mut session,
        "INSERT INTO child SELECT generate_series(1, 1000) RETURNING *",
    )
    .await;

    assert_eq!(result.outcome.status, StatementStatus::Failed);
    assert_eq!(result.outcome.server_error.unwrap().sqlstate, "23503");
    assert_eq!(committed(&*driver, "SELECT count(*) FROM child").await, 0);
}

// @NOTE: pins the documented limit (3.2.4): the text of a `SELECT` cannot tell that a function
// writes, so a cap cancels it and the server rolls its writes back.
#[tokio::test]
async fn a_row_cap_still_cancels_a_select_that_writes_through_a_function() {
    let database = TestDatabase::create().await;
    let (driver, mut session) = open(&database, row_cap()).await;
    run(
        &mut session,
        "CREATE FUNCTION add_row(n int) RETURNS text LANGUAGE sql AS \
         'INSERT INTO t VALUES (n, repeat(''x'', 500)) RETURNING pad'",
    )
    .await;

    let result = run(
        &mut session,
        "SELECT add_row(g) FROM generate_series(1, 100000) g",
    )
    .await;

    assert_eq!(result.outcome.status, StatementStatus::Truncated);
    assert_eq!(result.outcome.server_error.unwrap().sqlstate, "57014");
    assert_eq!(committed(&*driver, "SELECT count(*) FROM t").await, 0);
}
