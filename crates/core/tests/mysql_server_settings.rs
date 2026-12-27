#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

//! Row editing under server-wide MySQL settings. A binary of its own, so changing a global
//! setting cannot disturb other tests; the lock keeps these from disturbing each other.

mod support;

use dbased_commands::{
    ApplyOutcome, BrowseReadOnly, Command, ConnectionId, ErrorKind, Event, ExecuteTarget,
    RowIdentity, ServerKind, TabId, TlsMode, Value,
};
use sqlx::{Connection as _, Row as _};
use support::browse::{delete, failure_kind, identity, update};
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

#[tokio::test]
async fn a_server_without_autocommit_still_shows_what_was_applied() {
    let _globals = GLOBALS.lock().await;
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE items (id INT PRIMARY KEY, name VARCHAR(50))",
            "INSERT INTO items VALUES (1, 'one')",
        ])
        .await;
    database.setup(&["SET GLOBAL autocommit = 0"]).await;
    let (mut rig, connection) = rig_for(&database).await;
    let opened = rig.open_ok(1, connection, &database.name, "items").await;

    let outcome = rig
        .apply_outcome(1, identity(vec![update(0, &[(1, "changed")])]))
        .await;
    let shown = rig.rows(opened.info.result, 0, 1).await;
    let tab_setting = tab_autocommit(&mut rig, connection).await;
    database.setup(&["SET GLOBAL autocommit = 1"]).await;

    assert!(
        matches!(outcome, ApplyOutcome::Applied { .. }),
        "{outcome:?}"
    );
    assert_eq!(shown[0][1], Value::Text("changed".into()));
    assert_eq!(
        tab_setting,
        Value::Int(0),
        "a tab keeps the server's setting"
    );
    rig.close().await;
}

/// `@@autocommit` as an editor tab of the connection sees it.
async fn tab_autocommit(rig: &mut Rig, connection: ConnectionId) -> Value {
    let tab = TabId(1);
    rig.send(Command::OpenTab { tab, connection }).await;
    let events = rig
        .ask(|request| Command::Execute {
            parameters: dbased_commands::Parameters::AsWritten,
            request,
            tab,
            script: "SELECT @@autocommit".to_owned(),
            target: ExecuteTarget::All,
            confirmed: false,
        })
        .await;
    let result = events
        .iter()
        .find_map(|event| match event {
            Event::ResultStarted { result, .. } => Some(*result),
            _ => None,
        })
        .unwrap();
    rig.rows(result, 0, 1).await.remove(0).remove(0)
}
