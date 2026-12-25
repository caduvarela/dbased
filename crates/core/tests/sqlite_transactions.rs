#![allow(clippy::unwrap_used)]

//! Transaction state and implicit rollback of the SQLite driver (docs/PROJECT.md 12.5, 12.13).

mod support;

use std::time::Duration;

use dbased_commands::Value;
use dbased_core::drivers::sqlite::SqliteDriver;
use dbased_core::{
    DriverFactory, RowSink, Session, SessionHealth, SessionLimits, StatementStatus, UserSql,
};
use support::sqlite::{Database, Run, count, run, run_with, succeed};
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

const ENDLESS_ROWS: &str = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) \
                            SELECT x FROM c";
const ENDLESS_INSERT: &str = "INSERT INTO t WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL \
                              SELECT x + 1 FROM c) SELECT x FROM c";
const MANY_ROWS: &str = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c \
                         LIMIT 20000) SELECT x FROM c";
const RUNNING_FOR: Duration = Duration::from_millis(100);

/// A session with a table `t` and a cap of ten rows.
async fn session() -> (Database, Box<dyn Session>) {
    let database = Database::create().await;
    let mut config = database.config();
    config.limits = SessionLimits {
        max_rows: 10,
        ..SessionLimits::default()
    };
    let driver = SqliteDriver::connect(config).await.unwrap();
    let mut session = driver.open_session().await.unwrap();
    succeed(&mut session, "CREATE TABLE t (a UNIQUE)").await;
    (database, session)
}

async fn cancelled_while_running(session: &mut Box<dyn Session>, sql: &str) -> Run {
    let token = CancellationToken::new();
    let canceller = token.clone();
    tokio::spawn(async move {
        sleep(RUNNING_FOR).await;
        canceller.cancel();
    });
    let result = timeout(Duration::from_secs(20), run_with(session, sql, token))
        .await
        .unwrap();
    assert_eq!(result.outcome.status, StatementStatus::Cancelled);
    result
}

fn health(inside: bool) -> SessionHealth {
    if inside {
        SessionHealth::InTransaction
    } else {
        SessionHealth::Healthy
    }
}

/// Whether the session believes it is inside a transaction, seen from what a cap does: it drains
/// inside one (no error) and interrupts outside one.
async fn believes_in_transaction(session: &mut Box<dyn Session>) -> bool {
    let result = run(session, MANY_ROWS).await;
    assert_eq!(result.outcome.status, StatementStatus::Truncated);
    assert_eq!(result.rows.len(), 10);
    result.outcome.server_error.is_none()
}

#[tokio::test]
async fn the_state_follows_transaction_statements_and_failures() {
    let (_database, mut session) = session().await;

    for (sql, status, inside) in [
        ("SELECT 1", StatementStatus::Completed, false),
        ("BEGIN", StatementStatus::Completed, true),
        ("INSERT INTO t VALUES (1)", StatementStatus::Completed, true),
        ("INSERT INTO t VALUES (1)", StatementStatus::Failed, true),
        ("COMMIT", StatementStatus::Completed, false),
        ("SAVEPOINT s", StatementStatus::Completed, true),
        ("RELEASE s", StatementStatus::Completed, false),
        ("BEGIN", StatementStatus::Completed, true),
        ("SAVEPOINT s", StatementStatus::Completed, true),
        ("ROLLBACK TO s", StatementStatus::Completed, true),
        ("RELEASE s", StatementStatus::Completed, true),
        ("END TRANSACTION", StatementStatus::Completed, false),
        ("-- go\nbegin", StatementStatus::Completed, true),
        ("rollback", StatementStatus::Completed, false),
        ("ROLLBACK", StatementStatus::Failed, false),
    ] {
        let result = run(&mut session, sql).await;
        assert_eq!(result.outcome.status, status, "{sql}");
        assert!(!result.outcome.transaction_rolled_back, "{sql}");
        assert_eq!(result.outcome.session, health(inside), "{sql}");
        assert_eq!(believes_in_transaction(&mut session).await, inside, "{sql}");
    }
    session.close().await;
}

#[tokio::test]
async fn a_row_cap_inside_a_transaction_drains_and_keeps_it() {
    let (_database, mut session) = session().await;
    succeed(&mut session, "BEGIN").await;
    succeed(&mut session, "INSERT INTO t VALUES (1)").await;

    let result = run(&mut session, MANY_ROWS).await;

    assert_eq!(result.outcome.status, StatementStatus::Truncated);
    assert_eq!(result.rows.len(), 10);
    assert_eq!(result.outcome.server_error, None);
    assert!(!result.outcome.transaction_rolled_back);
    assert_eq!(count(&mut session, "t").await, 1);
    succeed(&mut session, "ROLLBACK").await;
    assert_eq!(count(&mut session, "t").await, 0);
    session.close().await;
}

#[tokio::test]
async fn a_user_cancel_ends_a_drain_inside_a_transaction() {
    let (_database, mut session) = session().await;
    succeed(&mut session, "BEGIN").await;
    succeed(&mut session, "INSERT INTO t VALUES (1)").await;

    // @NOTE: the cap is hit at once and the endless rest is discarded until the user cancels.
    let result = cancelled_while_running(&mut session, ENDLESS_ROWS).await;

    // @NOTE: interrupting a read leaves the transaction alone.
    assert_eq!(result.outcome.session, SessionHealth::InTransaction);
    assert!(!result.outcome.transaction_rolled_back);
    succeed(&mut session, "COMMIT").await;
    assert_eq!(count(&mut session, "t").await, 1);
    session.close().await;
}

#[tokio::test]
async fn a_cancelled_write_inside_a_transaction_reports_the_rollback() {
    let (_database, mut session) = session().await;
    succeed(&mut session, "BEGIN").await;
    succeed(&mut session, "INSERT INTO t VALUES (-1)").await;

    let result = cancelled_while_running(&mut session, ENDLESS_INSERT).await;

    assert!(result.outcome.transaction_rolled_back);
    assert_eq!(result.outcome.session, SessionHealth::Healthy);
    assert_eq!(result.outcome.rows_affected, None);
    assert_eq!(count(&mut session, "t").await, 0);
    assert!(!believes_in_transaction(&mut session).await);
    succeed(&mut session, "BEGIN").await;
    session.close().await;
}

#[tokio::test]
async fn a_cancelled_write_outside_a_transaction_reports_no_rollback() {
    let (_database, mut session) = session().await;

    let result = cancelled_while_running(&mut session, ENDLESS_INSERT).await;

    assert!(!result.outcome.transaction_rolled_back);
    assert_eq!(result.outcome.session, SessionHealth::Healthy);
    assert_eq!(count(&mut session, "t").await, 0);
    session.close().await;
}

#[tokio::test]
async fn a_failure_that_rolls_back_the_transaction_is_reported() {
    let (_database, mut session) = session().await;
    succeed(&mut session, "INSERT INTO t VALUES (1)").await;
    succeed(&mut session, "BEGIN").await;
    succeed(&mut session, "INSERT INTO t VALUES (2)").await;

    let result = run(&mut session, "INSERT OR ROLLBACK INTO t VALUES (1)").await;

    assert_eq!(result.outcome.status, StatementStatus::Failed);
    assert!(result.outcome.transaction_rolled_back);
    assert_eq!(count(&mut session, "t").await, 1);
    session.close().await;
}

#[tokio::test]
async fn a_gone_consumer_inside_a_transaction_discards_the_rest() {
    let (_database, mut session) = session().await;
    succeed(&mut session, "BEGIN").await;
    let (sink, receiver) = RowSink::channel(4);
    drop(receiver);

    // @NOTE: the consumer is gone before the headers, so the statement never starts.
    let outcome = session
        .execute(UserSql::new(MANY_ROWS), sink, CancellationToken::new())
        .await
        .unwrap();

    assert_eq!(outcome.status, StatementStatus::Cancelled);
    assert!(!outcome.transaction_rolled_back);
    assert!(believes_in_transaction(&mut session).await);
    session.close().await;
}

#[tokio::test]
async fn the_state_probe_leaves_the_change_counters_alone() {
    let (_database, mut session) = session().await;
    succeed(&mut session, "INSERT INTO t VALUES (7), (8), (9)").await;
    // @NOTE: a failure and a transaction statement both make the driver probe.
    run(&mut session, "SELECT * FROM nowhere").await;
    succeed(&mut session, "SAVEPOINT s").await;
    succeed(&mut session, "RELEASE s").await;

    let counters = succeed(
        &mut session,
        "SELECT last_insert_rowid(), changes(), total_changes()",
    )
    .await;

    assert_eq!(
        counters.rows,
        vec![vec![Value::Int(3), Value::Int(3), Value::Int(3)]]
    );
    session.close().await;
}
