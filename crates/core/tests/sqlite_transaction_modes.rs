#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Transaction modes against SQLite (docs/PROJECT.md Part 27).

mod support;

use dbased_commands::{ConnectionSettings, Endpoint, ErrorKind, FileEndpoint, TransactionMode};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{Connection as _, SqliteConnection};
use support::portions::Tab;
use support::sqlite::Database;
use support::transactions::{commit, done, execute, lost, refused, roll_back, said};

async fn watch(database: &Database) -> SqliteConnection {
    let options = SqliteConnectOptions::new().filename(&database.path);
    SqliteConnection::connect_with(&options).await.unwrap()
}

async fn open(mode: TransactionMode) -> (Database, Tab, SqliteConnection) {
    let database = Database::create().await;
    let mut watcher = watch(&database).await;
    sqlx::raw_sql(
        "CREATE TABLE kept (n int PRIMARY KEY); \
         CREATE TABLE parent (id int PRIMARY KEY); \
         CREATE TABLE child (id int REFERENCES parent DEFERRABLE INITIALLY DEFERRED)",
    )
    .execute(&mut watcher)
    .await
    .unwrap();
    let settings = ConnectionSettings {
        name: "transactions".into(),
        endpoint: Endpoint::File(FileEndpoint {
            path: database.path.clone(),
            read_only: false,
        }),
        environment: None,
        confirm_writes: false,
        transaction_mode: mode,
    };
    let tab = Tab::open(settings, None, 120).await;
    (database, tab, watcher)
}

/// What another connection sees.
async fn rows(watcher: &mut SqliteConnection) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM kept")
        .fetch_one(watcher)
        .await
        .unwrap()
}

#[tokio::test]
async fn off_opens_nothing() {
    let (_database, mut tab, mut watcher) = open(TransactionMode::Off).await;

    let events = execute(&mut tab, "INSERT INTO kept VALUES (1); SELECT n FROM kept").await;

    assert!(done(&events));
    assert_eq!(said(&events), None);
    assert_eq!(rows(&mut watcher).await, 1);
}

#[tokio::test]
async fn smart_holds_writes_and_ddl_until_committed() {
    let (_database, mut tab, mut watcher) = open(TransactionMode::Smart).await;
    assert_eq!(said(&execute(&mut tab, "SELECT 1").await), None);

    let written = execute(&mut tab, "INSERT INTO kept VALUES (1); SELECT n FROM kept").await;

    assert_eq!(said(&written), Some(Some((1, false))));
    assert_eq!(rows(&mut watcher).await, 0);
    let committed = commit(&mut tab).await;
    assert!(done(&committed), "{committed:?}");
    assert_eq!(rows(&mut watcher).await, 1);

    execute(&mut tab, "CREATE TABLE made (n int)").await;
    assert!(done(&roll_back(&mut tab).await));
    let made = sqlx::query("SELECT 1 FROM made")
        .execute(&mut watcher)
        .await;
    assert!(made.is_err());
}

#[tokio::test]
async fn manual_opens_for_a_read() {
    let (_database, mut tab, _watcher) = open(TransactionMode::Manual).await;

    let read = execute(&mut tab, "SELECT 1").await;

    assert_eq!(said(&read), Some(Some((1, false))));
    assert!(done(&roll_back(&mut tab).await));
}

#[tokio::test]
async fn a_failed_commit_keeps_everything_and_says_why() {
    let (_database, mut tab, mut watcher) = open(TransactionMode::Smart).await;
    execute(&mut tab, "INSERT INTO child VALUES (7)").await;

    let events = commit(&mut tab).await;

    assert_eq!(refused(&events), Some(ErrorKind::Database));
    assert_eq!(said(&events), None);
    let fixed = execute(&mut tab, "INSERT INTO parent VALUES (7)").await;
    assert_eq!(said(&fixed), Some(Some((2, false))));
    assert!(done(&commit(&mut tab).await));
    let saved: i64 = sqlx::query_scalar("SELECT count(*) FROM child")
        .fetch_one(&mut watcher)
        .await
        .unwrap();
    assert_eq!(saved, 1);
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
    assert!(done(&commit(&mut tab).await));
    assert_eq!(rows(&mut watcher).await, 1);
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
