#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

//! A deadlock rolls the victim's whole transaction back, and it says so (docs/PROJECT.md 12.5).

mod support;

use dbased_core::drivers::mysql::MysqlDriver;
use dbased_core::{DriverFactory as _, SessionHealth};
use support::{mysql, run};

#[tokio::test]
async fn the_deadlock_victim_reports_its_transaction_as_rolled_back() {
    let database = mysql::TestDatabase::create_without_tls().await;
    database
        .setup(&[
            "CREATE TABLE t (id INT PRIMARY KEY, n INT) ENGINE=InnoDB",
            "INSERT INTO t VALUES (1, 0), (2, 0)",
        ])
        .await;
    let driver = MysqlDriver::connect(database.config()).await.unwrap();
    let mut first = driver.open_session().await.unwrap();
    let mut second = driver.open_session().await.unwrap();
    run(&mut first, "BEGIN").await;
    run(&mut second, "BEGIN").await;
    run(&mut first, "UPDATE t SET n = 1 WHERE id = 1").await;
    run(&mut second, "UPDATE t SET n = 2 WHERE id = 2").await;

    let (one, other) = tokio::join!(
        run(&mut first, "UPDATE t SET n = 1 WHERE id = 2"),
        run(&mut second, "UPDATE t SET n = 2 WHERE id = 1"),
    );
    let (victim, survivor) = if one.outcome.server_error.is_some() {
        (one.outcome, other.outcome)
    } else {
        (other.outcome, one.outcome)
    };

    assert!(victim.transaction_rolled_back, "{victim:?}");
    assert_eq!(victim.session, SessionHealth::Healthy);
    assert!(!survivor.transaction_rolled_back, "{survivor:?}");
    assert_eq!(survivor.session, SessionHealth::InTransaction);
    first.close().await;
    second.close().await;
}
