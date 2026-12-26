#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Loading a result in portions (docs/PROJECT.md 26.1), through the Core on real servers.

mod support;

use std::time::Duration;

use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, Endpoint, Event, ExecuteTarget, ExecutionStatus,
    FileEndpoint, LimitKey, PasswordSource, PasswordUpdate, ResultId, ResultStatus, ServerEndpoint,
    ServerKind, SessionState, TabId, TlsMode, Value,
};
use secrecy::SecretString;
use sqlx::Connection as _;
use support::rig::Rig;
use support::{PASSWORD, mysql, sqlite};

const TAB: TabId = TabId(1);
const PORTION: u64 = 50;
/// Far more bytes than the sockets between client and server hold, so an unread result stays
/// open on the server.
const BIG_ROWS: u64 = 40_000;

struct Tab {
    rig: Rig,
    connection: ConnectionId,
}

/// What one `ResultFinished` said.
type Finished = (ResultStatus, u64);

fn finished(events: &[Event]) -> Vec<Finished> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::ResultFinished { outcome, .. } => Some((outcome.status, outcome.rows_received)),
            _ => None,
        })
        .collect()
}

fn replaced(events: &[Event]) -> bool {
    events
        .iter()
        .any(|event| matches!(event, Event::RowsReplaced { .. }))
}

fn pause_ended(events: &[Event]) -> bool {
    events
        .iter()
        .any(|event| matches!(event, Event::PauseEnded { .. }))
}

fn states(events: &[Event]) -> Vec<SessionState> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::SessionStateChanged { state, .. } => Some(*state),
            _ => None,
        })
        .collect()
}

fn first_result(events: &[Event]) -> ResultId {
    events
        .iter()
        .find_map(|event| match event {
            Event::ResultStarted { result, .. } => Some(*result),
            _ => None,
        })
        .expect("a result started")
}

impl Tab {
    async fn open(settings: ConnectionSettings, password: Option<&str>, pause: u64) -> Self {
        let mut rig = Rig::start().await;
        let changes = vec![
            (LimitKey::RowsPerQuery, PORTION),
            (LimitKey::PauseSeconds, pause),
        ];
        rig.ask(|request| Command::SetLimits { request, changes })
            .await;
        let connection = rig.save(settings, PasswordUpdate::Keep).await;
        let password = password.map_or(PasswordSource::Saved, |typed| {
            PasswordSource::Typed(SecretString::from(typed))
        });
        rig.ask(|request| Command::Connect {
            request,
            id: connection,
            password,
        })
        .await;
        rig.send(Command::OpenTab {
            tab: TAB,
            connection,
        })
        .await;
        Self { rig, connection }
    }

    async fn run(&mut self, script: &str) -> Vec<Event> {
        let script = script.to_owned();
        let events = self
            .rig
            .ask(|request| Command::Execute {
                request,
                tab: TAB,
                script,
                target: ExecuteTarget::All,
                confirmed: true,
            })
            .await;
        let done = matches!(
            events.last(),
            Some(Event::ExecutionFinished {
                status: ExecutionStatus::Completed,
                ..
            })
        );
        assert!(done, "{events:?}");
        events
    }

    async fn more(&mut self, result: ResultId, rows: Option<u64>) -> Vec<Event> {
        let events = self
            .rig
            .ask(|request| Command::LoadMore {
                request,
                tab: TAB,
                result,
                rows,
            })
            .await;
        let done = matches!(events.last(), Some(Event::RequestCompleted { .. }));
        assert!(done, "{events:?}");
        events
    }

    /// The first column of the rows `start..start + count`.
    async fn numbers(&self, result: ResultId, start: u64, count: u32) -> Vec<i64> {
        self.rig
            .send(Command::FetchRows {
                result,
                start,
                count,
            })
            .await;
        let events = self
            .rig
            .until(|event| matches!(event, Event::RowsWindow { .. }))
            .await;
        let Some(Event::RowsWindow { rows, .. }) = events.last() else {
            panic!("no window: {events:?}");
        };
        rows.iter()
            .map(|row| match row[0] {
                Value::Int(number) => number,
                ref other => panic!("not a number: {other:?}"),
            })
            .collect()
    }

    /// The first value of a one-row statement.
    async fn value(&mut self, sql: &str) -> i64 {
        let events = self.run(sql).await;
        self.numbers(first_result(&events), 0, 1).await[0]
    }

    async fn until_pause_ends(&self) -> Vec<Event> {
        self.rig
            .until(|event| matches!(event, Event::PauseEnded { .. }))
            .await
    }

    async fn disconnect(&mut self) -> Vec<Event> {
        let id = self.connection;
        self.rig
            .ask(|request| Command::Disconnect { request, id })
            .await
    }

    async fn close_tab(&mut self) -> Vec<Event> {
        self.rig.send(Command::CloseTab { tab: TAB }).await;
        self.rig
            .until(|event| matches!(event, Event::TabClosed { .. }))
            .await
    }
}

fn numbers_from(first: i64, count: i64) -> Vec<i64> {
    (first..first + count).collect()
}

fn server_settings(kind: ServerKind, port: u16, user: &str, database: &str) -> ConnectionSettings {
    ConnectionSettings {
        name: "portions".into(),
        endpoint: Endpoint::Server(ServerEndpoint {
            kind,
            host: "127.0.0.1".into(),
            port,
            user: user.into(),
            database: database.into(),
            tls: match kind {
                ServerKind::MySql => TlsMode::Require,
                ServerKind::Postgres => TlsMode::Disable,
            },
        }),
        environment: None,
        confirm_writes: false,
    }
}

async fn postgres_tab(pause: u64) -> (support::TestDatabase, Tab) {
    let database = support::TestDatabase::create().await;
    let mut admin = database.connection().await;
    sqlx::raw_sql(
        "CREATE TABLE big AS SELECT g AS n, repeat('x', 1000) AS filler \
         FROM generate_series(1, 40000) g",
    )
    .execute(&mut admin)
    .await
    .unwrap();
    admin.close().await.unwrap();
    let port = database.server.port;
    let settings = server_settings(ServerKind::Postgres, port, "postgres", &database.name);
    let tab = Tab::open(settings, Some(PASSWORD), pause).await;
    (database, tab)
}

async fn mysql_tab(pause: u64) -> (mysql::TestDatabase, Tab) {
    let database = mysql::TestDatabase::create().await;
    database.create_numbers(40_000).await;
    database
        .setup(&[
            "CREATE TABLE big (n INT NOT NULL PRIMARY KEY, filler VARCHAR(1000) NOT NULL)",
            "INSERT INTO big SELECT n, REPEAT('x', 1000) FROM nums",
        ])
        .await;
    let port = database.server.port;
    let settings = server_settings(ServerKind::MySql, port, "root", &database.name);
    let tab = Tab::open(settings, Some(mysql::PASSWORD), pause).await;
    (database, tab)
}

const BIG: &str = "SELECT n, filler FROM big ORDER BY n";

/// The next portions of one run hold the next rows, once each.
async fn reads_on(tab: &mut Tab) {
    let first = tab.run(BIG).await;
    assert_eq!(finished(&first), [(ResultStatus::Paused, PORTION)]);
    let result = first_result(&first);

    let second = tab.more(result, None).await;
    let third = tab.more(result, Some(200)).await;

    assert_eq!(finished(&second), [(ResultStatus::Paused, 100)]);
    assert_eq!(finished(&third), [(ResultStatus::Paused, 300)]);
    assert!(!replaced(&second) && !replaced(&third));
    assert_eq!(tab.numbers(result, 0, 100).await, numbers_from(1, 100));
    assert_eq!(tab.numbers(result, 100, 200).await, numbers_from(101, 200));

    let rest = tab.more(result, Some(100_000)).await;
    assert_eq!(finished(&rest), [(ResultStatus::Completed, BIG_ROWS)]);
    assert!(!replaced(&rest));
    let last = i64::try_from(BIG_ROWS).unwrap();
    assert_eq!(
        tab.numbers(result, BIG_ROWS - 100, 100).await,
        numbers_from(last - 99, 100)
    );
}

/// Each way of ending a pause outside a transaction.
async fn pause_ends_on_another_run(tab: &mut Tab) {
    let first = tab.run(BIG).await;
    let result = first_result(&first);

    let other = tab.run("SELECT 1").await;
    assert!(pause_ended(&other), "{other:?}");
    assert_eq!(finished(&other), [(ResultStatus::Completed, 1)]);

    let again = tab.more(result, None).await;
    assert!(replaced(&again), "{again:?}");
    assert_eq!(finished(&again), [(ResultStatus::Paused, 100)]);
    assert_eq!(tab.numbers(result, 0, 100).await, numbers_from(1, 100));
}

#[tokio::test]
async fn postgres_reads_the_next_portions_of_one_run() {
    let (_database, mut tab) = postgres_tab(120).await;

    reads_on(&mut tab).await;

    tab.rig.close().await;
}

#[tokio::test]
async fn mysql_reads_the_next_portions_of_one_run() {
    let (_database, mut tab) = mysql_tab(120).await;

    reads_on(&mut tab).await;

    tab.rig.close().await;
}

#[tokio::test]
async fn postgres_ends_a_pause_on_run_disconnect_and_close() {
    let (database, mut tab) = postgres_tab(120).await;
    pause_ends_on_another_run(&mut tab).await;

    // The result above is still open: disconnecting ends it.
    let disconnected = tab.disconnect().await;
    assert!(pause_ended(&disconnected), "{disconnected:?}");
    wait_until_no_backend_reads_big(&database).await;
    tab.rig.close().await;

    let (database, mut tab) = postgres_tab(120).await;
    tab.run(BIG).await;
    let closed = tab.close_tab().await;
    assert!(pause_ended(&closed), "{closed:?}");
    wait_until_no_backend_reads_big(&database).await;
    tab.rig.close().await;
}

#[tokio::test]
async fn mysql_ends_a_pause_on_run_disconnect_and_close() {
    let (_database, mut tab) = mysql_tab(120).await;
    pause_ends_on_another_run(&mut tab).await;

    let disconnected = tab.disconnect().await;
    assert!(pause_ended(&disconnected), "{disconnected:?}");
    tab.rig.close().await;

    let (_database, mut tab) = mysql_tab(120).await;
    tab.run(BIG).await;
    let closed = tab.close_tab().await;
    assert!(pause_ended(&closed), "{closed:?}");
    tab.rig.close().await;
}

/// Backends of this database still running the big select; blocked on the client while paused.
async fn backends_reading_big(database: &support::TestDatabase) -> Vec<String> {
    let mut admin = database.admin().await;
    sqlx::query_scalar(
        "SELECT coalesce(wait_event, '') FROM pg_stat_activity \
         WHERE datname = $1 AND state = 'active' AND query LIKE '%FROM big ORDER BY%'",
    )
    .bind(&database.name)
    .fetch_all(&mut admin)
    .await
    .unwrap()
}

async fn wait_until_no_backend_reads_big(database: &support::TestDatabase) {
    for _ in 0..100 {
        if backends_reading_big(database).await.is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the statement is still running");
}

#[tokio::test]
async fn postgres_stops_reading_and_lets_an_alter_table_go_on_after_the_time_limit() {
    let (database, mut tab) = postgres_tab(5).await;
    tab.run(BIG).await;
    // The server waits to write: nothing reads, so nothing piles up here.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(backends_reading_big(&database).await, ["ClientWrite"]);
    let mut admin = database.connection().await;

    let altering = sqlx::raw_sql("ALTER TABLE big ADD COLUMN extra int").execute(&mut admin);
    let (altered, ended) = tokio::join!(altering, tab.until_pause_ends());

    altered.unwrap();
    assert!(pause_ended(&ended));
    assert_eq!(tab.value("SELECT 7").await, 7);
    tab.rig.close().await;
}

#[tokio::test]
async fn mysql_stops_reading_and_lets_an_alter_table_go_on_after_the_time_limit() {
    let (database, mut tab) = mysql_tab(5).await;
    tab.run(BIG).await;
    let mut admin = database.connection().await;

    let altering = sqlx::raw_sql("ALTER TABLE big ADD COLUMN extra int").execute(&mut admin);
    let (altered, ended) = tokio::join!(altering, tab.until_pause_ends());

    altered.unwrap();
    assert!(pause_ended(&ended));
    assert_eq!(tab.value("SELECT 7").await, 7);
    tab.rig.close().await;
}

/// The user's transaction survives a pause that ends by another run and by the time limit.
async fn transaction_survives(tab: &mut Tab, begin: &str) {
    tab.run(begin).await;
    tab.run("INSERT INTO kept VALUES (1)").await;

    tab.run(BIG).await;
    assert_eq!(tab.value("SELECT count(*) FROM kept").await, 1);

    let paused = tab.run(BIG).await;
    let ended = tab.until_pause_ends().await;
    assert!(
        !states(&ended).contains(&SessionState::TransactionAborted),
        "{ended:?}"
    );
    assert_eq!(tab.value("SELECT count(*) FROM kept").await, 1);

    let again = tab.more(first_result(&paused), None).await;
    assert!(replaced(&again), "{again:?}");
    tab.run("COMMIT").await;
}

#[tokio::test]
async fn postgres_keeps_the_users_transaction_through_the_end_of_a_pause() {
    let (database, mut tab) = postgres_tab(5).await;
    let mut admin = database.connection().await;
    sqlx::raw_sql("CREATE TABLE kept (n int)")
        .execute(&mut admin)
        .await
        .unwrap();

    transaction_survives(&mut tab, "BEGIN").await;

    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM kept")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(kept, 1);
    tab.rig.close().await;
}

#[tokio::test]
async fn mysql_keeps_the_users_transaction_through_the_end_of_a_pause() {
    let (database, mut tab) = mysql_tab(5).await;
    database.setup(&["CREATE TABLE kept (n int)"]).await;

    transaction_survives(&mut tab, "START TRANSACTION").await;

    let mut admin = database.connection().await;
    let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM kept")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(kept, 1);
    tab.rig.close().await;
}

#[tokio::test]
async fn mysql_waits_past_the_servers_net_write_timeout() {
    let (database, mut tab) = mysql_tab(60).await;
    let mut admin = database.admin().await;
    // @NOTE: only the session of a new tab takes it, before raising its own.
    sqlx::raw_sql("SET GLOBAL net_write_timeout = 2")
        .execute(&mut admin)
        .await
        .unwrap();
    let first = tab.run(BIG).await;
    sqlx::raw_sql("SET GLOBAL net_write_timeout = DEFAULT")
        .execute(&mut admin)
        .await
        .unwrap();
    let result = first_result(&first);

    tokio::time::sleep(Duration::from_secs(8)).await;
    let rest = tab.more(result, Some(100_000)).await;

    assert!(!replaced(&rest), "the pause was dropped: {rest:?}");
    assert_eq!(finished(&rest), [(ResultStatus::Completed, BIG_ROWS)]);
    tab.rig.close().await;
}

#[tokio::test]
async fn mysql_counts_a_dropped_session_as_an_ended_pause() {
    let (database, mut tab) = mysql_tab(120).await;
    let session = tab.value("SELECT CONNECTION_ID()").await;
    let first = tab.run(BIG).await;
    let result = first_result(&first);
    let mut admin = database.admin().await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("KILL {session}")))
        .execute(&mut admin)
        .await
        .unwrap();

    // Some rows may still be waiting in the sockets; all of them cannot be.
    let rest = tab.more(result, Some(100_000)).await;

    assert!(pause_ended(&rest) && replaced(&rest), "{rest:?}");
    assert_eq!(finished(&rest), [(ResultStatus::Completed, BIG_ROWS)]);
    assert_eq!(tab.numbers(result, 0, 100).await, numbers_from(1, 100));
    tab.rig.close().await;
}

#[tokio::test]
async fn postgres_runs_writes_to_their_end_and_closes_results_that_are_not_last() {
    let (_database, mut tab) = postgres_tab(120).await;

    let events = tab
        .run(
            "CREATE TEMP TABLE copied (n int);\
             INSERT INTO copied SELECT generate_series(1, 120) RETURNING n;\
             SELECT n FROM copied ORDER BY n;\
             SELECT n FROM copied ORDER BY n LIMIT 50",
        )
        .await;

    let expected = [
        (ResultStatus::Completed, 0),
        (ResultStatus::Completed, 120),
        (ResultStatus::MoreRows, PORTION),
        (ResultStatus::Completed, PORTION),
    ];
    assert_eq!(finished(&events), expected);
    let closed = ResultId {
        statement: 2,
        ..first_result(&events)
    };
    let again = tab.more(closed, None).await;
    assert!(replaced(&again), "{again:?}");
    assert_eq!(finished(&again), [(ResultStatus::Paused, 100)]);
    assert_eq!(tab.numbers(closed, 0, 100).await, numbers_from(1, 100));
    tab.rig.close().await;
}

#[tokio::test]
async fn sqlite_closes_at_the_portion_and_runs_again() {
    let database = sqlite::Database::create().await;
    let settings = ConnectionSettings {
        name: "sqlite".into(),
        endpoint: Endpoint::File(FileEndpoint {
            path: database.path.clone(),
            read_only: false,
        }),
        environment: None,
        confirm_writes: false,
    };
    let mut tab = Tab::open(settings, None, 120).await;
    tab.run(
        "CREATE TABLE nums (n INTEGER PRIMARY KEY);\
         WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < 5000) \
         INSERT INTO nums SELECT n FROM s",
    )
    .await;

    let first = tab.run("SELECT n FROM nums ORDER BY n").await;
    assert_eq!(finished(&first), [(ResultStatus::MoreRows, PORTION)]);
    // Nothing holds the file: another connection writes at once.
    let path = database.path.clone();
    let mut writer = sqlx::SqliteConnection::connect_with(
        &sqlx::sqlite::SqliteConnectOptions::new()
            .filename(path)
            .busy_timeout(Duration::ZERO),
    )
    .await
    .unwrap();
    sqlx::raw_sql("INSERT INTO nums VALUES (9000)")
        .execute(&mut writer)
        .await
        .unwrap();
    writer.close().await.unwrap();

    let result = first_result(&first);
    let second = tab.more(result, None).await;

    assert!(replaced(&second), "{second:?}");
    assert_eq!(finished(&second), [(ResultStatus::MoreRows, 100)]);
    assert_eq!(tab.numbers(result, 0, 100).await, numbers_from(1, 100));
    let ends_exactly = tab.run("SELECT n FROM nums ORDER BY n LIMIT 50").await;
    assert_eq!(
        finished(&ends_exactly),
        [(ResultStatus::Completed, PORTION)]
    );
    tab.rig.close().await;
}
