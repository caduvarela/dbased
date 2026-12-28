#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! A server slow to answer a cancel: inside a transaction the session is waited for.

mod support;

use std::time::{Duration, Instant};

use dbased_core::drivers::postgres::PostgresDriver;
use dbased_core::{
    CancelPatience, CloseReason, DriverFactory, Session, SessionHealth, StatementStatus,
    TransactionControl,
};
use support::{TestDatabase, run, run_with};
use tokio_util::sync::CancellationToken;

/// Goes on for this long after it is first cancelled, however often it is cancelled again.
const STUBBORN: &str = "DO $$ DECLARE stop timestamptz; BEGIN LOOP BEGIN \
    IF stop IS NOT NULL AND clock_timestamp() > stop THEN EXIT; END IF; \
    PERFORM pg_sleep(0.1); \
    EXCEPTION WHEN query_canceled THEN \
    IF stop IS NULL THEN stop := clock_timestamp() + interval '6 seconds'; END IF; \
    END; END LOOP; END $$";

async fn session(database: &TestDatabase, patience: &CancelPatience) -> Box<dyn Session> {
    let mut config = database.config();
    config.drain_timeout = Duration::from_secs(1);
    config.health_check_timeout = Duration::from_secs(1);
    let driver = PostgresDriver::connect(config).await.expect("connects");
    let mut session = driver.open_session().await.expect("opens a session");
    session.set_cancel_patience(patience.clone());
    session
}

fn after(delay: Duration, action: impl FnOnce() + Send + 'static) {
    tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        action();
    });
}

async fn cancelled_run(session: &mut Box<dyn Session>) -> SessionHealth {
    let token = CancellationToken::new();
    let cancel = token.clone();
    after(Duration::from_secs(1), move || cancel.cancel());
    let result = run_with(session, STUBBORN, token).await;
    assert_eq!(result.outcome.status, StatementStatus::Cancelled);
    result.outcome.session
}

fn patient() -> CancelPatience {
    let patience = CancelPatience::default();
    patience.renew(Duration::from_secs(60));
    patience
}

#[tokio::test]
async fn a_transaction_is_waited_for_and_keeps_its_work() {
    let database = TestDatabase::create().await;
    let mut session = session(&database, &patient()).await;
    session.control(TransactionControl::Begin).await.unwrap();
    run(&mut session, "CREATE TEMP TABLE kept (n int)").await;
    run(&mut session, "SAVEPOINT before").await;

    let health = cancelled_run(&mut session).await;

    assert!(!matches!(health, SessionHealth::Closed(_)), "{health:?}");
    run(&mut session, "ROLLBACK TO SAVEPOINT before").await;
    let kept = run(&mut session, "SELECT count(*) FROM kept").await;
    assert_eq!(kept.outcome.status, StatementStatus::Completed);
}

#[tokio::test]
async fn outside_a_transaction_the_session_is_closed_as_before() {
    let database = TestDatabase::create().await;
    let mut session = session(&database, &patient()).await;

    let health = cancelled_run(&mut session).await;

    assert_eq!(health, SessionHealth::Closed(CloseReason::DrainTimeout));
}

#[tokio::test]
async fn giving_up_ends_the_wait_inside_a_transaction() {
    let database = TestDatabase::create().await;
    let patience = patient();
    let mut session = session(&database, &patience).await;
    session.control(TransactionControl::Begin).await.unwrap();
    after(Duration::from_secs(2), move || patience.give_up());
    let started = Instant::now();

    let health = cancelled_run(&mut session).await;

    assert_eq!(health, SessionHealth::Closed(CloseReason::DrainTimeout));
    assert!(started.elapsed() < Duration::from_secs(6));
}
