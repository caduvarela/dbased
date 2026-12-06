//! A Core behind a bridge, driven the way the UI drives it, for the browse and apply tests
//! of every driver (docs/PROJECT.md Part 13).

// @NOTE: each test binary uses a different part of this shared module.
#![allow(dead_code)]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use dbased_commands::{
    ApplyOutcome, BrowseId, BrowseInfo, CellEdit, ChangeSet, Command, ConnectionId,
    ConnectionSettings, EditValue, Endpoint, ErrorInfo, ErrorKind, Event, FileEndpoint, KeyMode,
    LoadedRows, PasswordSource, PasswordUpdate, RequestId, ResultId, RowChange, ServerEndpoint,
    ServerKind, TableName, TlsMode, UiLink, Value, bridge,
};
use dbased_core::{ConnectionStore, Core, CoreDependencies, DefaultConnector, InMemorySecretStore};
use secrecy::SecretString;
use tokio::task::JoinHandle;

pub struct Rig {
    pub link: UiLink,
    core: JoinHandle<()>,
    _directory: tempfile::TempDir,
    next_request: u64,
}

pub struct Opened {
    pub info: BrowseInfo,
    pub rows: LoadedRows,
}

impl Rig {
    pub async fn start() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let (link, core_link) = bridge(256, 1024);
        let core = Core::new(CoreDependencies {
            connection_store: ConnectionStore::new(directory.path().join("config.toml")),
            secret_store: Arc::new(InMemorySecretStore::default()),
            connector: Arc::new(DefaultConnector),
        });
        let core = tokio::spawn(core.run(core_link));
        let mut rig = Self {
            link,
            core,
            _directory: directory,
            next_request: 0,
        };
        let first = rig.next_event().await;
        assert!(
            matches!(first, Event::ConnectionsChanged { .. }),
            "{first:?}"
        );
        rig
    }

    pub async fn next_event(&self) -> Event {
        tokio::time::timeout(Duration::from_secs(60), self.link.events.recv())
            .await
            .expect("an event arrives in time")
            .expect("the event channel is open")
    }

    pub fn request_id(&mut self) -> RequestId {
        self.next_request += 1;
        RequestId(self.next_request)
    }

    /// Sends the command built for a fresh request id and returns the events up to its
    /// terminal one.
    pub async fn ask(&mut self, build: impl FnOnce(RequestId) -> Command) -> Vec<Event> {
        let request = self.request_id();
        self.link.commands.send(build(request)).await.unwrap();
        self.until_terminal(request).await
    }

    pub async fn until_terminal(&self, request: RequestId) -> Vec<Event> {
        let mut seen = Vec::new();
        loop {
            let event = self.next_event().await;
            let done = match &event {
                Event::ConnectionSaved { request: found, .. }
                | Event::RequestCompleted { request: found }
                | Event::RequestFailed { request: found, .. }
                | Event::BrowseOpened { request: found, .. }
                | Event::BrowseRows { request: found, .. }
                | Event::ChangesPreview { request: found, .. }
                | Event::ChangesApplied { request: found, .. } => *found == request,
                _ => false,
            };
            seen.push(event);
            if done {
                return seen;
            }
        }
    }

    pub async fn connect(&mut self, settings: ConnectionSettings, password: &str) -> ConnectionId {
        let password = if settings.needs_password() {
            PasswordUpdate::Save(SecretString::from(password))
        } else {
            PasswordUpdate::Keep
        };
        let events = self
            .ask(|request| Command::SaveConnection {
                request,
                id: None,
                settings,
                password,
            })
            .await;
        let Some(Event::ConnectionSaved { id, .. }) = events.last() else {
            panic!("the connection was not saved: {events:?}");
        };
        let id = *id;
        let events = self
            .ask(|request| Command::Connect {
                request,
                id,
                password: PasswordSource::Saved,
            })
            .await;
        assert!(
            matches!(events.last(), Some(Event::RequestCompleted { .. })),
            "{events:?}"
        );
        id
    }

    pub async fn connect_server(
        &mut self,
        kind: ServerKind,
        port: u16,
        user: &str,
        database: &str,
        password: &str,
        tls: TlsMode,
    ) -> ConnectionId {
        let settings = ConnectionSettings {
            name: "browse".into(),
            endpoint: Endpoint::Server(ServerEndpoint {
                kind,
                host: "127.0.0.1".into(),
                port,
                user: user.into(),
                database: database.into(),
                tls,
            }),
        };
        self.connect(settings, password).await
    }

    pub async fn connect_file(&mut self, path: &Path, read_only: bool) -> ConnectionId {
        let settings = ConnectionSettings {
            name: "browse".into(),
            endpoint: Endpoint::File(FileEndpoint {
                path: path.to_path_buf(),
                read_only,
            }),
        };
        self.connect(settings, "").await
    }

    pub async fn open(
        &mut self,
        browse: u64,
        connection: ConnectionId,
        schema: &str,
        name: &str,
    ) -> Vec<Event> {
        let table = TableName {
            schema: schema.into(),
            name: name.into(),
        };
        self.ask(|request| Command::OpenBrowse {
            request,
            browse: BrowseId(browse),
            connection,
            table,
        })
        .await
    }

    pub async fn open_ok(
        &mut self,
        browse: u64,
        connection: ConnectionId,
        schema: &str,
        name: &str,
    ) -> Opened {
        let events = self.open(browse, connection, schema, name).await;
        match events.last() {
            Some(Event::BrowseOpened { info, rows, .. }) => Opened {
                info: info.clone(),
                rows: *rows,
            },
            other => panic!("expected BrowseOpened, got {other:?}"),
        }
    }

    pub async fn more(&mut self, browse: u64) -> Vec<Event> {
        self.ask(|request| Command::BrowseMore {
            request,
            browse: BrowseId(browse),
        })
        .await
    }

    pub async fn more_ok(&mut self, browse: u64) -> LoadedRows {
        match self.more(browse).await.last() {
            Some(Event::BrowseRows { rows, .. }) => *rows,
            other => panic!("expected BrowseRows, got {other:?}"),
        }
    }

    pub async fn preview(
        &mut self,
        browse: u64,
        changes: dbased_commands::ChangeSet,
    ) -> Vec<Event> {
        self.ask(|request| Command::PreviewChanges {
            request,
            browse: BrowseId(browse),
            changes,
        })
        .await
    }

    pub async fn preview_sql(
        &mut self,
        browse: u64,
        changes: dbased_commands::ChangeSet,
    ) -> String {
        match self.preview(browse, changes).await.last() {
            Some(Event::ChangesPreview { sql, .. }) => sql.clone(),
            other => panic!("expected ChangesPreview, got {other:?}"),
        }
    }

    pub async fn apply(&mut self, browse: u64, changes: dbased_commands::ChangeSet) -> Vec<Event> {
        self.ask(|request| Command::ApplyChanges {
            request,
            browse: BrowseId(browse),
            changes,
        })
        .await
    }

    pub async fn apply_outcome(
        &mut self,
        browse: u64,
        changes: dbased_commands::ChangeSet,
    ) -> ApplyOutcome {
        match self.apply(browse, changes).await.last() {
            Some(Event::ChangesApplied { outcome, .. }) => outcome.clone(),
            other => panic!("expected ChangesApplied, got {other:?}"),
        }
    }

    /// Rows `start..start + count` of a result, through `FetchRows`.
    pub async fn rows(&self, result: ResultId, start: u64, count: u32) -> Vec<Vec<Value>> {
        self.link
            .commands
            .send(Command::FetchRows {
                result,
                start,
                count,
            })
            .await
            .unwrap();
        loop {
            if let Event::RowsWindow {
                result: found,
                rows,
                ..
            } = self.next_event().await
                && found == result
            {
                return rows;
            }
        }
    }

    /// Every loaded row of a browse.
    pub async fn all_rows(&self, result: ResultId, loaded: LoadedRows) -> Vec<Vec<Value>> {
        let mut rows = Vec::new();
        let mut start = 0;
        while start < loaded.count {
            let window = self.rows(result, start, 200).await;
            assert!(!window.is_empty());
            start += window.len() as u64;
            rows.extend(window);
        }
        rows
    }

    pub async fn close(self) {
        let Self { link, core, .. } = self;
        drop(link);
        core.await.unwrap();
    }
}

pub fn failure(events: &[Event]) -> &ErrorInfo {
    match events.last() {
        Some(Event::RequestFailed { error, .. }) => error,
        other => panic!("expected RequestFailed, got {other:?}"),
    }
}

pub fn failure_kind(events: &[Event]) -> ErrorKind {
    failure(events).kind
}

pub fn text(value: &str) -> EditValue {
    EditValue::Text(value.to_owned())
}

pub fn identity(changes: Vec<RowChange>) -> ChangeSet {
    ChangeSet {
        key: KeyMode::Identity,
        changes,
    }
}

pub fn all_columns(changes: Vec<RowChange>) -> ChangeSet {
    ChangeSet {
        key: KeyMode::AllColumns,
        changes,
    }
}

pub fn update(row: u64, cells: &[(u32, &str)]) -> RowChange {
    RowChange::Update {
        row,
        cells: cells
            .iter()
            .map(|(column, value)| CellEdit {
                column: *column,
                value: text(value),
            })
            .collect(),
    }
}

pub fn insert(cells: &[(u32, &str)]) -> RowChange {
    RowChange::Insert {
        cells: cells
            .iter()
            .map(|(column, value)| CellEdit {
                column: *column,
                value: text(value),
            })
            .collect(),
    }
}

pub fn delete(row: u64) -> RowChange {
    RowChange::Delete { row }
}
