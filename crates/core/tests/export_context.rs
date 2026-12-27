#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

//! An export reads what its tab reads, or says why it cannot (docs/PROJECT.md 3.3).

mod support;

use dbased_commands::{
    Command, ConnectionId, CsvOptions, ErrorKind, Event, ExecuteTarget, ExportFormat, ServerKind,
    TabId,
};
use sqlx::Connection as _;
use support::browse::failure;
use support::rig::Rig;
use support::{PASSWORD, TestDatabase, mysql};

const TAB: TabId = TabId(1);

struct Tab {
    rig: Rig,
    connection: ConnectionId,
    directory: tempfile::TempDir,
    exports: u32,
}

impl Tab {
    async fn open(rig: Rig, connection: ConnectionId) -> Self {
        rig.send(Command::OpenTab {
            tab: TAB,
            connection,
        })
        .await;
        Self {
            rig,
            connection,
            directory: tempfile::tempdir().unwrap(),
            exports: 0,
        }
    }

    async fn run(&mut self, script: &str) {
        let events = self
            .rig
            .ask(|request| Command::Execute {
                parameters: dbased_commands::Parameters::AsWritten,
                request,
                tab: TAB,
                script: script.to_owned(),
                target: ExecuteTarget::All,
                confirmed: false,
            })
            .await;
        assert!(
            matches!(events.last(), Some(Event::ExecutionFinished { .. })),
            "{events:?}"
        );
    }

    /// The events of the export and, when it finished, what it wrote.
    async fn export(&mut self, sql: &str) -> (Vec<Event>, String) {
        self.exports += 1;
        let path = self.directory.path().join(format!("{}.csv", self.exports));
        let connection = self.connection;
        let target = path.clone();
        let events = self
            .rig
            .ask(|request| Command::Export {
                parameters: dbased_commands::Parameters::AsWritten,
                request,
                connection,
                tab: Some(TAB),
                sql: sql.to_owned(),
                path: target,
                format: ExportFormat::Csv(CsvOptions::default()),
                confirmed: false,
            })
            .await;
        let written = std::fs::read_to_string(path).unwrap_or_default();
        (events, written)
    }

    async fn assert_refused(&mut self, sql: &str, reason: &str) {
        let (events, written) = self.export(sql).await;
        let error = failure(&events);
        assert_eq!(error.kind, ErrorKind::Unsupported, "{error:?}");
        assert!(error.message.contains(reason), "{error:?}");
        assert_eq!(written, "");
    }
}

async fn postgres_tab(database: &TestDatabase) -> Tab {
    let mut admin = database.connection().await;
    sqlx::raw_sql(
        "CREATE SCHEMA other; \
         CREATE TABLE public.t (origin text); INSERT INTO public.t VALUES ('public'); \
         CREATE TABLE other.t (origin text); INSERT INTO other.t VALUES ('other')",
    )
    .execute(&mut admin)
    .await
    .unwrap();
    admin.close().await.ok();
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
    Tab::open(rig, connection).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_postgres_export_takes_the_tabs_search_path_and_time_zone() {
    let database = TestDatabase::create().await;
    let mut tab = postgres_tab(&database).await;
    tab.run("SET search_path TO other; SET timezone TO 'Asia/Tokyo'")
        .await;

    let (_, written) = tab
        .export("SELECT origin, current_setting('timezone') AS zone FROM t")
        .await;

    assert_eq!(written, "origin,zone\nother,Asia/Tokyo\n");
    tab.rig.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_postgres_export_refuses_what_its_session_cannot_see() {
    let database = TestDatabase::create().await;
    let mut tab = postgres_tab(&database).await;
    tab.run("CREATE TEMP TABLE t (origin text)").await;

    tab.assert_refused("SELECT origin FROM t", "temporary table")
        .await;
    tab.assert_refused("SELECT origin FROM pg_temp.t", "temporary table")
        .await;
    let (_, written) = tab.export("SELECT origin FROM other.t").await;
    assert_eq!(written, "origin\nother\n");

    tab.run("BEGIN; SELECT 1 / 0").await;
    tab.assert_refused("SELECT origin FROM other.t", "transaction has failed")
        .await;
    tab.rig.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mysql_export_takes_the_tabs_database() {
    let database = mysql::TestDatabase::create_without_tls().await;
    let other = format!("{}_other", database.name);
    database
        .setup(&[
            "CREATE TABLE t (origin VARCHAR(10))",
            "INSERT INTO t VALUES ('first')",
            &format!("CREATE DATABASE `{other}`"),
            &format!("CREATE TABLE `{other}`.t (origin VARCHAR(10))"),
            &format!("INSERT INTO `{other}`.t VALUES ('other')"),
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
    let mut tab = Tab::open(rig, connection).await;
    tab.run(&format!("USE `{other}`")).await;

    let (events, written) = tab.export("SELECT origin FROM t").await;

    assert_eq!(written, "origin\nother\n", "{events:?}");
    tab.rig.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sqlite_export_takes_the_attached_databases_and_not_the_temporary_tables() {
    let directory = tempfile::tempdir().unwrap();
    let main = directory.path().join("main.db");
    let other = directory.path().join("other.db");
    for path in [&main, &other] {
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true);
        let mut connection = sqlx::SqliteConnection::connect_with(&options)
            .await
            .unwrap();
        sqlx::raw_sql("CREATE TABLE seed (origin text); INSERT INTO seed VALUES ('seed')")
            .execute(&mut connection)
            .await
            .unwrap();
        connection.close().await.ok();
    }
    let mut rig = Rig::start().await;
    let connection = rig.connect_file(&main, false).await;
    let mut tab = Tab::open(rig, connection).await;
    // @NOTE: SQLite reads a Windows path as it is inside a literal.
    let attach = format!(
        "ATTACH DATABASE '{}' AS extra; CREATE TEMP TABLE scratch (n)",
        other.display()
    );
    tab.run(&attach).await;

    let (events, written) = tab.export("SELECT origin FROM extra.seed").await;
    assert_eq!(written, "origin\nseed\n", "{events:?}");
    tab.assert_refused("SELECT n FROM scratch", "temporary table")
        .await;
    tab.rig.close().await;
}
