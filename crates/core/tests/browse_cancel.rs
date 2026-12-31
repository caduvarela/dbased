#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Giving up on a slow browse stops its query on the server (docs/PROJECT.md 13.1).

mod support;

use std::time::Duration;

use dbased_commands::{BrowseId, Command, ConnectionId, ServerKind, TableName};
use support::rig::Rig;
use support::{PASSWORD, TestDatabase, mysql};

const BROWSE: BrowseId = BrowseId(1);

/// Waits until `count` answers `wanted`. A browse left running would take a minute.
async fn wait_for(wanted: i64, mut count: impl AsyncFnMut() -> i64) {
    let waiting = async {
        while count().await != wanted {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), waiting)
        .await
        .expect("the server reaches the wanted state");
}

async fn open_slow(rig: &mut Rig, connection: ConnectionId, schema: &str) {
    let request = rig.request_id();
    rig.send(Command::OpenBrowse {
        request,
        browse: BROWSE,
        connection,
        table: TableName {
            schema: schema.into(),
            name: "slow".into(),
        },
        filter: None,
    })
    .await;
}

/// Closes one slow browse and disconnects under another; both must stop on the server.
async fn give_up_on_slow_browses(
    mut rig: Rig,
    connection: ConnectionId,
    schema: &str,
    mut running: impl AsyncFnMut() -> i64,
) {
    open_slow(&mut rig, connection, schema).await;
    wait_for(1, &mut running).await;
    rig.send(Command::CloseBrowse { browse: BROWSE }).await;
    wait_for(0, &mut running).await;

    open_slow(&mut rig, connection, schema).await;
    wait_for(1, &mut running).await;
    rig.ask(|request| Command::Disconnect {
        request,
        id: connection,
    })
    .await;
    wait_for(0, &mut running).await;
    rig.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn giving_up_on_a_postgres_browse_stops_its_query() {
    let database = TestDatabase::create().await;
    let mut admin = database.connection().await;
    sqlx::raw_sql("CREATE VIEW slow AS SELECT pg_sleep(60)::text AS pause")
        .execute(&mut admin)
        .await
        .unwrap();
    let mut rig = Rig::start().await;
    let connection = rig
        .connect_server(
            ServerKind::Postgres,
            database.server.port,
            "postgres",
            &database.name,
            PASSWORD,
            database.tls_mode(),
        )
        .await;
    let running = async || {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() \
             AND state = 'active' AND pid <> pg_backend_pid()",
        )
        .fetch_one(&mut admin)
        .await
        .unwrap()
    };

    give_up_on_slow_browses(rig, connection, "public", running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn giving_up_on_a_mysql_browse_stops_its_query() {
    let database = mysql::TestDatabase::create_without_tls().await;
    database
        .setup(&["CREATE VIEW slow AS SELECT SLEEP(60) AS pause"])
        .await;
    let mut rig = Rig::start().await;
    let connection = rig
        .connect_server(
            ServerKind::MySql,
            database.server.port,
            "root",
            &database.name,
            mysql::PASSWORD,
            database.config().tls,
        )
        .await;
    let mut admin = database.admin().await;
    let running = async || {
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM information_schema.processlist \
             WHERE db = ? AND command <> 'Sleep'",
        )
        .bind(&database.name)
        .fetch_one(&mut admin)
        .await
        .unwrap()
    };

    give_up_on_slow_browses(rig, connection, &database.name, running).await;
}
