#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

//! Sorting on MySQL (docs/PROJECT.md 32.5).

mod support;

use dbased_commands::{ConnectionId, ServerKind, TlsMode};
use sqlx::Connection as _;
use support::mysql::{PASSWORD, TestDatabase};
use support::rig::Rig;
use support::sorting;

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
    let tls = if database.has_tls {
        TlsMode::Require
    } else {
        TlsMode::Disable
    };
    let mut rig = Rig::start().await;
    let connection = rig
        .connect_server(
            ServerKind::MySql,
            database.server.port,
            "root",
            &database.name,
            PASSWORD,
            tls,
        )
        .await;
    (database, rig, connection)
}

#[tokio::test]
async fn a_sorted_browse_edits_the_rows_it_shows() {
    let (database, mut rig, connection) = rig_with_items().await;

    sorting::a_sorted_browse_edits_the_rows_it_shows(&mut rig, connection, &database.name).await;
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
