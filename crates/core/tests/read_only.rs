#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! A read-only connection is refused its writes by the server, on every connection opened for it
//! (docs/PROJECT.md 32.3).

mod support;

use std::time::Duration;

use dbased_commands::{
    BrowseReadOnly, ChangeSet, ConnectionSettings, CoreSentence, Event, ExecuteTarget,
    ExecutionStatus, KeyMode, ResultStatus, ServerKind,
};
use dbased_core::browse::{ApplyReport, ChangeKind, EditPlan, plan_changes};
use dbased_core::drivers::mysql::MysqlDriver;
use dbased_core::drivers::postgres::PostgresDriver;
use dbased_core::drivers::sqlite::{SqliteConfig, SqliteDriver};
use dbased_core::{Driver, DriverFactory, Session, StatementStatus, TableRef};
use support::browse::insert;
use support::portions::{TAB, Tab, server_settings};
use support::{PASSWORD, TestDatabase, mysql, run};

/// Longer than a session is trusted without asking (`tab/upkeep.rs`).
const UNUSED: Duration = Duration::from_secs(6);

const CREATE: &str = "CREATE TABLE notes (id INTEGER PRIMARY KEY, body VARCHAR(20))";
const SEED: &str = "INSERT INTO notes VALUES (1, 'kept')";
const WRITES: [&str; 4] = [
    "INSERT INTO notes VALUES (2, 'new')",
    "UPDATE notes SET body = 'changed'",
    "DELETE FROM notes",
    "CREATE TABLE other (id INTEGER)",
];

async fn assert_refused(session: &mut Box<dyn Session>, sql: &str) {
    let collected = run(session, sql).await;
    let outcome = collected.outcome;
    assert_eq!(outcome.status, StatementStatus::Failed, "{sql}");
    let error = outcome.server_error.expect("the server says why");
    assert_eq!(
        error.hint.as_deref(),
        Some(CoreSentence::ReadOnlySetting.english()),
        "{sql}: {error:?}"
    );
}

/// The plan of one new row, made against a connection that may write.
async fn planned_insert(writable: &dyn Driver, schema: &str) -> EditPlan {
    let table = TableRef {
        schema: schema.into(),
        name: "notes".into(),
    };
    let shape = writable.describe_table(&table).await.unwrap();
    let changes = ChangeSet {
        key: KeyMode::Identity,
        changes: vec![insert(&[(0, "9"), (1, "staged")])],
    };
    let dialect = writable.edit_dialect().unwrap();
    let plan = plan_changes(dialect, &shape, &changes, &|_| None).unwrap();
    assert_eq!(plan.statements[0].kind, ChangeKind::Insert);
    plan
}

/// Tab sessions, export sessions and the pool that applies staged edits.
async fn assert_every_connection_refuses(locked: &dyn Driver, writable: &dyn Driver, schema: &str) {
    let mut tab = locked.open_session().await.unwrap();
    let mut export = locked.open_export_session().await.unwrap();
    for sql in WRITES {
        assert_refused(&mut tab, sql).await;
        assert_refused(&mut export, sql).await;
    }
    let read = run(&mut tab, "SELECT id FROM notes").await;
    assert_eq!(read.outcome.status, StatementStatus::Completed);
    assert_eq!(read.rows.len(), 1);

    let plan = planned_insert(writable, schema).await;
    let applied = locked.apply_edits(&plan).await;
    assert!(
        !matches!(applied, Ok(ApplyReport::Committed(_))),
        "{applied:?}"
    );
    let table = TableRef {
        schema: schema.into(),
        name: "notes".into(),
    };
    let shape = locked.describe_table(&table).await.unwrap();
    assert_eq!(shape.read_only, Some(BrowseReadOnly::ReadOnlyConnection));

    // Nothing of it reached the table, and a normal connection is as before.
    let mut normal = writable.open_session().await.unwrap();
    let rows = run(&mut normal, "SELECT id FROM notes").await.rows;
    assert_eq!(rows.len(), 1);
    let written = run(&mut normal, "INSERT INTO notes VALUES (2, 'new')").await;
    assert_eq!(written.outcome.status, StatementStatus::Completed);
    assert!(matches!(
        writable.apply_edits(&plan).await,
        Ok(ApplyReport::Committed(_))
    ));
}

async fn create_notes(writable: &dyn Driver) {
    let mut session = writable.open_session().await.unwrap();
    for sql in [CREATE, SEED] {
        let done = run(&mut session, sql).await;
        assert_eq!(done.outcome.status, StatementStatus::Completed, "{sql}");
    }
}

#[tokio::test]
async fn postgres_refuses_writes_of_a_read_only_connection() {
    let database = TestDatabase::create().await;
    let writable = PostgresDriver::connect(database.config()).await.unwrap();
    let mut config = database.config();
    config.read_only = true;
    let locked = PostgresDriver::connect(config).await.unwrap();
    create_notes(writable.as_ref()).await;

    assert_every_connection_refuses(locked.as_ref(), writable.as_ref(), "public").await;
}

#[tokio::test]
async fn mysql_refuses_writes_of_a_read_only_connection() {
    let database = mysql::TestDatabase::create().await;
    let writable = MysqlDriver::connect(database.config()).await.unwrap();
    let mut config = database.config();
    config.read_only = true;
    let locked = MysqlDriver::connect(config).await.unwrap();
    create_notes(writable.as_ref()).await;

    assert_every_connection_refuses(locked.as_ref(), writable.as_ref(), &database.name).await;
}

#[tokio::test]
async fn sqlite_refuses_writes_of_a_read_only_connection() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("notes.sqlite");
    std::fs::File::create(&path).unwrap();
    let writable = SqliteDriver::connect(SqliteConfig::new(&path))
        .await
        .unwrap();
    create_notes(writable.as_ref()).await;
    let mut config = SqliteConfig::new(&path);
    config.read_only = true;
    let locked = SqliteDriver::connect(config).await.unwrap();

    assert_every_connection_refuses(locked.as_ref(), writable.as_ref(), "main").await;
}

fn read_only(mut settings: ConnectionSettings) -> ConnectionSettings {
    settings.read_only = true;
    settings
}

/// What a write in the tab ends with: the hint of its failed result.
async fn refused_in_tab(tab: &mut Tab, sql: &str) -> (bool, Option<String>) {
    let script = sql.to_owned();
    let events = tab
        .rig
        .ask(|request| dbased_commands::Command::Execute {
            parameters: dbased_commands::Parameters::AsWritten,
            request,
            tab: TAB,
            script,
            target: ExecuteTarget::All,
            confirmed: true,
        })
        .await;
    let replaced = events
        .iter()
        .any(|event| matches!(event, Event::SessionReplaced { .. }));
    let hint = events.iter().find_map(|event| match event {
        Event::ResultFinished { outcome, .. } if outcome.status == ResultStatus::Failed => {
            outcome.error.as_ref().and_then(|error| error.hint.clone())
        }
        _ => None,
    });
    let stopped = matches!(
        events.last(),
        Some(Event::ExecutionFinished {
            status: ExecutionStatus::StoppedOnError { .. },
            ..
        })
    );
    assert!(stopped, "{events:?}");
    (replaced, hint)
}

/// The setting reaches the drivers from the saved connection, and a session that replaces a
/// dead one is read only too.
#[tokio::test]
async fn a_saved_read_only_connection_stays_so_after_a_reconnect() {
    let postgres = TestDatabase::create().await;
    let mysql = mysql::TestDatabase::create().await;
    let subjects = [
        (
            ServerKind::Postgres,
            postgres.server.port,
            "postgres",
            &postgres.name,
        ),
        (ServerKind::MySql, mysql.server.port, "root", &mysql.name),
    ];
    for (kind, port, user, database) in subjects {
        let settings = read_only(server_settings(kind, port, user, database));
        let mut tab = Tab::open(settings, Some(PASSWORD), 0).await;
        let sentence = Some(CoreSentence::ReadOnlySetting.english().to_owned());
        let write = "CREATE TABLE never (id INTEGER)";

        let (replaced, hint) = refused_in_tab(&mut tab, write).await;
        assert_eq!((replaced, &hint), (false, &sentence), "{kind:?}");

        match kind {
            ServerKind::Postgres => {
                let mut admin = postgres.connection().await;
                sqlx::query(
                    "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
                     WHERE datname = current_database() AND pid <> pg_backend_pid()",
                )
                .execute(&mut admin)
                .await
                .unwrap();
            }
            ServerKind::MySql => kill_mysql_sessions(&mysql).await,
        }
        tokio::time::sleep(UNUSED).await;
        let (replaced, hint) = refused_in_tab(&mut tab, write).await;
        assert_eq!((replaced, &hint), (true, &sentence), "{kind:?}");
        tab.rig.close().await;
    }
}

async fn kill_mysql_sessions(database: &mysql::TestDatabase) {
    let mut admin = database.admin().await;
    let ids: Vec<u64> = sqlx::query_scalar(
        "SELECT CAST(ID AS UNSIGNED) FROM information_schema.PROCESSLIST \
         WHERE DB = ? AND ID <> CONNECTION_ID()",
    )
    .bind(&database.name)
    .fetch_all(&mut admin)
    .await
    .unwrap();
    for id in ids {
        let kill = sqlx::AssertSqlSafe(format!("KILL {id}"));
        sqlx::raw_sql(kill).execute(&mut admin).await.unwrap();
    }
}
