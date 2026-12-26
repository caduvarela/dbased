#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Estimates and exact counts through the Core over a SQLite file (docs/PROJECT.md 26.2). No
//! container is needed.

mod support;

use dbased_commands::{Command, CountOutcome, ErrorKind, TabId};
use sqlx::{Connection as _, SqliteConnection};
use support::count::{staged_changes, statement, table};
use support::rig::Rig;
use support::sqlite::Database;

const TAB: TabId = TabId(1);
/// Produces rows until it is stopped.
const ENDLESS: &str = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) \
                       SELECT x FROM c";

async fn database() -> Database {
    let database = Database::create().await;
    let url = sqlx::sqlite::SqliteConnectOptions::new().filename(&database.path);
    let mut connection = SqliteConnection::connect_with(&url).await.unwrap();
    for sql in [
        "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT)",
        "INSERT INTO items (name) VALUES ('a'), ('b'), ('a')",
        "CREATE TABLE blank (id INTEGER PRIMARY KEY)",
        "CREATE VIEW endless AS WITH RECURSIVE c(x) AS \
             (SELECT 1 UNION ALL SELECT x + 1 FROM c) SELECT x FROM c",
    ] {
        sqlx::raw_sql(sql).execute(&mut connection).await.unwrap();
    }
    connection.close().await.unwrap();
    database
}

#[tokio::test]
async fn counts_tables_with_no_estimate_and_without_staged_changes() {
    let database = database().await;
    let mut rig = Rig::start().await;
    let connection = rig.connect_file(&database.path, false).await;

    let items = rig.open_ok(1, connection, "main", "items").await;
    assert_eq!(items.info.row_estimate, None);
    rig.preview_sql(1, staged_changes()).await;
    assert_eq!(rig.count(table(1)).await, 3);

    let blank = rig.open_ok(2, connection, "main", "blank").await;
    assert_eq!(blank.info.row_estimate, None);
    assert_eq!(rig.count(table(2)).await, 0);
    rig.close().await;
}

#[tokio::test]
async fn counts_a_filtered_statement_with_what_its_tab_attached() {
    let database = database().await;
    let other = Database::create().await;
    let mut rig = Rig::start().await;
    let connection = rig.connect_file(&database.path, false).await;
    rig.open_tab(TAB, connection).await;

    let filtered = "SELECT * FROM items WHERE name = 'a'; -- only; these";
    assert_eq!(rig.count(statement(connection, None, filtered)).await, 2);
    let twice_named = "SELECT id, name AS id FROM items";
    assert_eq!(rig.count(statement(connection, None, twice_named)).await, 3);

    let attach = format!(
        "ATTACH DATABASE '{}' AS extra",
        other.path.display().to_string().replace('\'', "''")
    );
    rig.run(TAB, &attach).await;
    rig.run(TAB, "CREATE TABLE extra.more (x)").await;
    rig.run(TAB, "INSERT INTO extra.more VALUES (1), (2)").await;
    let attached = "SELECT * FROM extra.more";
    assert_eq!(
        rig.count(statement(connection, Some(TAB), attached)).await,
        2
    );

    rig.run(TAB, "CREATE TEMP TABLE scratch (x)").await;
    let temporary = statement(connection, Some(TAB), "SELECT * FROM scratch");
    let error = rig.count_error(temporary).await;
    assert_eq!(error.kind, ErrorKind::Unsupported, "{error:?}");
    let writing = statement(connection, None, "DELETE FROM items");
    assert_eq!(rig.count_error(writing).await.kind, ErrorKind::Unsupported);
    let two = statement(connection, None, "SELECT 1; SELECT 2");
    assert_eq!(rig.count_error(two).await.kind, ErrorKind::Unsupported);
    rig.close().await;
}

#[tokio::test]
async fn a_running_count_is_cancelled_and_the_connection_goes_on() {
    let database = database().await;
    let mut rig = Rig::start().await;
    let connection = rig.connect_file(&database.path, false).await;

    let endless = statement(connection, None, ENDLESS);
    assert_eq!(rig.cancelled_count(endless).await, CountOutcome::Cancelled);

    rig.open_ok(1, connection, "main", "endless").await;
    assert_eq!(rig.cancelled_count(table(1)).await, CountOutcome::Cancelled);

    rig.open_ok(2, connection, "main", "items").await;
    assert_eq!(rig.count(table(2)).await, 3);
    rig.close().await;
}

#[tokio::test]
async fn a_disconnect_ends_the_counts_first() {
    let database = database().await;
    let mut rig = Rig::start().await;
    let connection = rig.connect_file(&database.path, false).await;

    let request = rig.request_id();
    let target = statement(connection, None, ENDLESS);
    rig.send(Command::CountRows { request, target }).await;
    let disconnect = rig.request_id();
    rig.send(Command::Disconnect {
        request: disconnect,
        id: connection,
    })
    .await;
    let events = rig.until_terminal(disconnect).await;
    let cancelled = events.iter().any(|event| {
        matches!(
            event,
            dbased_commands::Event::RowsCounted {
                outcome: CountOutcome::Cancelled,
                ..
            }
        )
    });
    assert!(cancelled, "{events:?}");
    rig.close().await;
}
