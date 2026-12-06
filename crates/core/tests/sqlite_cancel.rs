#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Cancellation and result caps of the SQLite driver (docs/PROJECT.md 12.4, 12.13).

mod sqlite_support;

use std::time::{Duration, Instant};

use dbased_commands::Value;
use dbased_core::drivers::sqlite::SqliteDriver;
use dbased_core::{
    CancelOutcome, CloseReason, CoreError, DriverFactory, RowSink, RowSinkMessage, Session,
    SessionHealth, SessionLimits, StatementStatus, UserSql,
};
use sqlite_support::{Database, Run, count, run, run_with, succeed};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

/// Burns CPU forever without producing a row.
const ENDLESS: &str = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) \
                       SELECT max(x) FROM c";
/// Produces rows forever.
const ENDLESS_ROWS: &str = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) \
                            SELECT x FROM c";
/// Long enough for the progress handler to run many times, short enough to finish.
const BUSY_WORK: &str = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c \
                         LIMIT 100000) SELECT count(*) FROM c";
const THOUSAND_ROWS: &str = "INSERT INTO t WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL \
                             SELECT x + 1 FROM c LIMIT 1000) SELECT x FROM c";
/// The statement must be running when the cancel arrives.
const RUNNING_FOR: Duration = Duration::from_millis(100);
const CANCEL_BOUND: Duration = Duration::from_millis(100);

/// Cancels after the delay and returns when it did.
fn cancel_after(token: &CancellationToken, delay: Duration) -> JoinHandle<Instant> {
    let token = token.clone();
    tokio::spawn(async move {
        sleep(delay).await;
        let cancelled_at = Instant::now();
        token.cancel();
        cancelled_at
    })
}

async fn capped(database: &Database, limits: SessionLimits) -> Box<dyn Session> {
    let mut config = database.config();
    config.limits = limits;
    let driver = SqliteDriver::connect(config).await.unwrap();
    driver.open_session().await.unwrap()
}

fn row_limit(max_rows: u64) -> SessionLimits {
    SessionLimits {
        max_rows,
        ..SessionLimits::default()
    }
}

fn error_code(result: &Run) -> Option<&str> {
    result
        .outcome
        .server_error
        .as_ref()
        .map(|error| error.sqlstate.as_str())
}

#[tokio::test]
async fn a_cancel_stops_an_endless_statement_quickly_and_keeps_the_session() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    succeed(&mut session, "CREATE TEMP TABLE kept (a)").await;
    let token = CancellationToken::new();
    let canceller = cancel_after(&token, RUNNING_FOR);

    let result = timeout(
        Duration::from_secs(10),
        run_with(&mut session, ENDLESS, token),
    )
    .await
    .unwrap();
    let latency = canceller.await.unwrap().elapsed();

    assert_eq!(result.outcome.status, StatementStatus::Cancelled);
    assert!(latency < CANCEL_BOUND, "cancel took {latency:?}");
    assert_eq!(error_code(&result), Some("9"));
    assert!(result.outcome.partial);
    assert_eq!(result.outcome.cancel_error, None);
    assert!(!result.outcome.transaction_rolled_back);
    assert_eq!(result.outcome.session, SessionHealth::Healthy);
    assert_eq!(
        session.health_check().await.unwrap(),
        SessionHealth::Healthy
    );
    assert_eq!(count(&mut session, "kept").await, 0);
    session.close().await;
    driver.close().await;
}

#[tokio::test]
async fn a_cancel_before_the_start_runs_nothing() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    succeed(&mut session, "CREATE TABLE t (a)").await;
    let token = CancellationToken::new();
    token.cancel();

    let result = run_with(&mut session, "INSERT INTO t VALUES (1)", token).await;

    assert_eq!(result.outcome.status, StatementStatus::Cancelled);
    assert!(result.columns.is_empty());
    assert_eq!(result.outcome.server_error, None);
    assert_eq!(count(&mut session, "t").await, 0);
    session.close().await;
    driver.close().await;
}

#[tokio::test]
async fn the_cancel_handle_only_reaches_the_running_statement() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    let handle = session.cancel_handle();

    // A cancel while idle never hits the next statement.
    assert_eq!(handle.cancel().await.unwrap(), CancelOutcome::Sent);
    succeed(&mut session, BUSY_WORK).await;

    let late = handle.clone();
    let cancelling = tokio::spawn(async move {
        sleep(RUNNING_FOR).await;
        late.cancel().await
    });
    let result = run(&mut session, ENDLESS).await;
    cancelling.await.unwrap().unwrap();
    // The token was never cancelled, so the Core did not record a cancel.
    assert_eq!(result.outcome.status, StatementStatus::Failed);
    assert_eq!(error_code(&result), Some("9"));

    succeed(&mut session, BUSY_WORK).await;
    session.close().await;
    assert_eq!(handle.cancel().await.unwrap(), CancelOutcome::SessionClosed);
    driver.close().await;
}

#[tokio::test]
async fn a_row_cap_outside_a_transaction_interrupts() {
    let database = Database::create().await;
    let mut session = capped(&database, row_limit(100)).await;

    let result = timeout(Duration::from_secs(10), run(&mut session, ENDLESS_ROWS))
        .await
        .unwrap();

    assert_eq!(result.outcome.status, StatementStatus::Truncated);
    assert_eq!(result.rows.len(), 100);
    assert_eq!(result.rows[99], vec![Value::Int(100)]);
    assert_eq!(result.outcome.rows_received, 100);
    assert!(result.outcome.partial);
    assert_eq!(error_code(&result), Some("9"));
    assert_eq!(result.outcome.session, SessionHealth::Healthy);
    succeed(&mut session, "SELECT 1").await;
    session.close().await;
}

#[tokio::test]
async fn a_memory_cap_truncates() {
    let database = Database::create().await;
    let limits = SessionLimits {
        max_bytes: 10_000,
        ..SessionLimits::default()
    };
    let mut session = capped(&database, limits).await;

    let result = timeout(Duration::from_secs(10), run(&mut session, ENDLESS_ROWS))
        .await
        .unwrap();

    assert_eq!(result.outcome.status, StatementStatus::Truncated);
    assert!(!result.rows.is_empty() && result.rows.len() < 10_000);
    session.close().await;
}

#[tokio::test]
async fn a_cap_never_undoes_a_data_change_that_returns_rows() {
    let database = Database::create().await;
    let mut session = capped(&database, row_limit(10)).await;
    succeed(&mut session, "CREATE TABLE t (a)").await;

    for statement in [
        "INSERT INTO t WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c \
         LIMIT 5000) SELECT x FROM c RETURNING a",
        "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c LIMIT 5000) \
         INSERT INTO t SELECT x FROM c RETURNING a",
    ] {
        let result = run(&mut session, statement).await;
        assert_eq!(result.outcome.status, StatementStatus::Truncated);
        assert_eq!(result.rows.len(), 10);
        assert_eq!(result.outcome.server_error, None);
    }

    let total = run(&mut session, "SELECT count(*) FROM t").await;
    assert_eq!(total.rows, vec![vec![Value::Int(10_000)]]);
    session.close().await;
}

#[tokio::test]
async fn a_cap_never_undoes_an_update_or_a_delete_that_returns_rows() {
    let database = Database::create().await;
    let limits = SessionLimits {
        max_bytes: 64,
        ..SessionLimits::default()
    };
    let mut session = capped(&database, limits).await;
    succeed(&mut session, "CREATE TABLE t (a)").await;
    succeed(&mut session, THOUSAND_ROWS).await;

    let updated = run(&mut session, "UPDATE t SET a = 0 RETURNING a").await;
    assert_eq!(updated.outcome.status, StatementStatus::Truncated);
    assert_eq!(updated.outcome.server_error, None);
    let zeroed = run(&mut session, "SELECT count(*) FROM t WHERE a = 0").await;
    assert_eq!(zeroed.rows, vec![vec![Value::Int(1000)]]);

    let deleted = run(&mut session, "DELETE FROM t RETURNING a").await;
    assert_eq!(deleted.outcome.status, StatementStatus::Truncated);
    assert_eq!(count(&mut session, "t").await, 0);
    session.close().await;
}

#[tokio::test]
async fn a_gone_consumer_never_undoes_a_data_change() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    succeed(&mut session, "CREATE TABLE t (a)").await;
    let (sink, mut receiver) = RowSink::channel(1);
    let consume_a_little = async move {
        for _ in 0..3 {
            receiver.recv().await.unwrap();
        }
    };
    let insert = UserSql::new(format!("{THOUSAND_ROWS} RETURNING a"));

    let (executed, ()) = tokio::join!(
        session.execute(insert, sink, CancellationToken::new()),
        consume_a_little
    );

    let outcome = executed.unwrap();
    assert_eq!(outcome.status, StatementStatus::Cancelled);
    assert_eq!(outcome.server_error, None);
    assert_eq!(count(&mut session, "t").await, 1000);
    session.close().await;
    driver.close().await;
}

#[tokio::test]
async fn a_write_that_fails_to_commit_after_the_cap_is_reported_as_failed() {
    let database = Database::create().await;
    let mut session = capped(&database, row_limit(10)).await;
    succeed(&mut session, "CREATE TABLE parent (id INTEGER PRIMARY KEY)").await;
    succeed(
        &mut session,
        "CREATE TABLE t (a REFERENCES parent DEFERRABLE INITIALLY DEFERRED)",
    )
    .await;

    let result = run(&mut session, &format!("{THOUSAND_ROWS} RETURNING a")).await;

    assert_eq!(result.outcome.status, StatementStatus::Failed);
    assert_eq!(error_code(&result), Some("787"));
    assert_eq!(count(&mut session, "t").await, 0);
    session.close().await;
}

#[tokio::test]
async fn an_export_session_has_no_caps() {
    let database = Database::create().await;
    let mut config = database.config();
    config.limits = row_limit(10);
    let driver = SqliteDriver::connect(config).await.unwrap();
    let mut session = driver.open_export_session().await.unwrap();

    let result = succeed(
        &mut session,
        "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c LIMIT 1000) \
         SELECT x FROM c",
    )
    .await;

    assert_eq!(result.rows.len(), 1000);
    session.close().await;
    driver.close().await;
}

#[tokio::test]
async fn a_gone_consumer_stops_the_statement() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    let (sink, mut receiver) = RowSink::channel(4);
    let consume_a_little = async move {
        for _ in 0..3 {
            receiver.recv().await.unwrap();
        }
    };

    let (executed, ()) = timeout(Duration::from_secs(10), async {
        tokio::join!(
            session.execute(UserSql::new(ENDLESS_ROWS), sink, CancellationToken::new()),
            consume_a_little
        )
    })
    .await
    .unwrap();

    assert_eq!(executed.unwrap().status, StatementStatus::Cancelled);
    succeed(&mut session, "SELECT 1").await;
    session.close().await;
    driver.close().await;
}

#[tokio::test]
async fn a_cancel_is_honoured_while_the_consumer_is_stalled() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    let (sink, mut receiver) = RowSink::channel(1);
    let token = CancellationToken::new();
    cancel_after(&token, RUNNING_FOR);

    let executing = session.execute(UserSql::new(ENDLESS_ROWS), sink, token);
    let outcome = timeout(Duration::from_secs(10), executing)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(outcome.status, StatementStatus::Cancelled);
    assert!(matches!(
        receiver.recv().await,
        Some(RowSinkMessage::Columns(_))
    ));
    succeed(&mut session, "SELECT 1").await;
    session.close().await;
    driver.close().await;
}

#[tokio::test]
async fn a_dropped_execution_closes_the_session_and_stops_the_statement() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    succeed(&mut session, "BEGIN IMMEDIATE").await;
    let (sink, _receiver) = RowSink::channel(4);
    let executing = session.execute(UserSql::new(ENDLESS), sink, CancellationToken::new());
    assert!(timeout(RUNNING_FOR, executing).await.is_err());

    let (sink, _receiver) = RowSink::channel(4);
    let next = session
        .execute(UserSql::new("SELECT 1"), sink, CancellationToken::new())
        .await;

    assert!(matches!(
        next,
        Err(CoreError::SessionClosed(CloseReason::FutureDropped))
    ));
    session.close().await;
    // The write lock of the abandoned session is gone, so its thread did stop.
    let mut other = driver.open_session().await.unwrap();
    succeed(&mut other, "BEGIN IMMEDIATE").await;
    other.close().await;
    driver.close().await;
}
