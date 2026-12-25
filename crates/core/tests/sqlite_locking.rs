#![allow(clippy::unwrap_used)]

//! Lock waits between connections on one file (docs/PROJECT.md 12.6, 12.13).

mod support;

use std::time::{Duration, Instant};

use dbased_core::drivers::sqlite::{SqliteConfig, SqliteDriver};
use dbased_core::{
    CloseReason, CoreError, Driver, DriverFactory, RowSink, Session, SessionHealth,
    StatementStatus, UserSql,
};
use support::sqlite::{Database, count, run, run_with, succeed};
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

const BUSY_TIMEOUT: Duration = Duration::from_millis(400);

struct Contended {
    database: Database,
    driver: Box<dyn Driver>,
    holder: Box<dyn Session>,
    waiter: Box<dyn Session>,
}

/// Two sessions on one file with a table `t`, with a short busy timeout.
async fn contended(adjust: impl FnOnce(&mut SqliteConfig)) -> Contended {
    let database = Database::create().await;
    let mut config = database.config();
    config.busy_timeout = BUSY_TIMEOUT;
    adjust(&mut config);
    let driver = SqliteDriver::connect(config).await.unwrap();
    let mut holder = driver.open_session().await.unwrap();
    succeed(&mut holder, "CREATE TABLE t (a)").await;
    let waiter = driver.open_session().await.unwrap();
    Contended {
        database,
        driver,
        holder,
        waiter,
    }
}

impl Contended {
    async fn close(self) {
        self.holder.close().await;
        self.waiter.close().await;
        self.driver.close().await;
        drop(self.database);
    }
}

#[tokio::test]
async fn a_held_write_lock_ends_in_busy_after_the_timeout() {
    let mut files = contended(|_| {}).await;
    succeed(&mut files.holder, "BEGIN IMMEDIATE").await;
    let started = Instant::now();

    let result = run(&mut files.waiter, "INSERT INTO t VALUES (1)").await;
    let waited = started.elapsed();

    assert_eq!(result.outcome.status, StatementStatus::Failed);
    let error = result.outcome.server_error.clone().unwrap();
    assert_eq!(error.sqlstate, "5", "{error:?}");
    assert!(error.hint.unwrap().contains("holds a lock"));
    assert!(waited >= BUSY_TIMEOUT.mul_f32(0.8), "waited {waited:?}");
    assert_eq!(result.outcome.session, SessionHealth::Healthy);

    // @NOTE: nothing is retried behind the user's back.
    succeed(&mut files.holder, "COMMIT").await;
    assert_eq!(count(&mut files.waiter, "t").await, 0);
    succeed(&mut files.waiter, "INSERT INTO t VALUES (1)").await;
    files.close().await;
}

#[tokio::test]
async fn a_busy_statement_keeps_the_transaction_open() {
    let mut files = contended(|_| {}).await;
    // @NOTE: a reader holds its shared lock, so the writer cannot commit.
    succeed(&mut files.holder, "BEGIN").await;
    count(&mut files.holder, "t").await;
    succeed(&mut files.waiter, "BEGIN IMMEDIATE").await;
    succeed(&mut files.waiter, "INSERT INTO t VALUES (1)").await;

    let commit = run(&mut files.waiter, "COMMIT").await;

    assert_eq!(commit.outcome.status, StatementStatus::Failed);
    assert_eq!(commit.outcome.server_error.clone().unwrap().sqlstate, "5");
    assert!(!commit.outcome.transaction_rolled_back);
    succeed(&mut files.holder, "COMMIT").await;
    succeed(&mut files.waiter, "COMMIT").await;
    assert_eq!(count(&mut files.holder, "t").await, 1);
    files.close().await;
}

#[tokio::test]
async fn a_lock_wait_is_cancelled_when_the_busy_timeout_ends_it() {
    let mut files = contended(|_| {}).await;
    succeed(&mut files.holder, "BEGIN IMMEDIATE").await;
    let token = CancellationToken::new();
    let canceller = token.clone();
    tokio::spawn(async move {
        sleep(Duration::from_millis(50)).await;
        canceller.cancel();
    });
    let started = Instant::now();

    let result = run_with(&mut files.waiter, "INSERT INTO t VALUES (1)", token).await;

    // @NOTE: the wait runs no instructions, so the interrupt cannot cut it short (12.4).
    assert!(started.elapsed() >= BUSY_TIMEOUT.mul_f32(0.8));
    assert_eq!(result.outcome.status, StatementStatus::Cancelled);
    assert_eq!(result.outcome.session, SessionHealth::Healthy);
    succeed(&mut files.holder, "ROLLBACK").await;
    assert_eq!(count(&mut files.waiter, "t").await, 0);
    files.close().await;
}

#[tokio::test]
async fn a_wait_longer_than_the_drain_timeout_closes_the_session() {
    let busy_timeout = Duration::from_secs(3);
    let mut files = contended(|config| {
        config.busy_timeout = busy_timeout;
        config.drain_timeout = Duration::from_millis(200);
    })
    .await;
    succeed(&mut files.holder, "BEGIN IMMEDIATE").await;
    let token = CancellationToken::new();
    let canceller = token.clone();
    tokio::spawn(async move {
        sleep(Duration::from_millis(50)).await;
        canceller.cancel();
    });
    let started = Instant::now();

    let result = run_with(&mut files.waiter, "INSERT INTO t VALUES (1)", token).await;

    assert!(started.elapsed() < busy_timeout);
    assert_eq!(result.outcome.status, StatementStatus::Cancelled);
    assert_eq!(
        result.outcome.session,
        SessionHealth::Closed(CloseReason::DrainTimeout)
    );
    let (sink, _receiver) = RowSink::channel(4);
    let next = files
        .waiter
        .execute(UserSql::new("SELECT 1"), sink, CancellationToken::new())
        .await;
    assert!(matches!(
        next,
        Err(CoreError::SessionClosed(CloseReason::DrainTimeout))
    ));
    succeed(&mut files.holder, "ROLLBACK").await;
    files.close().await;
}

#[tokio::test]
async fn a_short_write_still_happens_if_the_lock_frees_after_its_cancel() {
    let mut files = contended(|config| config.busy_timeout = Duration::from_secs(3)).await;
    succeed(&mut files.holder, "BEGIN IMMEDIATE").await;
    let token = CancellationToken::new();
    let canceller = token.clone();
    let holder = &mut files.holder;
    let release_after_cancel = async {
        sleep(Duration::from_millis(50)).await;
        canceller.cancel();
        sleep(Duration::from_millis(100)).await;
        succeed(holder, "COMMIT").await;
    };

    let (result, ()) = tokio::join!(
        run_with(&mut files.waiter, "INSERT INTO t VALUES (1)", token),
        release_after_cancel
    );

    // @NOTE: too short to reach the progress handler: DBased records the cancel and, with no error
    // from SQLite, says that the statement may have taken effect (3.2 rule 5).
    assert_eq!(result.outcome.status, StatementStatus::Cancelled);
    assert_eq!(result.outcome.server_error, None);
    assert_eq!(result.outcome.rows_affected, Some(1));
    assert_eq!(count(&mut files.waiter, "t").await, 1);
    files.close().await;
}

#[tokio::test]
async fn connecting_to_a_locked_file_fails_with_the_reason() {
    let mut files = contended(|_| {}).await;
    succeed(&mut files.holder, "BEGIN EXCLUSIVE").await;
    let mut config = files.database.config();
    config.busy_timeout = BUSY_TIMEOUT;

    let Err(error) = SqliteDriver::connect(config).await else {
        panic!("the file is locked");
    };

    assert!(matches!(error, CoreError::Connection(_)), "{error:?}");
    assert!(error.to_string().contains("holds a lock"), "{error}");
    files.close().await;
}
