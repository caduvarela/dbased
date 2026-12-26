#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

//! A failed Postgres transaction is reported as one, and so is the rollback that its `COMMIT`
//! turns into (docs/PROJECT.md 3.2.4).

mod support;

use dbased_core::drivers::postgres::PostgresDriver;
use dbased_core::{DriverFactory as _, Session, SessionHealth, StatementStatus};
use support::{TestDatabase, run};

/// The database travels along: its container goes when the last one is dropped.
async fn session() -> (TestDatabase, Box<dyn Session>) {
    let database = TestDatabase::create().await;
    let driver = PostgresDriver::connect(database.config()).await.unwrap();
    let mut session = driver.open_session().await.unwrap();
    run(&mut session, "CREATE TABLE kept (id int PRIMARY KEY)").await;
    (database, session)
}

async fn health_after(session: &mut Box<dyn Session>, sql: &str) -> SessionHealth {
    run(session, sql).await.outcome.session
}

#[tokio::test]
async fn an_error_inside_a_transaction_aborts_it_and_commit_says_it_rolled_back() {
    for commit in ["COMMIT", "end transaction"] {
        let (_database, mut session) = session().await;
        run(&mut session, "BEGIN").await;
        run(&mut session, "INSERT INTO kept VALUES (1)").await;

        let failed = health_after(&mut session, "INSERT INTO kept VALUES (1)").await;
        let ignored = health_after(&mut session, "SELECT 1").await;
        let committed = run(&mut session, commit).await.outcome;

        assert_eq!(failed, SessionHealth::TransactionAborted, "{commit}");
        assert_eq!(ignored, SessionHealth::TransactionAborted, "{commit}");
        assert_eq!(committed.status, StatementStatus::Completed, "{commit}");
        assert!(committed.transaction_rolled_back, "{commit}");
        assert_eq!(committed.session, SessionHealth::Healthy, "{commit}");
        session.close().await;
    }
}

#[tokio::test]
async fn rolling_back_to_a_savepoint_recovers_the_transaction() {
    let (_database, mut session) = session().await;
    run(&mut session, "BEGIN").await;
    run(&mut session, "SAVEPOINT before").await;

    let failed = health_after(&mut session, "SELECT 1 / 0").await;
    let recovered = health_after(&mut session, "ROLLBACK TO SAVEPOINT before").await;
    let committed = run(&mut session, "COMMIT").await.outcome;

    assert_eq!(failed, SessionHealth::TransactionAborted);
    assert_eq!(recovered, SessionHealth::InTransaction);
    assert!(!committed.transaction_rolled_back);
    session.close().await;
}

#[tokio::test]
async fn an_asked_for_rollback_and_a_failure_outside_a_transaction_are_not_flagged() {
    let (_database, mut session) = session().await;

    let autocommit = health_after(&mut session, "SELECT 1 / 0").await;
    run(&mut session, "BEGIN").await;
    run(&mut session, "SELECT 1 / 0").await;
    let rolled_back = run(&mut session, "ROLLBACK").await.outcome;

    assert_eq!(autocommit, SessionHealth::Healthy);
    assert!(!rolled_back.transaction_rolled_back);
    assert_eq!(rolled_back.session, SessionHealth::Healthy);
    session.close().await;
}
