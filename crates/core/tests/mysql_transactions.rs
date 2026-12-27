#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Transaction modes against a real MySQL (docs/PROJECT.md Part 27).

mod support;

use dbased_commands::{ErrorKind, ServerKind, TransactionMode};
use sqlx::MySqlConnection;
use support::mysql::{PASSWORD, TestDatabase};
use support::portions::{Tab, server_settings};
use support::transactions::{
    allow, cancel_while_running, commit, done, execute, lost, refused, roll_back, said,
};

async fn open(mode: TransactionMode) -> (TestDatabase, Tab, MySqlConnection) {
    let database = TestDatabase::create().await;
    database
        .setup(&["CREATE TABLE kept (n int PRIMARY KEY)"])
        .await;
    let watcher = database.connection().await;
    let port = database.server.port;
    let mut settings = server_settings(ServerKind::MySql, port, "root", &database.name);
    settings.transaction_mode = mode;
    let tab = Tab::open(settings, Some(PASSWORD), 120).await;
    (database, tab, watcher)
}

/// What another session sees.
async fn rows(watcher: &mut MySqlConnection) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM kept")
        .fetch_one(watcher)
        .await
        .unwrap()
}

async fn log_statements(watcher: &mut MySqlConnection) {
    for set in [
        "SET GLOBAL log_output = 'TABLE'",
        "SET GLOBAL general_log = 'ON'",
    ] {
        sqlx::raw_sql(set).execute(&mut *watcher).await.unwrap();
    }
}

/// What the server received from one connection.
async fn received(watcher: &mut MySqlConnection, connection: i64) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT CONVERT(argument USING utf8mb4) FROM mysql.general_log \
         WHERE thread_id = ? AND command_type = 'Query' ORDER BY event_time",
    )
    .bind(connection)
    .fetch_all(watcher)
    .await
    .unwrap()
}

fn controls(statements: &[String]) -> Vec<&str> {
    statements
        .iter()
        .map(String::as_str)
        .filter(|sql| {
            ["START TRANSACTION", "COMMIT", "ROLLBACK"]
                .iter()
                .any(|control| sql.starts_with(control))
        })
        .collect()
}

#[tokio::test]
async fn off_sends_no_transaction_statement() {
    let (_database, mut tab, mut watcher) = open(TransactionMode::Off).await;
    log_statements(&mut watcher).await;
    let connection = tab.value("SELECT CONNECTION_ID()").await;
    let before = received(&mut watcher, connection).await.len();

    let events = execute(&mut tab, "INSERT INTO kept VALUES (1); SELECT n FROM kept").await;

    assert!(done(&events));
    assert_eq!(said(&events), None);
    assert_eq!(rows(&mut watcher).await, 1);
    let sent = received(&mut watcher, connection).await.split_off(before);
    assert!(controls(&sent).is_empty(), "{sent:?}");
    assert_eq!(sent.len(), 3, "{sent:?}");
}

#[tokio::test]
async fn smart_holds_writes_until_committed() {
    let (_database, mut tab, mut watcher) = open(TransactionMode::Smart).await;
    log_statements(&mut watcher).await;
    let connection = tab.value("SELECT CONNECTION_ID()").await;

    assert_eq!(said(&execute(&mut tab, "SELECT 1").await), None);
    let written = execute(&mut tab, "INSERT INTO kept VALUES (1); SELECT n FROM kept").await;

    assert_eq!(said(&written), Some(Some((1, false))));
    assert_eq!(rows(&mut watcher).await, 0);
    let committed = commit(&mut tab).await;
    assert!(done(&committed), "{committed:?}");
    assert_eq!(rows(&mut watcher).await, 1);
    execute(&mut tab, "DELETE FROM kept").await;
    assert!(done(&roll_back(&mut tab).await));
    assert_eq!(rows(&mut watcher).await, 1);
    assert_eq!(
        controls(&received(&mut watcher, connection).await),
        [
            "START TRANSACTION",
            "COMMIT AND NO CHAIN NO RELEASE",
            "START TRANSACTION",
            "ROLLBACK AND NO CHAIN NO RELEASE",
        ]
    );
}

#[tokio::test]
async fn manual_opens_for_a_read_and_a_typed_begin_is_reported_in_off() {
    let (_database, mut tab, _watcher) = open(TransactionMode::Manual).await;
    assert_eq!(
        said(&execute(&mut tab, "SELECT 1").await),
        Some(Some((1, false)))
    );

    let (_other, mut off, mut watcher) = open(TransactionMode::Off).await;
    let opened = execute(&mut off, "BEGIN; INSERT INTO kept VALUES (1)").await;
    assert_eq!(said(&opened), Some(Some((1, false))));
    assert!(done(&commit(&mut off).await));
    assert_eq!(rows(&mut watcher).await, 1);
}

#[tokio::test]
async fn a_statement_that_saves_by_itself_asks_first_and_runs_when_allowed() {
    let (_database, mut tab, mut watcher) = open(TransactionMode::Smart).await;
    execute(
        &mut tab,
        "INSERT INTO kept VALUES (1); INSERT INTO kept VALUES (2)",
    )
    .await;

    let asked = execute(&mut tab, "CREATE TABLE made (n int)").await;

    let question = ErrorKind::ImplicitCommit { statements: 2 };
    assert_eq!(refused(&asked), Some(question));
    assert_eq!(asked.len(), 1, "nothing ran: {asked:?}");
    assert_eq!(rows(&mut watcher).await, 0);
    allow(&tab, 2).await;
    let created = execute(&mut tab, "CREATE TABLE made (n int)").await;
    assert!(done(&created), "{created:?}");
    assert_eq!(said(&created), Some(None));
    assert_eq!(lost(&created), None);
    assert_eq!(rows(&mut watcher).await, 2);
}

#[tokio::test]
async fn ddl_with_nothing_waiting_asks_nothing() {
    let (_database, mut tab, _watcher) = open(TransactionMode::Manual).await;

    let created = execute(&mut tab, "CREATE TABLE made (n int)").await;

    assert!(done(&created), "{created:?}");
    assert_eq!(said(&created), None);
}

#[tokio::test]
async fn a_script_failing_in_the_middle_keeps_the_transaction_to_decide() {
    let (_database, mut tab, mut watcher) = open(TransactionMode::Smart).await;

    let events = execute(
        &mut tab,
        "INSERT INTO kept VALUES (1); INSERT INTO kept VALUES (1); INSERT INTO kept VALUES (2)",
    )
    .await;

    assert!(!done(&events));
    assert_eq!(said(&events), Some(Some((1, false))));
    assert_eq!(rows(&mut watcher).await, 0);
    assert!(done(&commit(&mut tab).await));
    assert_eq!(rows(&mut watcher).await, 1);
}

#[tokio::test]
async fn cancelling_inside_a_transaction_keeps_it_open() {
    let (_database, mut tab, mut watcher) = open(TransactionMode::Smart).await;
    execute(&mut tab, "INSERT INTO kept VALUES (1)").await;

    let events = cancel_while_running(&mut tab, "DELETE FROM kept WHERE SLEEP(60) = 1").await;

    assert_ne!(said(&events), Some(None), "{events:?}");
    let committed = commit(&mut tab).await;
    assert!(done(&committed), "{committed:?}");
    assert_eq!(rows(&mut watcher).await, 1);
}

#[tokio::test]
async fn a_lost_connection_says_the_changes_are_lost() {
    let (_database, mut tab, mut watcher) = open(TransactionMode::Smart).await;
    let connection = tab.value("SELECT CONNECTION_ID()").await;
    execute(&mut tab, "INSERT INTO kept VALUES (1)").await;
    sqlx::query(sqlx::AssertSqlSafe(format!("KILL {connection}")))
        .execute(&mut watcher)
        .await
        .unwrap();

    let events = commit(&mut tab).await;

    assert_eq!(refused(&events), Some(ErrorKind::TransactionLost));
    assert_eq!(lost(&events), Some(1));
    assert_eq!(rows(&mut watcher).await, 0);
}

#[tokio::test]
async fn closing_or_disconnecting_saves_only_what_was_committed_first() {
    for close in [true, false] {
        for keep in [true, false] {
            let (_database, mut tab, mut watcher) = open(TransactionMode::Smart).await;
            execute(&mut tab, "INSERT INTO kept VALUES (1)").await;
            if keep {
                assert!(done(&commit(&mut tab).await));
            }

            let events = if close {
                tab.close_tab().await
            } else {
                tab.disconnect().await
            };

            assert_eq!(lost(&events), (!keep).then_some(1), "{events:?}");
            assert_eq!(rows(&mut watcher).await, i64::from(keep));
        }
    }
}
