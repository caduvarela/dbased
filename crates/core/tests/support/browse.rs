//! Browse and apply helpers over the shared rig, for the tests of every driver
//! (docs/PROJECT.md Part 13).

use std::path::Path;

use dbased_commands::{
    ApplyOutcome, BrowseId, BrowseInfo, CellEdit, ChangeSet, Command, ConnectionId,
    ConnectionSettings, EditValue, Endpoint, ErrorInfo, ErrorKind, Event, FileEndpoint, KeyMode,
    LoadedRows, PasswordSource, PasswordUpdate, ResultId, RowChange, ServerEndpoint, ServerKind,
    TableName, TlsMode, Value,
};
use secrecy::SecretString;

use super::rig::Rig;

pub struct Opened {
    pub info: BrowseInfo,
    pub rows: LoadedRows,
}

impl Rig {
    pub async fn connect(&mut self, settings: ConnectionSettings, password: &str) -> ConnectionId {
        let password = if settings.needs_password() {
            PasswordUpdate::Save(SecretString::from(password))
        } else {
            PasswordUpdate::Keep
        };
        let id = self.save(settings, password).await;
        let events = self
            .ask(|request| Command::Connect {
                request,
                id,
                password: PasswordSource::Saved,
                ssh_secret: PasswordSource::Saved,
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
                ca_file: None,
                ssh: None,
            }),
            environment: None,
            confirm_writes: false,
            transaction_mode: Default::default(),
            read_only: false,
        };
        self.connect(settings, password).await
    }

    pub async fn connect_file(&mut self, path: &Path, read_only: bool) -> ConnectionId {
        let settings = ConnectionSettings {
            name: "browse".into(),
            endpoint: Endpoint::File(FileEndpoint {
                path: path.to_path_buf(),
            }),
            environment: None,
            confirm_writes: false,
            transaction_mode: Default::default(),
            read_only,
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
            filter: None,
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
            confirmed: false,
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
                whole: true,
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
}

pub fn failure(events: &[Event]) -> &ErrorInfo {
    match events.last() {
        Some(Event::RequestFailed { error, .. }) => error,
        other => panic!("expected RequestFailed, got {other:?}"),
    }
}

pub fn failure_kind(events: &[Event]) -> ErrorKind {
    failure(events).kind.clone()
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
