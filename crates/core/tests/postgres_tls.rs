#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! A Postgres session over TLS closes, and closing it releases what it held.

mod support;

use std::time::Duration;

use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, CsvOptions, Endpoint, Event, ExecuteTarget,
    ExportFormat, ExportStatus, PasswordSource, PasswordUpdate, ServerEndpoint, ServerKind, TabId,
};
use dbased_core::drivers::postgres::PostgresDriver;
use dbased_core::{DriverFactory as _, RowSink, UserSql};
use secrecy::SecretString;
use sqlx::{Connection as _, PgConnection};
use support::rig::Rig;
use support::{PASSWORD, TestDatabase, run};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

/// Far above what a close takes and far below "never".
const PATIENCE: Duration = Duration::from_secs(20);
const TAB: TabId = TabId(1);

struct Service {
    rig: Rig,
    connection: ConnectionId,
}

async fn start(database: &TestDatabase) -> Service {
    let mut rig = Rig::start().await;
    let settings = ConnectionSettings {
        name: "tls".into(),
        endpoint: Endpoint::Server(ServerEndpoint {
            kind: ServerKind::Postgres,
            host: "127.0.0.1".into(),
            port: database.server.port,
            user: "postgres".into(),
            database: database.name.clone(),
            tls: database.tls_mode(),
            ca_file: None,
            ssh: None,
        }),
        environment: None,
        confirm_writes: false,
        transaction_mode: Default::default(),
        read_only: false,
    };
    let password = PasswordUpdate::Save(SecretString::from(PASSWORD));
    let connection = rig.save(settings, password).await;
    let connected = rig
        .ask(|request| Command::Connect {
            request,
            id: connection,
            password: PasswordSource::Saved,
            ssh_secret: PasswordSource::Saved,
        })
        .await;
    assert!(
        matches!(connected.last(), Some(Event::RequestCompleted { .. })),
        "{connected:?}"
    );
    Service { rig, connection }
}

impl Service {
    /// Leaves tab 1 idle inside a transaction that holds a lock on `items`.
    async fn lock_items_in_a_tab(&mut self, database: &TestDatabase) {
        let mut admin = database.connection().await;
        sqlx::raw_sql("CREATE TABLE items (id int PRIMARY KEY)")
            .execute(&mut admin)
            .await
            .unwrap();
        admin.close().await.ok();
        let connection = self.connection;
        self.rig
            .send(Command::OpenTab {
                tab: TAB,
                connection,
            })
            .await;
        let events = self
            .rig
            .ask(|request| Command::Execute {
                parameters: dbased_commands::Parameters::AsWritten,
                request,
                tab: TAB,
                script: "BEGIN; LOCK TABLE items".into(),
                target: ExecuteTarget::All,
                confirmed: false,
            })
            .await;
        assert!(
            matches!(events.last(), Some(Event::ExecutionFinished { .. })),
            "{events:?}"
        );
    }
}

/// Fails unless the lock on `items` is free.
async fn assert_items_unlocked(database: &TestDatabase) {
    let mut admin = database.connection().await;
    sqlx::raw_sql("SET lock_timeout = '10s'; BEGIN; LOCK TABLE items; ROLLBACK")
        .execute(&mut admin)
        .await
        .expect("the closed session released its lock");
    admin.close().await.ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_over_tls_closes() {
    let database = TestDatabase::create_tls().await;
    let driver = PostgresDriver::connect(database.config()).await.unwrap();
    let mut session = driver.open_session().await.unwrap();
    run(&mut session, "SELECT 1").await;

    timeout(PATIENCE, session.close())
        .await
        .expect("the session closes");
    timeout(PATIENCE, driver.close())
        .await
        .expect("the pool closes");
}

#[tokio::test(flavor = "multi_thread")]
async fn disconnect_releases_the_locks_of_an_open_transaction() {
    let database = TestDatabase::create_tls().await;
    let mut service = start(&database).await;
    service.lock_items_in_a_tab(&database).await;
    let connection = service.connection;

    let events = timeout(
        PATIENCE,
        service.rig.ask(|request| Command::Disconnect {
            request,
            id: connection,
        }),
    )
    .await
    .expect("the disconnect finishes");

    assert!(
        matches!(events.last(), Some(Event::RequestCompleted { .. })),
        "{events:?}"
    );
    assert_items_unlocked(&database).await;
    service.rig.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_a_tab_releases_the_locks_of_its_transaction() {
    let database = TestDatabase::create_tls().await;
    let mut service = start(&database).await;
    service.lock_items_in_a_tab(&database).await;

    service.rig.send(Command::CloseTab { tab: TAB }).await;
    timeout(
        PATIENCE,
        service
            .rig
            .until(|event| matches!(event, Event::TabClosed { .. })),
    )
    .await
    .expect("the tab closes");

    assert_items_unlocked(&database).await;
    service.rig.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shutdown_closes_every_session() {
    let database = TestDatabase::create_tls().await;
    let mut service = start(&database).await;
    service.lock_items_in_a_tab(&database).await;

    timeout(PATIENCE, service.rig.close())
        .await
        .expect("the Core stops");

    assert_items_unlocked(&database).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_export_over_tls_finishes() {
    let database = TestDatabase::create_tls().await;
    let mut service = start(&database).await;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("rows.csv");
    let connection = service.connection;
    let target = path.clone();

    let events = timeout(
        PATIENCE,
        service.rig.ask(|request| Command::Export {
            parameters: dbased_commands::Parameters::AsWritten,
            request,
            connection,
            tab: None,
            sql: "SELECT generate_series(1, 3) AS n".into(),
            path: target,
            format: ExportFormat::Csv(CsvOptions::default()),
            confirmed: false,
        }),
    )
    .await
    .expect("the export finishes");

    assert!(
        matches!(
            events.last(),
            Some(Event::ExportFinished {
                status: ExportStatus::Completed,
                rows_written: 3,
                ..
            })
        ),
        "{events:?}"
    );
    assert!(path.exists());
    service.rig.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_after_a_dropped_execute_does_not_let_the_statement_commit() {
    let database = TestDatabase::create_tls().await;
    let driver = PostgresDriver::connect(database.config()).await.unwrap();
    let mut session = driver.open_session().await.unwrap();
    run(&mut session, "CREATE TABLE late (id int)").await;
    {
        let (sink, _receiver) = RowSink::channel(8);
        let insert = UserSql::new("INSERT INTO late SELECT 1 FROM pg_sleep(5)");
        let executing = session.execute(insert, sink, CancellationToken::new());
        timeout(Duration::from_secs(1), executing)
            .await
            .expect_err("the statement is still running");
    }

    timeout(PATIENCE, session.close())
        .await
        .expect("the session closes");

    let mut admin = database.connection().await;
    wait_until_no_statement_runs(&mut admin).await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM late")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(count, 0);
    driver.close().await;
}

async fn wait_until_no_statement_runs(admin: &mut PgConnection) {
    let running = "SELECT count(*) FROM pg_stat_activity \
                   WHERE state = 'active' AND query LIKE 'INSERT INTO late%'";
    loop {
        let count: i64 = sqlx::query_scalar(running)
            .fetch_one(&mut *admin)
            .await
            .unwrap();
        if count == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
