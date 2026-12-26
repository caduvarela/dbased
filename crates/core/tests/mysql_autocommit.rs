#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

//! A server that starts sessions with `autocommit = 0` (docs/PROJECT.md 3.2.4).
// @NOTE: alone in its file because the setting is global to the server of the test binary.

mod support;

use dbased_core::drivers::mysql::MysqlDriver;
use dbased_core::{DriverFactory as _, SessionHealth};
use support::{mysql, run};

#[tokio::test]
async fn a_write_under_autocommit_off_is_an_open_transaction_from_the_start() {
    let database = mysql::TestDatabase::create_without_tls().await;
    database
        .setup(&["CREATE TABLE kept (id INT) ENGINE=InnoDB"])
        .await;
    database.setup(&["SET GLOBAL autocommit = 0"]).await;
    let driver = MysqlDriver::connect(database.config()).await.unwrap();
    let mut session = driver.open_session().await.unwrap();

    let inserted = run(&mut session, "INSERT INTO kept VALUES (1)").await;
    let committed = run(&mut session, "COMMIT").await;

    assert_eq!(inserted.outcome.session, SessionHealth::InTransaction);
    assert_eq!(committed.outcome.session, SessionHealth::Healthy);
    session.close().await;
}
