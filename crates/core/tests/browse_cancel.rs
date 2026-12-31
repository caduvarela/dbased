#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Giving up on a slow browse, or cancelling it, stops its query on the server
//! (docs/PROJECT.md 13.1, 33.1).

mod support;

use std::time::Duration;

use dbased_commands::{
    BrowseId, Command, ConnectionId, ErrorKind, Event, ExportFormat, ExportStatus, FilterCondition,
    RequestId, RowFilter, ServerKind, TableName, Value,
};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{Connection as _, SqliteConnection};
use support::browse::failure_kind;
use support::rig::Rig;
use support::sqlite::Database;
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

/// Reads of this view never answer under a filter.
async fn open_slow_filtered(
    rig: &mut Rig,
    connection: ConnectionId,
    schema: &str,
    value: i64,
) -> RequestId {
    let request = rig.request_id();
    rig.send(Command::OpenBrowse {
        request,
        browse: BROWSE,
        connection,
        table: TableName {
            schema: schema.into(),
            name: "slow".into(),
        },
        filter: Some(RowFilter {
            conditions: vec![FilterCondition {
                column: "x".into(),
                value: Value::Int(value),
            }],
        }),
    })
    .await;
    request
}

async fn cancel(rig: &mut Rig, request: RequestId) {
    rig.send(Command::CancelBrowse { request }).await;
    let events = rig.until_terminal(request).await;
    assert_eq!(failure_kind(&events), ErrorKind::BrowseCancelled);
}

/// The first portion of `late` answers at once and the second never, so a read of more and an
/// export of the open browse can be stopped with rows already there.
async fn cancel_more_and_export(
    rig: &mut Rig,
    connection: ConnectionId,
    schema: &str,
    mut running: impl AsyncFnMut() -> i64,
) {
    rig.open_ok(2, connection, schema, "late").await;
    let request = rig.request_id();
    let browse = BrowseId(2);
    rig.send(Command::BrowseMore { request, browse }).await;
    wait_for(1, &mut running).await;
    cancel(rig, request).await;
    wait_for(0, &mut running).await;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("late.jsonl");
    let request = rig.request_id();
    rig.send(Command::ExportBrowse {
        request,
        browse,
        path: path.clone(),
        format: ExportFormat::JsonLines,
    })
    .await;
    wait_for(1, &mut running).await;
    rig.send(Command::CancelExport { request }).await;
    let events = rig.until_terminal(request).await;
    assert!(
        matches!(
            events.last(),
            Some(Event::ExportFinished {
                status: ExportStatus::Cancelled,
                ..
            })
        ),
        "{events:?}"
    );
    wait_for(0, &mut running).await;
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_a_postgres_browse_stops_its_query() {
    let database = TestDatabase::create().await;
    let mut admin = database.connection().await;
    for statement in [
        "CREATE VIEW slow AS SELECT pg_sleep(60)::text AS pause, 1 AS x",
        "CREATE VIEW late AS SELECT g, CASE WHEN g > 201 THEN pg_sleep(60)::text END AS pause \
         FROM generate_series(1, 1000) AS g",
    ] {
        sqlx::raw_sql(statement).execute(&mut admin).await.unwrap();
    }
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
    let mut running = async || {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() \
             AND state = 'active' AND pid <> pg_backend_pid()",
        )
        .fetch_one(&mut admin)
        .await
        .unwrap()
    };

    let request = open_slow_filtered(&mut rig, connection, "public", 1).await;
    wait_for(1, &mut running).await;
    cancel(&mut rig, request).await;
    wait_for(0, &mut running).await;
    cancel_more_and_export(&mut rig, connection, "public", running).await;
    rig.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_a_mysql_browse_stops_its_query() {
    let database = mysql::TestDatabase::create_without_tls().await;
    database
        .setup(&[
            "CREATE VIEW slow AS SELECT SLEEP(60) AS pause, 1 AS x",
            "CREATE TABLE numbers (n INT NOT NULL PRIMARY KEY)",
            "INSERT INTO numbers WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL \
             SELECT n + 1 FROM s WHERE n < 600) SELECT n FROM s",
            "CREATE VIEW late AS SELECT n, IF(n > 201, SLEEP(60), 0) AS pause FROM numbers",
        ])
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
    let mut running = async || {
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM information_schema.processlist \
             WHERE db = ? AND command <> 'Sleep'",
        )
        .bind(&database.name)
        .fetch_one(&mut admin)
        .await
        .unwrap()
    };

    let request = open_slow_filtered(&mut rig, connection, &database.name, 1).await;
    wait_for(1, &mut running).await;
    cancel(&mut rig, request).await;
    wait_for(0, &mut running).await;
    cancel_more_and_export(&mut rig, connection, &database.name, running).await;
    rig.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_a_sqlite_browse_stops_its_read() {
    let database = Database::create().await;
    let options = SqliteConnectOptions::new().filename(&database.path);
    let mut admin = SqliteConnection::connect_with(&options).await.unwrap();
    // A view without an end: a filter that finds nothing reads it for ever.
    sqlx::raw_sql(
        "CREATE VIEW slow AS WITH RECURSIVE s(x) AS \
         (SELECT 1 UNION ALL SELECT x + 1 FROM s) SELECT x FROM s",
    )
    .execute(&mut admin)
    .await
    .unwrap();
    admin.close().await.unwrap();
    let mut rig = Rig::start().await;
    let connection = rig.connect_file(&database.path, false).await;

    // @NOTE: more times than the pool has places, so a connection left reading would show.
    for _ in 0..4 {
        let request = open_slow_filtered(&mut rig, connection, "main", -1).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        let asked = std::time::Instant::now();
        cancel(&mut rig, request).await;
        // @NOTE: a read that is not interrupted is only given up after ten seconds.
        assert!(asked.elapsed() < Duration::from_secs(5));
    }
    let request = open_slow_filtered(&mut rig, connection, "main", 3).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    cancel(&mut rig, request).await;
    rig.close().await;
}
