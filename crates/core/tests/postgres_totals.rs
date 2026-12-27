#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Estimates and exact counts against a real Postgres (docs/PROJECT.md 26.2).

mod support;

use dbased_commands::{Command, ConnectionId, CountOutcome, ErrorKind, ServerKind, TabId, TlsMode};
use sqlx::Connection as _;
use support::count::{staged_changes, statement, table};
use support::rig::Rig;
use support::{PASSWORD, TestDatabase};

const TAB: TabId = TabId(1);

async fn database() -> TestDatabase {
    let database = TestDatabase::create().await;
    let mut connection = database.connection().await;
    sqlx::raw_sql(
        "CREATE TABLE items (id int PRIMARY KEY, name text); \
         INSERT INTO items SELECT n, CASE WHEN n % 2 = 0 THEN 'even' ELSE 'odd' END \
             FROM generate_series(1, 500) AS n; \
         ANALYZE items; \
         CREATE TABLE fresh (id int PRIMARY KEY) WITH (autovacuum_enabled = false); \
         INSERT INTO fresh VALUES (1), (2); \
         CREATE TABLE unused (id int PRIMARY KEY) WITH (autovacuum_enabled = false); \
         CREATE TABLE empty (id int PRIMARY KEY); \
         ANALYZE empty; \
         CREATE VIEW some_items AS SELECT * FROM items; \
         CREATE TABLE parts (id int) PARTITION BY RANGE (id); \
         CREATE TABLE parts_low PARTITION OF parts FOR VALUES FROM (0) TO (100); \
         CREATE TABLE parts_high PARTITION OF parts FOR VALUES FROM (100) TO (200); \
         INSERT INTO parts SELECT generate_series(0, 149); \
         ANALYZE parts; \
         CREATE TABLE parent (id int); \
         CREATE TABLE child () INHERITS (parent); \
         INSERT INTO parent VALUES (1); \
         INSERT INTO child VALUES (2), (3); \
         ANALYZE parent; ANALYZE child; \
         CREATE SCHEMA other; \
         CREATE TABLE other.hidden AS SELECT generate_series(1, 7) AS n",
    )
    .execute(&mut connection)
    .await
    .unwrap();
    connection.close().await.unwrap();
    database
}

async fn connected(database: &TestDatabase) -> (Rig, ConnectionId) {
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
    (rig, connection)
}

#[tokio::test]
async fn estimates_come_with_the_table_and_counts_are_exact() {
    let database = database().await;
    let (mut rig, connection) = connected(&database).await;
    let expected = [
        ("items", Some(500), 500),
        ("fresh", None, 2),
        ("unused", None, 0),
        ("empty", Some(0), 0),
        ("some_items", None, 500),
        ("parts", Some(150), 150),
        ("parent", Some(3), 3),
    ];
    for (browse, (name, estimate, rows)) in (1..).zip(expected) {
        let opened = rig.open_ok(browse, connection, "public", name).await;
        assert_eq!(opened.info.row_estimate, estimate, "{name}");
        assert_eq!(rig.count(table(browse)).await, rows, "{name}");
    }
    rig.preview_sql(1, staged_changes()).await;
    assert_eq!(rig.count(table(1)).await, 500);
    rig.close().await;
}

#[tokio::test]
async fn counts_a_statement_as_its_tab_would_read_it() {
    let database = database().await;
    let (mut rig, connection) = connected(&database).await;
    rig.open_tab(TAB, connection).await;

    let filtered = "SELECT * FROM items WHERE name = 'even'; -- half";
    assert_eq!(rig.count(statement(connection, None, filtered)).await, 250);
    let twice_named = "SELECT id, id FROM items";
    assert_eq!(
        rig.count(statement(connection, None, twice_named)).await,
        500
    );

    rig.run(TAB, "SET search_path TO other").await;
    let unqualified = "SELECT * FROM hidden";
    assert_eq!(
        rig.count(statement(connection, Some(TAB), unqualified))
            .await,
        7
    );

    let unknown = statement(connection, None, "SELECT nope FROM items");
    let error = rig.count_error(unknown).await;
    let details = error.database.expect("a server error");
    assert_eq!(
        (details.sqlstate.as_str(), details.position),
        ("42703", Some(8))
    );

    rig.run(TAB, "CREATE TEMP TABLE scratch (x int)").await;
    let temporary = statement(connection, Some(TAB), "SELECT * FROM scratch");
    assert_eq!(
        rig.count_error(temporary).await.kind,
        ErrorKind::Unsupported
    );

    rig.run(TAB, "BEGIN").await;
    let request = rig.request_id();
    let failing = Command::Execute {
        parameters: dbased_commands::Parameters::AsWritten,
        request,
        tab: TAB,
        script: "SELECT 1 / 0".into(),
        target: dbased_commands::ExecuteTarget::All,
        confirmed: false,
    };
    rig.request(failing, request).await;
    let aborted = statement(connection, Some(TAB), "SELECT 1");
    assert_eq!(rig.count_error(aborted).await.kind, ErrorKind::Unsupported);
    rig.close().await;
}

#[tokio::test]
async fn running_counts_are_cancelled() {
    let database = database().await;
    let (mut rig, connection) = connected(&database).await;
    let slow = statement(connection, None, "SELECT pg_sleep(60)");
    assert_eq!(rig.cancelled_count(slow).await, CountOutcome::Cancelled);

    rig.open_ok(1, connection, "public", "items").await;
    let mut locker = database.connection().await;
    sqlx::raw_sql("BEGIN; LOCK TABLE items IN ACCESS EXCLUSIVE MODE")
        .execute(&mut locker)
        .await
        .unwrap();
    assert_eq!(rig.cancelled_count(table(1)).await, CountOutcome::Cancelled);
    sqlx::raw_sql("ROLLBACK")
        .execute(&mut locker)
        .await
        .unwrap();
    assert_eq!(rig.count(table(1)).await, 500);
    rig.close().await;
}
