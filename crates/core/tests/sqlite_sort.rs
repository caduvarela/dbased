#![allow(clippy::unwrap_used)]

//! Sorting on SQLite (docs/PROJECT.md 32.5). No Docker.

mod support;

use sqlx::Connection as _;
use sqlx::SqliteConnection;
use sqlx::sqlite::SqliteConnectOptions;
use support::rig::Rig;
use support::sorting;
use support::sqlite::Database;

async fn database() -> Database {
    let database = Database::create().await;
    let options = SqliteConnectOptions::new().filename(&database.path);
    let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
    for statement in sorting::setup() {
        sqlx::raw_sql(sqlx::AssertSqlSafe(statement))
            .execute(&mut connection)
            .await
            .unwrap();
    }
    connection.close().await.unwrap();
    database
}

#[tokio::test]
async fn a_sorted_browse_edits_the_rows_it_shows() {
    let database = database().await;
    let mut rig = Rig::start().await;
    let connection = rig.connect_file(&database.path, false).await;

    sorting::a_sorted_browse_edits_the_rows_it_shows(&mut rig, connection, "main").await;
    rig.close().await;
}

#[tokio::test]
async fn a_sorted_result_is_read_in_its_order() {
    let database = database().await;
    let mut rig = Rig::start().await;
    let connection = rig.connect_file(&database.path, false).await;

    sorting::a_sorted_result_is_read_in_its_order(&mut rig, connection).await;
    rig.close().await;
}
