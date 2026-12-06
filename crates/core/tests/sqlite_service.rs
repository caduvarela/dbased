#![allow(clippy::unwrap_used, clippy::expect_used)]

//! The Core service over real SQLite files through the default connector: connect, export and
//! closing a busy tab (docs/PROJECT.md 12.11, 12.13 step 5). No container is needed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, CsvOptions, Endpoint, ErrorKind, Event,
    ExecuteTarget, ExecutionStatus, ExportStatus, FileEndpoint, MetadataItemKind, MetadataNode,
    PasswordSource, PasswordUpdate, RequestId, TabId, UiLink, Value, bridge,
};
use dbased_core::{ConnectionStore, Core, CoreDependencies, DefaultConnector, InMemorySecretStore};
use tempfile::TempDir;
use tokio::task::JoinHandle;

const ROW_COUNT: u64 = 200_000;
const EVENT_TIMEOUT: Duration = Duration::from_secs(60);
/// Produces rows until it is stopped.
const ENDLESS_ROWS: &str = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) \
                            SELECT x FROM c";
/// Burns CPU until it is stopped, without producing a row.
const ENDLESS: &str = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) \
                       SELECT max(x) FROM c";

struct Service {
    link: UiLink,
    core: JoinHandle<()>,
    connection: ConnectionId,
    next_request: u64,
    database: PathBuf,
    directory: TempDir,
    _config: TempDir,
}

impl Service {
    /// A Core with one connected SQLite connection on a fresh, empty database.
    async fn start() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("database.db");
        std::fs::File::create(&database).unwrap();
        let mut service = Self::empty(directory, database.clone()).await;
        service.connection = service.save(file_settings(&database)).await;
        let request = service.request_id();
        let connected = service
            .request(
                Command::Connect {
                    request,
                    id: service.connection,
                    password: PasswordSource::Saved,
                },
                request,
            )
            .await;
        assert_eq!(connected.last(), Some(&Event::RequestCompleted { request }));
        service
    }

    async fn empty(directory: TempDir, database: PathBuf) -> Self {
        let config = tempfile::tempdir().unwrap();
        let (link, core_link) = bridge(256, 1024);
        let core = Core::new(CoreDependencies {
            connection_store: ConnectionStore::new(config.path().join("config.toml")),
            secret_store: Arc::new(InMemorySecretStore::default()),
            connector: Arc::new(DefaultConnector),
        });
        let service = Self {
            link,
            core: tokio::spawn(core.run(core_link)),
            connection: ConnectionId(0),
            next_request: 100,
            database,
            directory,
            _config: config,
        };
        assert!(matches!(
            service.next_event().await,
            Event::ConnectionsChanged { .. }
        ));
        service
    }

    async fn save(&mut self, settings: ConnectionSettings) -> ConnectionId {
        let request = self.request_id();
        let saved = self
            .request(
                Command::SaveConnection {
                    request,
                    id: None,
                    settings,
                    password: PasswordUpdate::Keep,
                },
                request,
            )
            .await;
        let Some(Event::ConnectionSaved { id, .. }) = saved.last() else {
            panic!("the connection was not saved: {saved:?}");
        };
        *id
    }

    fn request_id(&mut self) -> RequestId {
        self.next_request += 1;
        RequestId(self.next_request)
    }

    async fn send(&self, command: Command) {
        self.link.commands.send(command).await.unwrap();
    }

    async fn next_event(&self) -> Event {
        tokio::time::timeout(EVENT_TIMEOUT, self.link.events.recv())
            .await
            .expect("an event arrives in time")
            .expect("the event channel is open")
    }

    /// The events up to and including the first one that matches.
    async fn until(&self, matches: impl Fn(&Event) -> bool) -> Vec<Event> {
        let mut seen = Vec::new();
        loop {
            let event = self.next_event().await;
            let done = matches(&event);
            seen.push(event);
            if done {
                return seen;
            }
        }
    }

    async fn request(&self, command: Command, request: RequestId) -> Vec<Event> {
        self.send(command).await;
        self.until(|event| dbased_commands::fake::contract::is_terminal(event, request))
            .await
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
        let command = Command::ExportCsv {
            request,
            connection: self.connection,
            sql: sql.to_owned(),
            path: path.to_owned(),
            options: CsvOptions::default(),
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
        drop(self.link);
        tokio::time::timeout(Duration::from_secs(20), self.core)
            .await
            .expect("the Core stops")
            .unwrap();
    }
}

fn file_settings(path: &Path) -> ConnectionSettings {
    ConnectionSettings {
        name: "sqlite".into(),
        endpoint: Endpoint::File(FileEndpoint {
            path: path.to_owned(),
            read_only: false,
        }),
    }
}

fn execute(request: RequestId, tab: TabId, script: &str) -> Command {
    Command::Execute {
        request,
        tab,
        script: script.to_owned(),
        target: ExecuteTarget::All,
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
