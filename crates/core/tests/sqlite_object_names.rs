//! The SQLite name index and the explorer listing it shares (docs/PROJECT.md 14.3). No
//! container is needed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dbased_commands::ObjectKind::{Table, View};
use dbased_core::Driver;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{Connection as _, SqliteConnection};
use support::names::{objects_of, schema_names, total};
use support::sqlite::{Database, succeed};

async fn database_with(statements: &[&str]) -> (Database, Box<dyn Driver>) {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    for statement in statements {
        succeed(&mut session, statement).await;
    }
    session.close().await;
    (database, driver)
}

async fn table_names(driver: &dyn Driver) -> Vec<String> {
    let tables = driver.list_tables("main").await.unwrap();
    tables.into_iter().map(|table| table.name).collect()
}

async fn view_names(driver: &dyn Driver) -> Vec<String> {
    let views = driver.list_views("main").await.unwrap();
    views.into_iter().map(|view| view.name).collect()
}

#[tokio::test]
async fn names_tables_and_views_without_shadow_tables() {
    let (_database, driver) = database_with(&[
        "CREATE TABLE orders (id INTEGER PRIMARY KEY AUTOINCREMENT)",
        "CREATE VIRTUAL TABLE notes USING fts5(body)",
        "CREATE VIEW recent AS SELECT id FROM orders",
    ])
    .await;

    let names = driver.object_names(100).await.unwrap();

    assert_eq!(schema_names(&names), ["main"]);
    assert_eq!(
        objects_of(&names, "main"),
        [("notes", Table), ("orders", Table), ("recent", View)]
    );
    assert!(!names.truncated);
    assert_eq!(names.routines_error, None);
    driver.close().await;
}

#[tokio::test]
async fn a_broken_view_does_not_fail_the_load() {
    let (_database, driver) = database_with(&[
        "CREATE TABLE gone (a)",
        "CREATE VIEW broken AS SELECT a FROM gone",
        "DROP TABLE gone",
    ])
    .await;

    let names = driver.object_names(100).await.unwrap();

    assert_eq!(objects_of(&names, "main"), [("broken", View)]);
    assert_eq!(view_names(driver.as_ref()).await, ["broken"]);
    driver.close().await;
}

#[tokio::test]
async fn past_the_limit_the_names_are_truncated() {
    let (_database, driver) = database_with(&[
        "CREATE VIRTUAL TABLE a USING fts5(body)",
        "CREATE TABLE b (x)",
        "CREATE TABLE c (x)",
    ])
    .await;

    let limited = driver.object_names(2).await.unwrap();
    let exact = driver.object_names(3).await.unwrap();

    assert_eq!(total(&limited), 2);
    assert!(limited.truncated);
    // @NOTE: the shadow tables of `a` must not count towards the limit.
    assert_eq!(total(&exact), 3);
    assert!(!exact.truncated);
    driver.close().await;
}

#[tokio::test]
async fn the_listing_agrees_with_pragma_table_list() {
    let (database, driver) = database_with(&[
        "CREATE VIRTUAL TABLE three USING fts3(body)",
        "CREATE VIRTUAL TABLE four USING FTS4(body)",
        "CREATE VIRTUAL TABLE \"Five\" USING \"fts5\"(body)",
        "CREATE VIRTUAL TABLE area USING rtree(id, low, high)",
        // Real tables that only look like shadow tables.
        "CREATE TABLE five_node (a)",
        "CREATE TABLE area_data (a)",
        "CREATE TABLE plain_data (a)",
        "CREATE TABLE without_rowid (a PRIMARY KEY) WITHOUT ROWID",
        "CREATE TABLE strict_one (a INTEGER) STRICT",
        "CREATE VIEW area_view AS SELECT a FROM plain_data",
    ])
    .await;
    let options = SqliteConnectOptions::new().filename(&database.path);
    let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
    let listed = async |connection: &mut SqliteConnection, view: bool| {
        sqlx::query_scalar::<_, String>(
            "SELECT name FROM pragma_table_list WHERE schema = 'main' \
             AND (type = 'view') = ? AND type <> 'shadow' \
             AND name NOT LIKE 'sqlite!_%' ESCAPE '!' ORDER BY name",
        )
        .bind(view)
        .fetch_all(connection)
        .await
        .unwrap()
    };
    let tables = listed(&mut connection, false).await;
    let views = listed(&mut connection, true).await;
    connection.close().await.unwrap();

    assert_eq!(table_names(driver.as_ref()).await, tables);
    assert_eq!(view_names(driver.as_ref()).await, views);
    assert_eq!(tables.len(), 9, "{tables:?}");
    assert!(
        table_names(driver.as_ref())
            .await
            .contains(&"five_node".to_owned())
    );
    assert!(driver.list_tables("other").await.unwrap().is_empty());
    let names = driver.object_names(100).await.unwrap();
    assert_eq!(total(&names), tables.len() + views.len());
    driver.close().await;
}
