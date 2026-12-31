#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

//! Sorting on Postgres (docs/PROJECT.md 32.5).

mod support;

use dbased_commands::{
    BrowseId, Command, ConnectionId, ErrorKind, ServerKind, SortDirection, SortKey, TlsMode,
};
use sqlx::Connection as _;
use support::browse::failure_kind;
use support::rig::Rig;
use support::sorting;
use support::{PASSWORD, TestDatabase};

async fn rig_with_items() -> (TestDatabase, Rig, ConnectionId) {
    let database = TestDatabase::create().await;
    let mut session = database.connection().await;
    for statement in sorting::setup() {
        sqlx::raw_sql(sqlx::AssertSqlSafe(statement))
            .execute(&mut session)
            .await
            .unwrap();
    }
    session.close().await.ok();
    let mut rig = Rig::start().await;
    let connection = rig
        .connect_server(
            ServerKind::Postgres,
            database.server.port,
            "postgres",
            &database.name,
            PASSWORD,
            TlsMode::Disable,
        )
        .await;
    (database, rig, connection)
}

#[tokio::test]
async fn a_sorted_browse_edits_the_rows_it_shows() {
    let (database, mut rig, connection) = rig_with_items().await;

    sorting::a_sorted_browse_edits_the_rows_it_shows(&mut rig, connection, "public").await;
    rig.close().await;
    drop(database);
}

#[tokio::test]
async fn a_sorted_result_is_read_in_its_order() {
    let (database, mut rig, connection) = rig_with_items().await;

    sorting::a_sorted_result_is_read_in_its_order(&mut rig, connection).await;
    rig.close().await;
    drop(database);
}

#[tokio::test]
async fn an_order_the_server_refuses_leaves_the_table_as_it_was() {
    let (database, mut rig, connection) = rig_with_items().await;
    let mut session = database.connection().await;
    for statement in [
        "CREATE TABLE documents (id int PRIMARY KEY, body json)",
        "INSERT INTO documents VALUES (1, '{}'), (2, '[]')",
    ] {
        sqlx::raw_sql(statement)
            .execute(&mut session)
            .await
            .unwrap();
    }
    session.close().await.ok();
    let opened = rig.open_ok(1, connection, "public", "documents").await;
    let before = rig.rows(opened.info.result, 0, 10).await;

    let refused = rig
        .ask(|request| Command::SortBrowse {
            request,
            browse: BrowseId(1),
            sort: Some(SortKey {
                column: 1,
                direction: SortDirection::Ascending,
            }),
        })
        .await;

    assert_eq!(failure_kind(&refused), ErrorKind::Database);
    assert_eq!(rig.rows(opened.info.result, 0, 10).await, before);
    assert_eq!(rig.more_ok(1).await.count, 2);
    rig.close().await;
}
