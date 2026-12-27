#![allow(clippy::unwrap_used)]

//! The Core service over real SQLite files through the default connector: connect, export and
//! closing a busy tab (docs/PROJECT.md 12.11, 12.13 step 5). No container is needed.

mod support;

use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::time::Duration;

use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, CsvOptions, Endpoint, ErrorKind, Event,
    ExecuteTarget, ExecutionStatus, ExportFormat, ExportStatus, FileEndpoint, MetadataItemKind,
    MetadataNode, PasswordSource, PasswordUpdate, RequestId, SessionState, TabId, Value,
};
use support::rig::Rig;
use tempfile::TempDir;

const ROW_COUNT: u64 = 200_000;
/// Produces rows until it is stopped.
const ENDLESS_ROWS: &str = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) \
                            SELECT x FROM c";
/// Burns CPU until it is stopped, without producing a row.
const ENDLESS: &str = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) \
                       SELECT max(x) FROM c";

struct Service {
    rig: Rig,
    connection: ConnectionId,
    database: PathBuf,
    directory: TempDir,
}

impl Deref for Service {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl DerefMut for Service {
    fn deref_mut(&mut self) -> &mut Rig {
        &mut self.rig
    }
}

impl Service {
    /// A Core with one connected SQLite connection on a fresh, empty database.
    async fn start() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("database.db");
        std::fs::File::create(&database).unwrap();
        let mut service = Self::empty(directory, database.clone()).await;
        service.connection = service.save(file_settings(&database)).await;
        let connection = service.connection;
        let connected = service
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
        service
    }

    async fn empty(directory: TempDir, database: PathBuf) -> Self {
        Self {
            rig: Rig::start().await,
            connection: ConnectionId(0),
            database,
            directory,
        }
    }

    async fn save(&mut self, settings: ConnectionSettings) -> ConnectionId {
        self.rig.save(settings, PasswordUpdate::Keep).await
    }

    async fn open_tab(&self, tab: TabId) {
        self.send(Command::OpenTab {
            tab,
            connection: self.connection,
        })
        .await;
    }

    async fn run(&mut self, tab: TabId, script: &str) -> Vec<Event> {
        let request = self.request_id();
        self.request(execute(request, tab, script), request).await
    }

    fn export(&mut self, sql: &str, path: &Path) -> (RequestId, Command) {
        let request = self.request_id();
        let command = Command::Export {
            parameters: dbased_commands::Parameters::AsWritten,
            request,
            connection: self.connection,
            tab: None,
            sql: sql.to_owned(),
            path: path.to_owned(),
            format: ExportFormat::Csv(CsvOptions::default()),
            confirmed: false,
        };
        (request, command)
    }

    fn file_names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.directory.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    async fn shutdown(self) {
        self.rig.close().await;
    }
}

fn file_settings(path: &Path) -> ConnectionSettings {
    ConnectionSettings {
        name: "sqlite".into(),
        endpoint: Endpoint::File(FileEndpoint {
            path: path.to_owned(),
            read_only: false,
        }),
        environment: None,
        confirm_writes: false,
        transaction_mode: Default::default(),
    }
}

fn execute(request: RequestId, tab: TabId, script: &str) -> Command {
    Command::Execute {
        parameters: dbased_commands::Parameters::AsWritten,
        request,
        tab,
        script: script.to_owned(),
        target: ExecuteTarget::All,
        confirmed: false,
    }
}

fn assert_completed(events: &[Event]) {
    assert!(
        matches!(
            events.last(),
            Some(Event::ExecutionFinished {
                status: ExecutionStatus::Completed,
                ..
            })
        ),
        "{events:?}"
    );
}

#[tokio::test]
async fn the_default_connector_serves_a_sqlite_file() {
    let mut service = Service::start().await;
    service.open_tab(TabId(1)).await;
    assert_completed(&service.run(TabId(1), "CREATE TABLE t (a INTEGER)").await);

    let request = service.request_id();
    let loaded = service
        .request(
            Command::LoadChildren {
                request,
                connection: service.connection,
                node: MetadataNode::Schema {
                    schema: "main".into(),
                },
            },
            request,
        )
        .await;

    let Some(Event::ChildrenLoaded { items, .. }) = loaded.last() else {
        panic!("expected the tables: {loaded:?}");
    };
    assert!(
        items
            .iter()
            .any(|item| item.kind == MetadataItemKind::Table && item.name == "t")
    );
    service.shutdown().await;
}

/// What the explorer sends when a disconnected connection is expanded.
#[tokio::test]
async fn expanding_a_disconnected_connection_connects_and_lists_its_schemas() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("database.db");
    let mut service = Service::empty(directory, database.clone()).await;
    let create = service.request_id();
    let command = Command::CreateDatabaseFile {
        request: create,
        path: database.clone(),
    };
    let created = service.request(command, create).await;
    assert_eq!(
        created.last(),
        Some(&Event::RequestCompleted { request: create })
    );
    service.connection = service.save(file_settings(&database)).await;
    let connection = service.connection;
    let connect = service.request_id();
    let load = service.request_id();

    service
        .send(Command::Connect {
            request: connect,
            id: connection,
            password: PasswordSource::None,
            ssh_secret: PasswordSource::Saved,
        })
        .await;
    let events = service
        .request(
            Command::LoadChildren {
                request: load,
                connection,
                node: MetadataNode::Connection,
            },
            load,
        )
        .await;

    let Some(Event::ChildrenLoaded { items, .. }) = events.last() else {
        panic!("expected the schemas: {events:?}");
    };
    assert!(items.iter().any(|item| item.name == "main"), "{items:?}");

    service.open_tab(TabId(1)).await;
    let script = "CREATE TABLE t (a INTEGER); INSERT INTO t VALUES (7); SELECT a FROM t";
    let ran = service.run(TabId(1), script).await;
    assert_completed(&ran);
    let result = ran
        .iter()
        .rev()
        .find_map(|event| match event {
            Event::ResultFinished { result, .. } => Some(*result),
            _ => None,
        })
        .expect("a finished result");
    service
        .send(Command::FetchRows {
            result,
            start: 0,
            count: 10,
            whole: true,
        })
        .await;
    let fetched = service
        .until(|event| matches!(event, Event::RowsWindow { .. }))
        .await;
    assert!(
        matches!(
            fetched.last(),
            Some(Event::RowsWindow { rows, .. }) if *rows == vec![vec![Value::Int(7)]]
        ),
        "{fetched:?}"
    );
    service.shutdown().await;
}

#[tokio::test]
async fn connecting_to_a_missing_file_fails_and_creates_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("typo.db");
    let mut service = Service::empty(directory, missing.clone()).await;
    let connection = service.save(file_settings(&missing)).await;
    let request = service.request_id();

    let events = service
        .request(
            Command::Connect {
                request,
                id: connection,
                password: PasswordSource::Saved,
                ssh_secret: PasswordSource::Saved,
            },
            request,
        )
        .await;

    let Some(Event::RequestFailed { error, .. }) = events.last() else {
        panic!("expected a failure: {events:?}");
    };
    assert_eq!(error.kind, ErrorKind::Connection);
    assert!(!service.database.exists());
    service.shutdown().await;
}

#[tokio::test]
async fn an_export_writes_every_row() {
    let mut service = Service::start().await;
    let target = service.directory.path().join("numbers.csv");
    let sql = format!(
        "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c LIMIT {ROW_COUNT}) \
         SELECT x FROM c"
    );

    let (request, command) = service.export(&sql, &target);
    let events = service.request(command, request).await;

    assert!(
        matches!(
            events.last(),
            Some(Event::ExportFinished {
                status: ExportStatus::Completed,
                rows_written: ROW_COUNT,
                ..
            })
        ),
        "{:?}",
        events.last()
    );
    let written = std::fs::read_to_string(&target).unwrap();
    assert_eq!(written.lines().count() as u64, ROW_COUNT + 1);
    assert_eq!(written.lines().last(), Some("200000"));
    service.shutdown().await;
}

#[tokio::test]
async fn a_cancelled_export_removes_its_partial_file() {
    let mut service = Service::start().await;
    let target = service.directory.path().join("endless.csv");
    let (request, command) = service.export(ENDLESS_ROWS, &target);
    service.send(command).await;
    service
        .until(|event| matches!(event, Event::ExportProgress { .. }))
        .await;

    let events = service
        .request(Command::CancelExport { request }, request)
        .await;

    assert!(
        matches!(
            events.last(),
            Some(Event::ExportFinished {
                status: ExportStatus::Cancelled,
                ..
            })
        ),
        "{:?}",
        events.last()
    );
    assert_eq!(service.file_names(), vec!["database.db"]);
    service.shutdown().await;
}

#[tokio::test]
async fn closing_a_tab_mid_statement_interrupts_and_closes_its_session() {
    let mut service = Service::start().await;
    service.open_tab(TabId(1)).await;
    assert_completed(
        &service
            .run(TabId(1), "CREATE TABLE t (a); BEGIN IMMEDIATE")
            .await,
    );
    let request = service.request_id();
    service.send(execute(request, TabId(1), ENDLESS)).await;
    service
        .until(|event| matches!(event, Event::ResultStarted { .. }))
        .await;

    service.send(Command::CloseTab { tab: TabId(1) }).await;
    let closing = tokio::time::timeout(
        Duration::from_secs(5),
        service.until(|event| matches!(event, Event::TabClosed { .. })),
    )
    .await
    .expect("the tab closes long before the drain timeout");

    assert!(
        closing.iter().any(|event| matches!(
            event,
            Event::ExecutionFinished {
                status: ExecutionStatus::Cancelled { .. },
                ..
            }
        )),
        "{closing:?}"
    );
    // @NOTE: the closed tab held the write lock, so another tab can only write once its
    // connection is gone.
    service.open_tab(TabId(2)).await;
    assert_completed(&service.run(TabId(2), "INSERT INTO t VALUES (1)").await);
    service.shutdown().await;
}

#[tokio::test]
async fn creating_a_database_file_gives_a_file_that_connects() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("new.db");
    let mut service = Service::empty(directory, path.clone()).await;
    let request = service.request_id();

    let created = service
        .request(
            Command::CreateDatabaseFile {
                request,
                path: path.clone(),
            },
            request,
        )
        .await;

    assert_eq!(created, vec![Event::RequestCompleted { request }]);
    service.connection = service.save(file_settings(&path)).await;
    service.open_tab(TabId(1)).await;
    assert_completed(&service.run(TabId(1), "CREATE TABLE t (a)").await);
    service.shutdown().await;
}

#[tokio::test]
async fn creating_over_an_existing_file_fails_and_leaves_it_untouched() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("notes.txt");
    std::fs::write(&path, "precious").unwrap();
    let mut service = Service::empty(directory, path.clone()).await;
    let request = service.request_id();

    let events = service
        .request(
            Command::CreateDatabaseFile {
                request,
                path: path.clone(),
            },
            request,
        )
        .await;

    let Some(Event::RequestFailed { error, .. }) = events.last() else {
        panic!("expected a failure: {events:?}");
    };
    assert_eq!(error.kind, ErrorKind::Storage);
    assert!(error.message.contains("left untouched"), "{error:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "precious");
    service.shutdown().await;
}

#[tokio::test]
async fn creating_a_database_at_a_relative_path_is_refused() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("unused.db");
    let mut service = Service::empty(directory, path).await;
    let request = service.request_id();

    let events = service
        .request(
            Command::CreateDatabaseFile {
                request,
                path: "relative.db".into(),
            },
            request,
        )
        .await;

    let Some(Event::RequestFailed { error, .. }) = events.last() else {
        panic!("expected a failure: {events:?}");
    };
    assert_eq!(error.kind, ErrorKind::Configuration);
    service.shutdown().await;
}

async fn table_names(service: &mut Service) -> Vec<String> {
    let request = service.request_id();
    let command = Command::LoadChildren {
        request,
        connection: service.connection,
        node: MetadataNode::Schema {
            schema: "main".into(),
        },
    };
    let loaded = service.request(command, request).await;
    let Some(Event::ChildrenLoaded { items, .. }) = loaded.last() else {
        panic!("expected the tables: {loaded:?}");
    };
    items.iter().map(|item| item.name.clone()).collect()
}

#[tokio::test]
async fn a_created_table_invalidates_the_metadata_and_shows_on_reload() {
    let mut service = Service::start().await;
    service.open_tab(TabId(1)).await;
    assert!(table_names(&mut service).await.is_empty());

    let events = service
        .run(TabId(1), "CREATE TABLE fresh (a INTEGER)")
        .await;
    assert_completed(&events);
    let invalidated = Event::MetadataInvalidated {
        connection: service.connection,
    };
    assert_eq!(
        events.iter().filter(|event| **event == invalidated).count(),
        1
    );

    assert_eq!(table_names(&mut service).await, vec!["fresh".to_string()]);

    let events = service.run(TabId(1), "SELECT 1").await;
    assert!(!events.contains(&invalidated), "{events:?}");
    service.shutdown().await;
}

#[tokio::test]
async fn a_tab_reports_its_transaction_from_begin_to_rollback() {
    let mut service = Service::start().await;
    let tab = TabId(1);
    service.open_tab(tab).await;

    for (script, expected) in [
        ("BEGIN", Some(SessionState::InTransaction)),
        ("SELECT 1", None),
        ("ROLLBACK", Some(SessionState::Open)),
    ] {
        let events = service.run(tab, script).await;
        let last = events.iter().rev().find_map(|event| match event {
            Event::SessionStateChanged { state, .. } => Some(*state),
            _ => None,
        });
        assert_eq!(last, expected, "{script}");
    }
    service.shutdown().await;
}

#[tokio::test]
async fn blank_lines_run_each_statement_on_its_own() {
    let mut service = Service::start().await;
    let tab = TabId(1);
    service.open_tab(tab).await;

    let script = "begin\n\ncreate table t (a integer)\n\n-- rows\ninsert into t\n\nvalues (1)\
                  \n\nexplain\n\ndelete from t\n\ncommit";
    let events = service.run(tab, script).await;

    assert_completed(&events);
    let planned = events.iter().find_map(|event| match event {
        Event::ExecutionStarted { statements, .. } => Some(statements.len()),
        _ => None,
    });
    // `explain` keeps its `delete`, which therefore never runs.
    assert_eq!(planned, Some(5), "{events:?}");
    service.shutdown().await;
}
