#![allow(clippy::unwrap_used, clippy::expect_used)]

//! The same scenario scripts against `FakeCore` and the real Core, compared by event shape
//! (docs/PROJECT.md 11.4, 11.5 step 5, 12.12). The real Core runs with a scripted driver and
//! with SQLite here and, under the `integration` feature, with Postgres.

mod support;

use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use dbased_commands::fake::FakeCore;
use dbased_commands::fake::contract::{check_execution_order, check_one_terminal, event_shape};
use dbased_commands::{
    BrowseId, ChangeSet, ColumnMeta, Command, ConnectionId, ConnectionSettings, CsvOptions,
    Endpoint, Event, ExecuteTarget, ExportFormat, FileEndpoint, FolderId, KeyMode, MetadataNode,
    ObjectNames, PasswordSource, PasswordUpdate, RequestId, SavedEditor, SavedTab, SavedTabId,
    SavedText, ServerEndpoint, ServerKind, SessionLayout, SettingValue, SettingsTable, TabId,
    TableName, TlsMode, Value, bridge,
};
use dbased_core::{
    CancelHandle, Canceller, Column, ConnectOptions, CoreError, DatabaseErrorInfo, Driver,
    DriverConnector, Routine, RowSink, RowSinkMessage, Schema, Session, SessionHealth, SessionId,
    StatementOutcome, StatementStatus, TableRef, UserSql, ViewRef,
};
use secrecy::SecretString;
use tokio_util::sync::CancellationToken;

use support::PASSWORD;
use support::rig::Rig;

const TAB: TabId = TabId(1);
/// The FakeCore connections a real Core is compared with.
const FAKE_SERVER: ConnectionId = ConnectionId(1);
const FAKE_SQLITE: ConnectionId = ConnectionId(3);

/// One statement of a scenario; each backend renders it in its own dialect.
#[derive(Clone, Copy)]
enum Step {
    Select(u64),
    Fail,
    Sleep,
    Begin,
    Commit,
    Rollback,
    CreateTable,
    SetSearchPath,
}

#[derive(Clone, Copy, PartialEq)]
enum Flavor {
    Fake,
    Scripted,
    Sqlite,
    #[cfg(feature = "integration")]
    Postgres,
}

impl Flavor {
    fn has_search_path(self) -> bool {
        !matches!(self, Flavor::Fake | Flavor::Sqlite)
    }
}

fn render(steps: &[Step], flavor: Flavor) -> String {
    let statements: Vec<String> = steps
        .iter()
        .map(|step| match (step, flavor) {
            (Step::Begin, _) => "begin".to_owned(),
            (Step::Commit, _) => "commit".to_owned(),
            (Step::CreateTable, _) => "create table contract_table (id integer)".to_owned(),
            (Step::Rollback, _) => "rollback".to_owned(),
            (Step::SetSearchPath, _) => "set search_path to public".to_owned(),
            (Step::Select(rows), Flavor::Fake | Flavor::Scripted) => format!("select {rows}"),
            (Step::Fail, Flavor::Fake | Flavor::Scripted) => "fail".to_owned(),
            (Step::Sleep, Flavor::Fake | Flavor::Scripted) => "sleep".to_owned(),
            // @NOTE: the outer limit also covers a request for no rows at all.
            (Step::Select(rows), Flavor::Sqlite) => format!(
                "with recursive c(value) as (select 1 union all select value + 1 from c) \
                 select value from c limit {rows}"
            ),
            (Step::Fail, Flavor::Sqlite) => "select * from table_that_does_not_exist".to_owned(),
            // @NOTE: SQLite cannot sleep, so this burns CPU until it is interrupted.
            (Step::Sleep, Flavor::Sqlite) => {
                "with recursive c(value) as (select 1 union all select value + 1 from c) \
                 select max(value) from c"
                    .to_owned()
            }
            #[cfg(feature = "integration")]
            (Step::Select(rows), Flavor::Postgres) => {
                format!("select value from generate_series(1, {rows}) as value")
            }
            #[cfg(feature = "integration")]
            (Step::Fail, Flavor::Postgres) => "select * from table_that_does_not_exist".to_owned(),
            #[cfg(feature = "integration")]
            (Step::Sleep, Flavor::Postgres) => "select pg_sleep(60)".to_owned(),
        })
        .collect();
    statements.join("; ")
}

// @NOTE: the scripted driver picks its behavior from the statement text, like the fake's cues.

const CONTRACT_TABLE: &str = "contract_table";

struct ScriptedConnector;

#[async_trait]
impl DriverConnector for ScriptedConnector {
    async fn connect(
        &self,
        _settings: &ConnectionSettings,
        _password: Option<SecretString>,
        _options: ConnectOptions,
    ) -> Result<Arc<dyn Driver>, CoreError> {
        Ok(Arc::new(ScriptedDriver))
    }
}

struct ScriptedDriver;

#[async_trait]
impl Driver for ScriptedDriver {
    async fn open_session(&self) -> Result<Box<dyn Session>, CoreError> {
        Ok(Box::new(ScriptedSession::default()))
    }
    async fn open_export_session(&self) -> Result<Box<dyn Session>, CoreError> {
        self.open_session().await
    }
    async fn list_schemas(&self) -> Result<Vec<Schema>, CoreError> {
        Ok(Vec::new())
    }
    async fn list_tables(&self, _schema: &str) -> Result<Vec<TableRef>, CoreError> {
        Ok(Vec::new())
    }
    async fn list_columns(&self, table: &TableRef) -> Result<Vec<Column>, CoreError> {
        if table.name != CONTRACT_TABLE {
            return Ok(Vec::new());
        }
        Ok(vec![Column {
            name: "id".into(),
            data_type: "integer".into(),
            nullable: true,
        }])
    }
    async fn list_views(&self, _schema: &str) -> Result<Vec<ViewRef>, CoreError> {
        Ok(Vec::new())
    }
    async fn list_routines(&self, _schema: &str) -> Result<Vec<Routine>, CoreError> {
        Ok(Vec::new())
    }
    async fn object_names(&self, _limit: usize) -> Result<ObjectNames, CoreError> {
        Ok(ObjectNames::default())
    }
    async fn close(&self) {}
}

struct NoCancel;

#[async_trait]
impl Canceller for NoCancel {
    async fn cancel_backend(&self, _backend: SessionId) -> Result<(), CoreError> {
        Ok(())
    }
}

#[derive(Default)]
struct ScriptedSession {
    in_transaction: bool,
    /// A statement failed inside the block, as Postgres counts it.
    aborted: bool,
}

fn outcome(status: StatementStatus, rows: u64) -> StatementOutcome {
    StatementOutcome {
        status,
        rows_received: rows,
        rows_affected: None,
        partial: false,
        server_error: None,
        cancel_error: None,
        extra_statements_discarded: false,
        transaction_rolled_back: false,
        session: SessionHealth::Healthy,
    }
}

fn value_column() -> Vec<ColumnMeta> {
    vec![ColumnMeta {
        name: "n".into(),
        type_name: "int8".into(),
        nullable: Some(false),
    }]
}

#[async_trait]
impl Session for ScriptedSession {
    fn session_id(&self) -> SessionId {
        SessionId(1)
    }

    fn cancel_handle(&self) -> CancelHandle {
        CancelHandle::new(SessionId(1), Arc::new(NoCancel))
    }

    async fn execute(
        &mut self,
        sql: UserSql,
        sink: RowSink,
        token: CancellationToken,
    ) -> Result<StatementOutcome, CoreError> {
        let text = sql.as_str().to_owned();
        let mut words = text.split_whitespace();
        let result = match words.next().unwrap_or("") {
            "select" => {
                let rows: u64 = words.next().and_then(|word| word.parse().ok()).unwrap_or(1);
                sink.send(RowSinkMessage::Columns(value_column()))
                    .await
                    .unwrap();
                for number in 0..rows {
                    let row = vec![Value::Int(i64::try_from(number).unwrap())];
                    sink.send(RowSinkMessage::Row(row)).await.unwrap();
                }
                outcome(StatementStatus::Completed, rows)
            }
            "fail" => {
                sink.send(RowSinkMessage::Columns(Vec::new()))
                    .await
                    .unwrap();
                let mut failed = outcome(StatementStatus::Failed, 0);
                failed.server_error = Some(DatabaseErrorInfo {
                    sqlstate: "42601".into(),
                    message: "syntax error".into(),
                    detail: None,
                    hint: None,
                    position: Some(1),
                });
                failed
            }
            "begin" | "commit" | "rollback" | "create" | "set" => {
                self.in_transaction = text.starts_with("begin");
                self.aborted = false;
                sink.send(RowSinkMessage::Columns(Vec::new()))
                    .await
                    .unwrap();
                outcome(StatementStatus::Completed, 0)
            }
            _ => {
                sink.send(RowSinkMessage::Columns(Vec::new()))
                    .await
                    .unwrap();
                token.cancelled().await;
                let mut cancelled = outcome(StatementStatus::Cancelled, 0);
                cancelled.partial = true;
                cancelled
            }
        };
        let mut result = result;
        if self.in_transaction {
            self.aborted |= result.status == StatementStatus::Failed;
            result.session = if self.aborted {
                SessionHealth::TransactionAborted
            } else {
                SessionHealth::InTransaction
            };
        }
        sink.send(RowSinkMessage::Outcome(result.clone()))
            .await
            .unwrap();
        Ok(result)
    }

    async fn search_path(&mut self) -> Result<Option<Vec<String>>, CoreError> {
        Ok(Some(vec!["public".to_owned()]))
    }

    async fn health_check(&mut self) -> Result<SessionHealth, CoreError> {
        Ok(SessionHealth::Healthy)
    }

    async fn close(self: Box<Self>) {}
}

struct Harness {
    rig: Rig,
    flavor: Flavor,
    connection: ConnectionId,
    /// Whether `ResultStarted` of the cancelled statement arrived before the cancel was sent.
    started_before_cancel: bool,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl DerefMut for Harness {
    fn deref_mut(&mut self) -> &mut Rig {
        &mut self.rig
    }
}

impl Harness {
    async fn fake(connection: ConnectionId) -> Self {
        let (ui, link) = bridge(256, 1024);
        let task = tokio::spawn(FakeCore::new().serve(link));
        let rig = Rig::from_parts(ui, task, None);
        rig.expect_connections_changed().await;
        Self::assemble(Flavor::Fake, rig, connection).await
    }

    async fn real(
        flavor: Flavor,
        connector: Arc<dyn DriverConnector>,
        settings: ConnectionSettings,
    ) -> Self {
        let mut rig = Rig::start_with(connector).await;
        // @NOTE: saved so that running connects on its own (11.2); a file has no password.
        let password = if settings.needs_password() {
            PasswordUpdate::Save(SecretString::from(PASSWORD))
        } else {
            PasswordUpdate::Keep
        };
        let connection = rig.save(settings, password).await;
        Self::assemble(flavor, rig, connection).await
    }

    async fn scripted() -> Self {
        let settings = ConnectionSettings {
            name: "scripted".into(),
            endpoint: Endpoint::Server(ServerEndpoint {
                kind: ServerKind::Postgres,
                host: "127.0.0.1".into(),
                port: 5432,
                user: "u".into(),
                database: "d".into(),
                tls: TlsMode::Disable,
                ca_file: None,
                ssh: None,
            }),
            environment: None,
            confirm_writes: false,
            transaction_mode: Default::default(),
            read_only: false,
        };
        Self::real(Flavor::Scripted, Arc::new(ScriptedConnector), settings).await
    }

    async fn sqlite(path: std::path::PathBuf) -> Self {
        let settings = ConnectionSettings {
            name: "sqlite".into(),
            endpoint: Endpoint::File(FileEndpoint { path }),
            environment: None,
            confirm_writes: false,
            transaction_mode: Default::default(),
            read_only: false,
        };
        Self::real(
            Flavor::Sqlite,
            Arc::new(dbased_core::DefaultConnector),
            settings,
        )
        .await
    }

    async fn assemble(flavor: Flavor, rig: Rig, connection: ConnectionId) -> Self {
        let harness = Self {
            rig,
            flavor,
            connection,
            started_before_cancel: false,
        };
        harness.open_tab().await;
        harness
    }

    async fn load_schemas(&self, request: RequestId) -> Vec<Event> {
        self.send(Command::LoadChildren {
            request,
            connection: self.connection,
            node: MetadataNode::Connection,
        })
        .await;
        self.until_terminal(request).await
    }

    async fn load_names(&mut self, connection: ConnectionId) -> Vec<Event> {
        let request = self.request_id();
        self.send(Command::LoadObjectNames {
            request,
            connection,
        })
        .await;
        let events = self.until_terminal(request).await;
        check_one_terminal(&events, request).unwrap();
        events
    }

    async fn load_columns(&mut self, connection: ConnectionId, names: &[&str]) -> Vec<Event> {
        let schema = match self.flavor {
            Flavor::Sqlite => "main",
            _ => "public",
        };
        // @NOTE: the fake's SQLite connection calls its schema `main` too.
        let schema = if connection == FAKE_SQLITE {
            "main"
        } else {
            schema
        };
        let tables = names
            .iter()
            .map(|name| TableName {
                schema: schema.to_owned(),
                name: (*name).to_owned(),
            })
            .collect();
        let request = self.request_id();
        self.send(Command::LoadColumns {
            request,
            connection,
            tables,
        })
        .await;
        let events = self.until_terminal(request).await;
        check_one_terminal(&events, request).unwrap();
        events
    }

    async fn open_tab(&self) {
        self.send(Command::OpenTab {
            tab: TAB,
            connection: self.connection,
        })
        .await;
    }

    async fn start(&mut self, steps: &[Step], target: ExecuteTarget) -> RequestId {
        let request = self.request_id();
        self.send(Command::Execute {
            parameters: dbased_commands::Parameters::AsWritten,
            request,
            tab: TAB,
            script: render(steps, self.flavor),
            target,
            confirmed: false,
        })
        .await;
        request
    }

    /// Runs the script to its terminal event.
    async fn run(&mut self, steps: &[Step]) -> Vec<Event> {
        let request = self.start(steps, ExecuteTarget::All).await;
        let events = self.until_terminal(request).await;
        check_one_terminal(&events, request).unwrap();
        check_execution_order(&events).unwrap();
        events
    }

    /// Starts the script, lets it get going, cancels it and returns every event up to the end.
    async fn run_and_cancel(&mut self, steps: &[Step]) -> Vec<Event> {
        let request = self.start(steps, ExecuteTarget::All).await;
        let mut seen = Vec::new();
        loop {
            let event = self.next_event().await;
            let started = matches!(event, Event::ExecutionStarted { .. });
            seen.push(event);
            if started {
                break;
            }
        }
        // @NOTE: the real session needs a moment to be running before a cancel can reach it.
        tokio::time::sleep(Duration::from_millis(300)).await;
        while let Ok(event) = self.link.events.try_recv() {
            seen.push(event);
        }
        self.started_before_cancel = seen
            .iter()
            .any(|event| matches!(event, Event::ResultStarted { .. }));
        self.send(Command::Cancel { tab: TAB, request }).await;
        seen.extend(self.until_terminal(request).await);
        check_one_terminal(&seen, request).unwrap();
        check_execution_order(&seen).unwrap();
        seen
    }

    async fn shutdown(self) {
        self.rig.close().await;
    }
}

/// Shapes without the progress events, which are coalesced or dropped by design (11.1), and
/// without `MetadataInvalidated`: the scenarios' `fail` and `sleep` are cues the fake does not
/// treat as SQL, while a real Core must treat unknown text as a possible change (4.2).
fn shapes(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter(|event| {
            !matches!(
                event,
                Event::ResultProgress { .. } | Event::MetadataInvalidated { .. }
            )
        })
        .map(event_shape)
        .collect()
}

#[derive(Clone, Copy, Debug)]
enum Scenario {
    SelectRows,
    SelectNothing,
    Fail,
    SleepAndCancel,
    MultiStatement,
    ConnectOnExecute,
    ExpandDisconnected,
    Transaction,
    ObjectNames,
    Columns,
}

const SCENARIOS: [Scenario; 10] = [
    Scenario::SelectRows,
    Scenario::SelectNothing,
    Scenario::Fail,
    Scenario::SleepAndCancel,
    Scenario::MultiStatement,
    Scenario::ConnectOnExecute,
    Scenario::ExpandDisconnected,
    Scenario::Transaction,
    // @NOTE: after `Transaction`, which leaves the connection closed.
    Scenario::ObjectNames,
    // @NOTE: needs the connection `ObjectNames` leaves open.
    Scenario::Columns,
];

async fn play(rig: &mut Harness, scenario: Scenario) -> Vec<String> {
    match scenario {
        Scenario::SelectRows => shapes(&rig.run(&[Step::Select(3)]).await),
        Scenario::SelectNothing => shapes(&rig.run(&[Step::Select(0)]).await),
        Scenario::Fail => {
            let steps = [Step::Select(1), Step::Fail, Step::Select(2)];
            shapes(&rig.run(&steps).await)
        }
        Scenario::SleepAndCancel => {
            let events = rig.run_and_cancel(&[Step::Sleep]).await;
            shapes(&events)
        }
        Scenario::MultiStatement => {
            let steps = [Step::Select(1), Step::Select(2), Step::Select(3)];
            shapes(&rig.run(&steps).await)
        }
        Scenario::ConnectOnExecute => {
            // @NOTE: the tab is on a disconnected connection, so the first run connects it
            // and the second must not repeat the connect events.
            let mut first = shapes(&rig.run(&[Step::Select(1)]).await);
            first.push("--".to_owned());
            first.extend(shapes(&rig.run(&[Step::Select(1)]).await));
            first
        }
        Scenario::ExpandDisconnected => {
            let request = rig.request_id();
            rig.send(Command::Disconnect {
                request,
                id: rig.connection,
            })
            .await;
            rig.until_terminal(request).await;
            let request = rig.request_id();
            let refused = rig.load_schemas(request).await;
            let connect = rig.request_id();
            rig.send(Command::Connect {
                request: connect,
                id: rig.connection,
                password: PasswordSource::Saved,
                ssh_secret: PasswordSource::Saved,
            })
            .await;
            // @NOTE: sent without waiting for the connect, as the explorer does.
            let request = rig.request_id();
            let loaded = rig.load_schemas(request).await;
            let mut all = shapes(&refused);
            all.push("--".to_owned());
            all.extend(shapes(&loaded));
            all
        }
        Scenario::Transaction => {
            let mut all = Vec::new();
            for steps in [
                &[Step::Begin, Step::Select(1), Step::Commit][..],
                &[Step::Begin, Step::Fail],
                &[Step::Rollback],
                &[Step::Begin],
            ] {
                all.extend(shapes(&rig.run(steps).await));
                all.push("--".to_owned());
            }
            // @NOTE: disconnecting rolls the last one back and says so.
            let request = rig.request_id();
            rig.send(Command::Disconnect {
                request,
                id: rig.connection,
            })
            .await;
            all.extend(shapes(&rig.until_terminal(request).await));
            all
        }
        Scenario::ObjectNames => {
            let connection = rig.connection;
            let mut all = shapes(&rig.load_names(connection).await);
            all.push("--".to_owned());
            all.extend(shapes(&rig.load_names(ConnectionId(99)).await));
            let request = rig.request_id();
            rig.send(Command::Connect {
                request,
                id: connection,
                password: PasswordSource::Saved,
                ssh_secret: PasswordSource::Saved,
            })
            .await;
            rig.until_terminal(request).await;
            all.push("--".to_owned());
            all.extend(shapes(&rig.load_names(connection).await));
            all
        }
        Scenario::Columns => {
            let connection = rig.connection;
            let mut all = shapes(&rig.run(&[Step::CreateTable]).await);
            all.push("--".to_owned());
            let asked = [CONTRACT_TABLE, "no_such_table", CONTRACT_TABLE];
            all.extend(shapes(&rig.load_columns(connection, &asked).await));
            all.extend(shapes(&rig.load_columns(connection, &[]).await));
            all.extend(shapes(&rig.load_columns(ConnectionId(99), &asked).await));
            all
        }
    }
}

async fn fetch_window(rig: &mut Harness) -> (u64, usize) {
    let events = rig.run(&[Step::Select(5)]).await;
    let result = events
        .iter()
        .find_map(|event| match event {
            Event::ResultFinished { result, .. } => Some(*result),
            _ => None,
        })
        .expect("a finished result");
    rig.send(Command::FetchRows {
        result,
        start: 1,
        count: 3,
        whole: true,
    })
    .await;
    loop {
        if let Event::RowsWindow { start, rows, .. } = rig.next_event().await {
            return (start, rows.len());
        }
    }
}

/// Differences the doc allows between the fake and a real driver, applied to the real side.
/// None for the scripted driver: it follows the `Session` contract exactly.
fn tolerate(flavor: Flavor, shapes: Vec<String>) -> Vec<String> {
    match flavor {
        Flavor::Fake | Flavor::Scripted | Flavor::Sqlite => shapes,
        #[cfg(feature = "integration")]
        Flavor::Postgres => shapes,
    }
}

async fn compare(real_flavor: Flavor, mut real: Harness, mut fake: Harness) {
    let mut failures = Vec::new();
    for scenario in SCENARIOS {
        let fake_shapes = play(&mut fake, scenario).await;
        let real_shapes = tolerate(real_flavor, play(&mut real, scenario).await);
        if fake_shapes != real_shapes {
            failures.push(format!(
                "{scenario:?}\n  fake: {fake_shapes:#?}\n  real: {real_shapes:#?}"
            ));
        }
    }
    let fake_window = fetch_window(&mut fake).await;
    let real_window = fetch_window(&mut real).await;
    // @NOTE: only these flavors have a search path to set; SQLite rejects the statement.
    if real_flavor.has_search_path() {
        let fake_path = shapes(&fake.run(&[Step::SetSearchPath]).await);
        let real_path = shapes(&real.run(&[Step::SetSearchPath]).await);
        if fake_path != real_path {
            failures.push(format!(
                "SearchPath\n  fake: {fake_path:#?}\n  real: {real_path:#?}"
            ));
        }
    }
    if fake_window != real_window {
        failures.push(format!(
            "FetchRows window\n  fake: {fake_window:?}\n  real: {real_window:?}"
        ));
    }
    // @NOTE: the Postgres driver sends Columns with the first row, so a slow statement has no
    // ResultStarted until it produces a row or ends; the fake announces it at once. Known drift.
    let allowed_late_start = !matches!(real_flavor, Flavor::Scripted | Flavor::Sqlite);
    if fake.started_before_cancel != real.started_before_cancel
        && !(allowed_late_start && fake.started_before_cancel && !real.started_before_cancel)
    {
        failures.push(format!(
            "ResultStarted before cancel\n  fake: {}\n  real: {}",
            fake.started_before_cancel, real.started_before_cancel
        ));
    }
    fake.shutdown().await;
    real.shutdown().await;
    assert!(failures.is_empty(), "drift:\n{}", failures.join("\n"));
}

#[tokio::test]
async fn the_scripted_core_matches_the_fake() {
    let fake = Harness::fake(FAKE_SERVER).await;
    compare(Flavor::Scripted, Harness::scripted().await, fake).await;
}

#[tokio::test]
async fn the_sqlite_core_matches_the_fake() {
    let directory = tempfile::tempdir().unwrap();
    // @NOTE: an empty file is an empty database, and the Core never creates one on connect.
    let path = directory.path().join("contract.db");
    std::fs::File::create(&path).unwrap();
    let real = Harness::sqlite(path).await;
    compare(Flavor::Sqlite, real, Harness::fake(FAKE_SQLITE).await).await;
}

/// The guard of 16.5: every command that runs SQL is refused, and nothing runs.
#[tokio::test]
async fn the_sqlite_core_refuses_unconfirmed_writes_like_the_fake() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("guard.db");
    std::fs::File::create(&database).unwrap();
    let csv = directory.path().join("export.csv");
    let mut real = Rig::start().await;
    let settings = ConnectionSettings {
        confirm_writes: true,
        transaction_mode: Default::default(),
        ..ConnectionSettings::new("guard", Endpoint::File(FileEndpoint { path: database }))
    };
    let connection = real.save(settings, PasswordUpdate::Keep).await;
    let (ui, link) = bridge(256, 1024);
    let task = tokio::spawn(FakeCore::with_production().serve(link));
    let mut fake = Rig::from_parts(ui, task, None);
    fake.expect_connections_changed().await;

    let real_log = play_guard(&mut real, connection, &csv, "main", "kept").await;
    let fake_log = play_guard(&mut fake, FAKE_SERVER, &csv, "public", "users").await;

    assert_eq!(real_log, fake_log);
    let refused = vec!["RequestFailed(WriteNotConfirmed)".to_owned()];
    for (name, shapes) in &real_log {
        assert_eq!(shapes, &refused, "{name}");
    }
    assert!(!csv.exists(), "a refused export writes no file");
    let tables = read_only_query(
        &mut real,
        connection,
        "select count(*) from sqlite_master where name = 'made'",
    )
    .await;
    assert_eq!(tables, Value::Int(0));
    real.close().await;
    fake.close().await;
}

/// Creates the table to browse with a confirmed run, then tries every unconfirmed one.
async fn play_guard(
    rig: &mut Rig,
    connection: ConnectionId,
    csv: &std::path::Path,
    schema: &str,
    table: &str,
) -> Vec<(&'static str, Vec<String>)> {
    rig.send(Command::OpenTab {
        tab: TabId(7),
        connection,
    })
    .await;
    let browse = BrowseId(1);
    rig.ask(|request| Command::Connect {
        request,
        id: connection,
        password: PasswordSource::Saved,
        ssh_secret: PasswordSource::Saved,
    })
    .await;
    if schema == "main" {
        let events = execute(rig, "create table kept (id integer)", true).await;
        let finished = shapes(&events);
        assert!(
            finished.iter().any(|shape| shape.contains("Completed")),
            "{finished:?}"
        );
    }
    rig.ask(|request| Command::OpenBrowse {
        request,
        browse,
        connection,
        table: TableName {
            schema: schema.into(),
            name: table.into(),
        },
        filter: None,
    })
    .await;
    // @NOTE: one write among reads refuses the whole run.
    let script = "select 1; create table made (id integer)";
    let run = execute(rig, script, false).await;
    let apply = rig
        .ask(|request| Command::ApplyChanges {
            request,
            browse,
            changes: ChangeSet {
                key: KeyMode::Identity,
                changes: Vec::new(),
            },
            confirmed: false,
        })
        .await;
    let export = rig
        .ask(|request| Command::Export {
            parameters: dbased_commands::Parameters::AsWritten,
            request,
            connection,
            sql: "delete from kept returning id".into(),
            path: csv.to_path_buf(),
            format: ExportFormat::Csv(CsvOptions::default()),
            confirmed: false,
            tab: None,
        })
        .await;
    vec![
        ("execute", shapes(&run)),
        ("apply", shapes(&apply)),
        ("export", shapes(&export)),
    ]
}

async fn execute(rig: &mut Rig, sql: &str, confirmed: bool) -> Vec<Event> {
    rig.ask(|request| Command::Execute {
        parameters: dbased_commands::Parameters::AsWritten,
        request,
        tab: TabId(7),
        script: sql.into(),
        target: ExecuteTarget::All,
        confirmed,
    })
    .await
}

/// A read runs on a connection that confirms writes without any confirmation.
async fn read_only_query(rig: &mut Rig, connection: ConnectionId, sql: &str) -> Value {
    let request = rig.request_id();
    rig.send(Command::OpenTab {
        tab: TabId(8),
        connection,
    })
    .await;
    rig.send(Command::Execute {
        parameters: dbased_commands::Parameters::AsWritten,
        request,
        tab: TabId(8),
        script: sql.into(),
        target: ExecuteTarget::All,
        confirmed: false,
    })
    .await;
    let events = rig.until_terminal(request).await;
    let Some(Event::ResultStarted { result, .. }) = events
        .iter()
        .find(|event| matches!(event, Event::ResultStarted { .. }))
    else {
        panic!("the read did not run: {events:?}");
    };
    rig.send(Command::FetchRows {
        result: *result,
        start: 0,
        count: 1,
        whole: true,
    })
    .await;
    loop {
        if let Event::RowsWindow { rows, .. } = rig.next_event().await {
            return rows[0][0].clone();
        }
    }
}

/// Folders, settings and the saved session answer alike (docs/PROJECT.md 17.3, 18.7).
#[tokio::test]
async fn the_core_arranges_and_saves_the_session_like_the_fake() {
    let directory = tempfile::tempdir().unwrap();
    let mut real = Rig::start_with_session(directory.path()).await;
    let server = ConnectionSettings::new("arranged", guard_endpoint(directory.path()));
    let connection = real.save(server, PasswordUpdate::Keep).await;
    let (ui, link) = bridge(256, 1024);
    let task = tokio::spawn(FakeCore::new().serve(link));
    let mut fake = Rig::from_parts(ui, task, None);
    fake.expect_connections_changed().await;

    let real_log = play_arrangement(&mut real, connection).await;
    let fake_log = play_arrangement(&mut fake, FAKE_SERVER).await;

    assert_eq!(real_log, fake_log);
    real.close().await;
    fake.close().await;
}

fn guard_endpoint(directory: &std::path::Path) -> Endpoint {
    Endpoint::File(FileEndpoint {
        path: directory.join("arranged.db"),
    })
}

async fn play_arrangement(rig: &mut Rig, connection: ConnectionId) -> Vec<Vec<String>> {
    let folder = FolderId(1);
    let mut log = Vec::new();
    for name in ["Client", "client", " "] {
        let events = rig
            .ask(|request| Command::SaveFolder {
                request,
                id: None,
                name: name.into(),
            })
            .await;
        log.push(shapes(&events));
    }
    let events = rig
        .ask(|request| Command::MoveConnection {
            request,
            id: connection,
            folder: Some(folder),
            before: None,
        })
        .await;
    log.push(shapes(&events));
    let events = rig
        .ask(|request| Command::MoveFolder {
            request,
            id: folder,
            before: Some(FolderId(9)),
        })
        .await;
    log.push(shapes(&events));
    for id in [folder, folder] {
        let events = rig
            .ask(|request| Command::DeleteFolder { request, id })
            .await;
        log.push(shapes(&events));
    }
    let events = rig
        .ask(|request| Command::SaveSetting {
            request,
            table: SettingsTable::General,
            key: "language".into(),
            value: SettingValue::Text("en".into()),
        })
        .await;
    log.push(shapes(&events));

    let text = SavedText {
        tab: SavedTabId(1),
        text: "select 'a secret'".into(),
    };
    let debugged = format!("{text:?}");
    assert!(!debugged.contains("secret"), "{debugged}");
    let layout = SessionLayout {
        tabs: vec![SavedTab::Editor(SavedEditor {
            parameters: Vec::new(),
            asks_parameters: true,
            id: SavedTabId(1),
            connection: None,
            number: 1,
            name: None,
            file: None,
            file_stamp: None,
            anchor: 0,
            cursor: 0,
            scroll: (0.0, 0.0),
        })],
        ..SessionLayout::default()
    };
    // @NOTE: first without its text, which is refused; then with it; then unchanged.
    for texts in [Vec::new(), vec![text], Vec::new()] {
        log.push(save_session(rig, &layout, texts).await);
    }
    let events = rig
        .ask(|request| Command::SetSessionSaving {
            request,
            enabled: false,
        })
        .await;
    log.push(shapes(&events));
    log.push(save_session(rig, &layout, Vec::new()).await);
    log
}

async fn save_session(rig: &mut Rig, layout: &SessionLayout, texts: Vec<SavedText>) -> Vec<String> {
    let events = rig
        .ask(|request| Command::SaveSession {
            request,
            layout: Box::new(layout.clone()),
            texts,
        })
        .await;
    shapes(&events)
}

#[cfg(feature = "integration")]
#[tokio::test]
async fn the_postgres_core_matches_the_fake() {
    let database = support::TestDatabase::create().await;
    let settings = ConnectionSettings {
        name: "contract".into(),
        endpoint: Endpoint::Server(ServerEndpoint {
            kind: ServerKind::Postgres,
            host: "127.0.0.1".into(),
            port: database.server.port,
            user: "postgres".into(),
            database: database.name.clone(),
            tls: TlsMode::Disable,
            ca_file: None,
            ssh: None,
        }),
        environment: None,
        confirm_writes: false,
        transaction_mode: Default::default(),
        read_only: false,
    };
    let real = Harness::real(
        Flavor::Postgres,
        Arc::new(dbased_core::DefaultConnector),
        settings,
    )
    .await;
    compare(Flavor::Postgres, real, Harness::fake(FAKE_SERVER).await).await;
}

#[cfg(feature = "integration")]
mod browse {
    use super::*;
    use dbased_commands::{CellEdit, EditValue, RowChange};
    use sqlx::Connection as _;

    const BROWSE: BrowseId = BrowseId(1);

    /// The shapes the fake serves (13.10), created for real.
    const TABLES: &[&str] = &[
        "CREATE TABLE users (id bigint PRIMARY KEY, email text NOT NULL, nickname text)",
        "INSERT INTO users SELECT n, 'user' || n || '@example.com', 'user ' || n \
           FROM generate_series(1, 500) n",
        "CREATE TABLE orders (id bigint GENERATED ALWAYS AS IDENTITY NOT NULL UNIQUE, \
           user_id bigint NOT NULL, total numeric NOT NULL)",
        "INSERT INTO orders (user_id, total) SELECT n, n FROM generate_series(1, 450) n",
        "CREATE SCHEMA sales",
        "CREATE TABLE sales.invoices (id bigint DEFAULT 1, paid_at timestamp)",
        "INSERT INTO sales.invoices SELECT n, now() FROM generate_series(1, 30) n",
        "CREATE VIEW active_users AS SELECT id, email FROM users WHERE id <= 100",
    ];

    async fn ask(rig: &mut Harness, build: impl FnOnce(RequestId) -> Command) -> Vec<String> {
        let request = rig.request_id();
        rig.send(build(request)).await;
        let events = rig.until_terminal(request).await;
        check_one_terminal(&events, request).unwrap();
        shapes(&events)
    }

    async fn open(rig: &mut Harness, schema: &str, name: &str) -> Vec<String> {
        let connection = rig.connection;
        let table = TableName {
            schema: schema.into(),
            name: name.into(),
        };
        ask(rig, |request| Command::OpenBrowse {
            request,
            browse: BROWSE,
            connection,
            table,
            filter: None,
        })
        .await
    }

    async fn more(rig: &mut Harness) -> Vec<String> {
        ask(rig, |request| Command::BrowseMore {
            request,
            browse: BROWSE,
        })
        .await
    }

    async fn apply(rig: &mut Harness, changes: ChangeSet) -> Vec<String> {
        ask(rig, |request| Command::ApplyChanges {
            request,
            browse: BROWSE,
            changes,
            confirmed: false,
        })
        .await
    }

    async fn preview(rig: &mut Harness, changes: ChangeSet) -> Vec<String> {
        ask(rig, |request| Command::PreviewChanges {
            request,
            browse: BROWSE,
            changes,
        })
        .await
    }

    fn cell(column: u32, text: &str) -> CellEdit {
        CellEdit {
            column,
            value: EditValue::Text(text.to_owned()),
        }
    }

    fn by_identity(changes: Vec<RowChange>) -> ChangeSet {
        ChangeSet {
            key: KeyMode::Identity,
            changes,
        }
    }

    fn update(row: u64, cells: Vec<CellEdit>) -> RowChange {
        RowChange::Update { row, cells }
    }

    async fn play_browse(rig: &mut Harness) -> Vec<(&'static str, Vec<String>)> {
        let mut log = Vec::new();
        let request = rig.request_id();
        let connection = rig.connection;
        rig.send(Command::Connect {
            request,
            id: connection,
            password: PasswordSource::Saved,
            ssh_secret: PasswordSource::Saved,
        })
        .await;
        rig.until_terminal(request).await;
        log.push(("open users", open(rig, "public", "users").await));
        log.push(("more", more(rig).await));
        log.push(("more to the end", more(rig).await));
        log.push(("more past the end", more(rig).await));
        log.push(("reopen replaces", open(rig, "public", "users").await));
        let edit = by_identity(vec![update(0, vec![cell(2, "renamed")])]);
        log.push(("preview", preview(rig, edit.clone()).await));
        log.push(("apply", apply(rig, edit).await));
        let insert = by_identity(vec![RowChange::Insert {
            cells: vec![cell(0, "9001"), cell(1, "new@example.com")],
        }]);
        log.push(("insert", apply(rig, insert).await));
        log.push(("empty set", apply(rig, by_identity(Vec::new())).await));
        let unloaded = by_identity(vec![RowChange::Delete { row: 9_999 }]);
        log.push(("row not loaded", apply(rig, unloaded).await));
        let repeated = by_identity(vec![update(1, vec![cell(2, "a"), cell(2, "b")])]);
        log.push(("repeated column", apply(rig, repeated).await));
        let no_cells = by_identity(vec![update(1, Vec::new())]);
        log.push(("update without cells", apply(rig, no_cells).await));
        let all_columns = ChangeSet {
            key: KeyMode::AllColumns,
            changes: vec![RowChange::Delete { row: 1 }],
        };
        log.push((
            "all-columns key on a keyed table",
            apply(rig, all_columns).await,
        ));
        log.push(("open orders", open(rig, "public", "orders").await));
        let generated = by_identity(vec![update(0, vec![cell(0, "5")])]);
        log.push(("identity-always column", apply(rig, generated).await));
        log.push(("open keyless", open(rig, "sales", "invoices").await));
        let keyless = by_identity(vec![RowChange::Delete { row: 0 }]);
        log.push(("keyless without opt-in", apply(rig, keyless).await));
        log.push(("open view", open(rig, "public", "active_users").await));
        let view = by_identity(vec![RowChange::Delete { row: 0 }]);
        log.push(("edit a view", apply(rig, view).await));
        log.push(("open missing", open(rig, "public", "nope").await));
        rig.send(Command::CloseBrowse { browse: BROWSE }).await;
        log.push(("more after close", more(rig).await));
        log.push(("open before the save", open(rig, "public", "users").await));
        let elsewhere = ConnectionSettings {
            name: "contract".into(),
            endpoint: Endpoint::Server(ServerEndpoint {
                kind: ServerKind::Postgres,
                host: "127.0.0.1".into(),
                port: 1,
                user: "postgres".into(),
                database: "elsewhere".into(),
                tls: TlsMode::Disable,
                ca_file: None,
                ssh: None,
            }),
            environment: None,
            confirm_writes: false,
            transaction_mode: Default::default(),
            read_only: false,
        };
        let save = ask(rig, |request| Command::SaveConnection {
            request,
            id: Some(connection),
            settings: elsewhere,
            password: PasswordUpdate::Keep,
            ssh_secret: PasswordUpdate::Keep,
            folder: None,
        })
        .await;
        log.push(("save another database", save));
        log.push((
            "apply when stale",
            apply(rig, by_identity(Vec::new())).await,
        ));
        log
    }

    #[tokio::test]
    async fn the_postgres_core_browses_like_the_fake() {
        let database = support::TestDatabase::create().await;
        let mut connection = database.connection().await;
        for statement in TABLES {
            sqlx::raw_sql(sqlx::AssertSqlSafe((*statement).to_owned()))
                .execute(&mut connection)
                .await
                .unwrap_or_else(|error| panic!("{statement}: {error}"));
        }
        connection.close().await.unwrap();
        let settings = ConnectionSettings {
            name: "contract".into(),
            endpoint: Endpoint::Server(ServerEndpoint {
                kind: ServerKind::Postgres,
                host: "127.0.0.1".into(),
                port: database.server.port,
                user: "postgres".into(),
                database: database.name.clone(),
                tls: TlsMode::Disable,
                ca_file: None,
                ssh: None,
            }),
            environment: None,
            confirm_writes: false,
            transaction_mode: Default::default(),
            read_only: false,
        };
        let mut real = Harness::real(
            Flavor::Postgres,
            Arc::new(dbased_core::DefaultConnector),
            settings,
        )
        .await;
        let mut fake = Harness::fake(FAKE_SERVER).await;

        let fake_log = play_browse(&mut fake).await;
        let real_log = play_browse(&mut real).await;

        let mut failures = Vec::new();
        for ((name, fake_shapes), (_, real_shapes)) in fake_log.iter().zip(&real_log) {
            if fake_shapes != real_shapes {
                failures.push(format!(
                    "{name}\n  fake: {fake_shapes:?}\n  real: {real_shapes:?}"
                ));
            }
        }
        fake.shutdown().await;
        real.shutdown().await;
        assert!(failures.is_empty(), "drift:\n{}", failures.join("\n"));
        // @NOTE: the scripts must have done real work for the comparison to mean anything.
        let applied = real_log
            .iter()
            .find(|(name, _)| *name == "apply")
            .map(|(_, shapes)| shapes.join(","))
            .unwrap();
        assert!(applied.contains("ChangesApplied(Applied)"), "{applied}");
    }
}
