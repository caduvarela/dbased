#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Estimates and exact counts against a real MySQL (docs/PROJECT.md 26.2).

mod support;

use dbased_commands::{ConnectionId, CountOutcome, ErrorKind, ServerKind, TabId, TlsMode};
use sqlx::Connection as _;
use support::count::{staged_changes, statement, table};
use support::mysql::{PASSWORD, TestDatabase};
use support::rig::Rig;

const TAB: TabId = TabId(1);

async fn database() -> TestDatabase {
    let database = TestDatabase::create().await;
    database.create_numbers(500).await;
    database
        .setup(&[
            "CREATE TABLE blank (id int PRIMARY KEY)",
            "CREATE VIEW some_nums AS SELECT * FROM nums",
            "ANALYZE TABLE nums, blank",
        ])
        .await;
    database
}

async fn connected(database: &TestDatabase) -> (Rig, ConnectionId) {
    let mut rig = Rig::start().await;
    let connection = rig
        .connect_server(
            ServerKind::MySql,
            database.server.port,
            "root",
            &database.name,
            PASSWORD,
            TlsMode::Require,
        )
        .await;
    (rig, connection)
}

#[tokio::test]
async fn estimates_come_with_the_table_and_counts_are_exact() {
    let database = database().await;
    let (mut rig, connection) = connected(&database).await;
    let schema = database.name.clone();

    let nums = rig.open_ok(1, connection, &schema, "nums").await;
    // @NOTE: InnoDB samples its pages, so the estimate is only near.
    let estimate = nums.info.row_estimate.expect("an estimate");
    assert!((250..=1000).contains(&estimate), "{estimate}");
    rig.preview_sql(1, staged_changes()).await;
    assert_eq!(rig.count(table(1)).await, 500);

    for (browse, name, rows) in [(2, "blank", 0), (3, "some_nums", 500)] {
        let opened = rig.open_ok(browse, connection, &schema, name).await;
        assert_eq!(opened.info.row_estimate, None, "{name}");
        assert_eq!(rig.count(table(browse)).await, rows, "{name}");
    }
    rig.close().await;
}

#[tokio::test]
async fn counts_a_statement_as_its_tab_would_read_it() {
    let database = database().await;
    let (mut rig, connection) = connected(&database).await;
    rig.open_tab(TAB, connection).await;

    let filtered = "SELECT * FROM nums WHERE n <= 40; # forty";
    assert_eq!(rig.count(statement(connection, None, filtered)).await, 40);

    let twice_named = statement(connection, None, "SELECT n, n FROM nums");
    let error = rig.count_error(twice_named).await;
    let details = error.database.expect("a server error");
    assert!(
        details.message.contains("two columns of one name"),
        "{details:?}"
    );

    rig.run(TAB, "USE information_schema").await;
    let unqualified = "SELECT * FROM ENGINES WHERE ENGINE = 'InnoDB'";
    assert_eq!(
        rig.count(statement(connection, Some(TAB), unqualified))
            .await,
        1
    );

    let writing = statement(connection, None, "UPDATE nums SET n = n");
    assert_eq!(rig.count_error(writing).await.kind, ErrorKind::Unsupported);
    rig.close().await;
}

#[tokio::test]
async fn running_counts_are_cancelled() {
    let database = database().await;
    let (mut rig, connection) = connected(&database).await;
    let slow = statement(connection, None, "SELECT * FROM nums WHERE SLEEP(1) = 0");
    assert_eq!(rig.cancelled_count(slow).await, CountOutcome::Cancelled);

    let schema = database.name.clone();
    rig.open_ok(1, connection, &schema, "nums").await;
    let mut locker = database.connection().await;
    sqlx::raw_sql("LOCK TABLES nums WRITE")
        .execute(&mut locker)
        .await
        .unwrap();
    assert_eq!(rig.cancelled_count(table(1)).await, CountOutcome::Cancelled);
    sqlx::raw_sql("UNLOCK TABLES")
        .execute(&mut locker)
        .await
        .unwrap();
    assert_eq!(rig.count(table(1)).await, 500);
    locker.close().await.unwrap();
    rig.close().await;
}
