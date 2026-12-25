#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

//! Row editing under server-wide MySQL settings. A binary of its own, so changing a global
//! setting cannot disturb other tests; the lock keeps these from disturbing each other.

mod support;

use dbased_commands::{
    ApplyOutcome, BrowseReadOnly, ConnectionId, ErrorKind, RowIdentity, ServerKind, TlsMode,
};
use sqlx::{Connection as _, Row as _};
use support::browse::{delete, failure_kind, identity};
use support::mysql::{PASSWORD, TestDatabase};
use support::rig::Rig;
use tokio::sync::Mutex;

static GLOBALS: Mutex<()> = Mutex::const_new(());

async fn rig_for(database: &TestDatabase) -> (Rig, ConnectionId) {
    let mut rig = Rig::start().await;
    let connection = rig
        .connect_server(
            ServerKind::MySql,
            database.server.port,
            "root",
            &database.name,
            PASSWORD,
            TlsMode::Require,
        )
        .await;
    (rig, connection)
}

async fn scalar(database: &TestDatabase, query: &str) -> String {
    let mut connection = database.connection().await;
    let row = sqlx::raw_sql(sqlx::AssertSqlSafe(query.to_owned()))
        .fetch_one(&mut connection)
        .await
        .unwrap();
    let bytes = row.try_get_unchecked::<Option<&[u8]>, _>(0).unwrap();
    connection.close().await.ok();
    bytes.map_or_else(
        || "NULL".to_owned(),
        |bytes| String::from_utf8_lossy(bytes).into_owned(),
    )
}

/// Two instants an hour apart that New York shows as the same wall clock time.
const FOLD: &[&str] = &[
    "SET time_zone = '+00:00'",
    "CREATE TABLE readings (sensor INT, at TIMESTAMP NOT NULL, v VARCHAR(9), \
     PRIMARY KEY (sensor, at))",
    "INSERT INTO readings VALUES (1, '2026-11-01 05:30:00', 'first'), \
     (1, '2026-11-01 06:30:00', 'second')",
];

#[tokio::test]
async fn timestamp_identifies_no_row_where_the_clock_repeats_an_hour() {
    let _globals = GLOBALS.lock().await;
    let database = TestDatabase::create().await;
    database.setup(FOLD).await;
    database
        .setup(&["SET GLOBAL time_zone = 'America/New_York'"])
        .await;
    let (mut rig, connection) = rig_for(&database).await;

    let opened = rig.open_ok(1, connection, &database.name, "readings").await;
    let refused = rig.apply(1, identity(vec![delete(1)])).await;
    database.setup(&["SET GLOBAL time_zone = 'SYSTEM'"]).await;

    assert_eq!(opened.info.identity, RowIdentity::None);
    assert_eq!(opened.info.read_only, Some(BrowseReadOnly::InexactKey));
    assert_eq!(failure_kind(&refused), ErrorKind::InvalidChange);
    assert_eq!(
        scalar(&database, "SELECT COUNT(*) FROM readings").await,
        "2"
    );
    rig.close().await;
}

#[tokio::test]
async fn timestamp_stays_a_key_on_a_fixed_offset_server() {
    let _globals = GLOBALS.lock().await;
    let database = TestDatabase::create().await;
    database.setup(FOLD).await;
    let (mut rig, connection) = rig_for(&database).await;

    let opened = rig.open_ok(1, connection, &database.name, "readings").await;

    assert_eq!(
        opened.info.identity,
        RowIdentity::PrimaryKey {
            columns: vec![0, 1]
        }
    );
    let outcome = rig.apply_outcome(1, identity(vec![delete(1)])).await;
    assert!(
        matches!(outcome, ApplyOutcome::Applied { .. }),
        "{outcome:?}"
    );
    assert_eq!(scalar(&database, "SELECT v FROM readings").await, "first");
    rig.close().await;
}
