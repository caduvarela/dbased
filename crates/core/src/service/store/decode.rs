//! Reading the file's folders and connections. The keys that only arrange or decorate them are
//! read leniently, so a hand-edited value never blocks loading.

use dbased_commands::CoreSentence;
use std::collections::HashMap;
use std::path::PathBuf;

use dbased_commands::{
    ConnectionId, ConnectionSettings, Endpoint, Environment, EnvironmentColor, FileEndpoint,
    FolderId, FolderSummary, ServerEndpoint, ServerKind, TlsMode, TransactionMode,
};
use serde::Deserialize;

use super::ssh::SshRecord;
use super::{Snapshot, StoredConnection};
use crate::CoreError;

pub(super) const CONNECTIONS: &str = "connections";
pub(super) const FOLDERS: &str = "folders";
/// `[ids] last_connection`: the highest id ever given, so a secret left in the keychain can
/// never be taken for that of a new connection.
pub(super) const IDS: &str = "ids";
pub(super) const LAST_CONNECTION: &str = "last_connection";
pub(super) const TRANSACTION_MODE: &str = "transaction_mode";
pub(super) const READ_ONLY: &str = "read_only";

pub(super) const COLORS: [(&str, EnvironmentColor); 8] = [
    ("red", EnvironmentColor::Red),
    ("orange", EnvironmentColor::Orange),
    ("yellow", EnvironmentColor::Yellow),
    ("green", EnvironmentColor::Green),
    ("teal", EnvironmentColor::Teal),
    ("blue", EnvironmentColor::Blue),
    ("purple", EnvironmentColor::Purple),
    ("gray", EnvironmentColor::Gray),
];

/// The fields past `kind` depend on it: server records need the server ones, SQLite records
/// the file ones (docs/PROJECT.md 12.2).
#[derive(Deserialize)]
struct ConnectionRecord {
    id: u64,
    name: String,
    kind: KindRecord,
    host: Option<String>,
    port: Option<u16>,
    user: Option<String>,
    database: Option<String>,
    tls: Option<TlsRecord>,
    ca_file: Option<String>,
    ssh: Option<SshRecord>,
    path: Option<String>,
    #[serde(default)]
    password_saved: bool,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum KindRecord {
    Postgres,
    Mysql,
    Sqlite,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum TlsRecord {
    Disable,
    Prefer,
    Require,
    #[serde(rename = "verify-full")]
    VerifyFull,
}

/// An entry with the number that orders it among its siblings.
#[derive(Debug, Clone)]
pub(super) struct Positioned<T> {
    pub(super) value: T,
    pub(super) position: Option<i64>,
}

impl<T> Positioned<T> {
    pub(super) fn key(&self, id: u64) -> (bool, i64, u64) {
        order_key(self.position, id)
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Contents {
    pub(super) folders: Vec<Positioned<FolderSummary>>,
    pub(super) connections: Vec<Positioned<StoredConnection>>,
    /// Includes ids only a connection refers to, so a new folder does not adopt it.
    pub(super) highest_folder_id: u64,
    /// The highest id of an entry or ever recorded.
    pub(super) highest_connection_id: u64,
}

impl Contents {
    /// Folders and connections in display order: each folder's connections, then the root's.
    pub(super) fn into_snapshot(mut self) -> Snapshot {
        self.folders
            .sort_by_key(|folder| folder.key(folder.value.id.0));
        let folders: Vec<FolderSummary> = self
            .folders
            .into_iter()
            .map(|folder| folder.value)
            .collect();
        let place: HashMap<FolderId, usize> =
            folders.iter().map(|folder| folder.id).zip(0..).collect();
        self.connections.sort_by_key(|connection| {
            let folder = connection.value.folder.and_then(|id| place.get(&id));
            (
                folder.copied().unwrap_or(usize::MAX),
                connection.key(connection.value.id.0),
            )
        });
        let connections = self
            .connections
            .into_iter()
            .map(|connection| connection.value)
            .collect();
        Snapshot {
            folders,
            connections,
        }
    }

    pub(super) fn has_folder(&self, id: FolderId) -> bool {
        self.folders.iter().any(|folder| folder.value.id == id)
    }
}

/// Entries without a position come after the others, by id, which is the order of creation.
fn order_key(position: Option<i64>, id: u64) -> (bool, i64, u64) {
    (position.is_none(), position.unwrap_or_default(), id)
}

pub(super) fn decode(text: &str) -> Result<Contents, CoreError> {
    let mut document = text.parse::<toml::Table>().map_err(|error| {
        CoreError::Storage(format!("{}{error}", CoreSentence::ConfigInvalid.english()))
    })?;
    let mut contents = Contents::default();
    let recorded = document
        .get(IDS)
        .and_then(toml::Value::as_table)
        .and_then(|ids| unsigned(ids, LAST_CONNECTION));
    contents.highest_connection_id = recorded.unwrap_or(0);
    for table in entries(&mut document, FOLDERS)? {
        add_folder(&mut contents, &table);
    }
    for table in entries(&mut document, CONNECTIONS)? {
        add_connection(&mut contents, table)?;
    }
    // @NOTE: a folder that does not exist is the root.
    let known: Vec<FolderId> = contents
        .folders
        .iter()
        .map(|folder| folder.value.id)
        .collect();
    for connection in &mut contents.connections {
        connection.value.folder = connection.value.folder.filter(|id| known.contains(id));
    }
    Ok(contents)
}

fn entries(document: &mut toml::Table, key: &str) -> Result<Vec<toml::Table>, CoreError> {
    let Some(value) = document.remove(key) else {
        return Ok(Vec::new());
    };
    value
        .try_into()
        .map_err(|error| CoreError::Storage(format!("invalid [[{key}]]: {error}")))
}

fn unsigned(table: &toml::Table, key: &str) -> Option<u64> {
    u64::try_from(table.get(key)?.as_integer()?).ok()
}

fn position_of(table: &toml::Table) -> Option<i64> {
    table.get("position")?.as_integer()
}

// @NOTE: a folder without an id is left alone; nothing can be in it.
fn add_folder(contents: &mut Contents, table: &toml::Table) {
    let Some(id) = unsigned(table, "id") else {
        return;
    };
    contents.highest_folder_id = contents.highest_folder_id.max(id);
    let name = table.get("name").and_then(toml::Value::as_str);
    let folder = Positioned {
        value: FolderSummary {
            id: FolderId(id),
            name: name.map_or_else(|| format!("Folder {id}"), str::to_owned),
        },
        position: position_of(table),
    };
    contents.folders.retain(|other| other.value.id.0 != id);
    contents.folders.push(folder);
}

fn add_connection(contents: &mut Contents, table: toml::Table) -> Result<(), CoreError> {
    let folder = unsigned(&table, "folder");
    let position = position_of(&table);
    let environment = table.get("environment").map(environment_of);
    let default_confirmation = environment.as_ref().is_some_and(|(_, confirms)| *confirms);
    // @NOTE: anything but a boolean is read towards safety.
    let confirm_writes = table
        .get("confirm_writes")
        .map_or(default_confirmation, |value| {
            value.as_bool().unwrap_or(true)
        });

    let transaction_mode = table
        .get(TRANSACTION_MODE)
        .map_or(TransactionMode::Off, transaction_mode_of);

    let read_only = table
        .get(READ_ONLY)
        // @NOTE: anything but a boolean is read towards safety.
        .is_some_and(|value| value.as_bool().unwrap_or(true));

    let record: ConnectionRecord = toml::Value::Table(table).try_into().map_err(|error| {
        CoreError::Storage(format!(
            "{}{error}",
            CoreSentence::ConnectionsInvalid.english()
        ))
    })?;
    let mut connection = record.decode()?;
    connection.settings.environment = environment.map(|(environment, _)| environment);
    connection.settings.confirm_writes = confirm_writes;
    connection.settings.transaction_mode = transaction_mode;
    connection.settings.read_only = read_only;
    connection.folder = folder.map(FolderId);

    contents.highest_connection_id = contents.highest_connection_id.max(connection.id.0);
    if let Some(folder) = folder {
        contents.highest_folder_id = contents.highest_folder_id.max(folder);
    }
    // @NOTE: of two entries with one id the last wins, and it is the one changes go to.
    contents
        .connections
        .retain(|other| other.value.id != connection.id);
    contents.connections.push(Positioned {
        value: connection,
        position,
    });
    Ok(())
}

/// What is not understood becomes `Manual`: nothing is then saved without a commit.
pub(super) fn transaction_mode_of(value: &toml::Value) -> TransactionMode {
    match value.as_str() {
        Some("off") => TransactionMode::Off,
        Some("smart") => TransactionMode::Smart,
        _ => TransactionMode::Manual,
    }
}

/// The environment a value names, and whether it confirms writes unless told otherwise. What
/// is not understood becomes a gray environment that does.
pub(super) fn environment_of(value: &toml::Value) -> (Environment, bool) {
    let known = match value {
        toml::Value::String(name) => match name.as_str() {
            "development" => Some(Environment::Development),
            "staging" => Some(Environment::Staging),
            "production" => Some(Environment::Production),
            _ => None,
        },
        toml::Value::Table(table) => custom_environment(table),
        _ => None,
    };
    if let Some(environment) = known {
        let confirms = environment.confirms_writes_by_default();
        return (environment, confirms);
    }
    let name = value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned);
    let environment = Environment::Custom {
        name,
        color: EnvironmentColor::Gray,
    };
    (environment, true)
}

fn custom_environment(table: &toml::Table) -> Option<Environment> {
    let name = table.get("name")?.as_str()?.to_owned();
    let color = table
        .get("color")
        .and_then(toml::Value::as_str)
        .and_then(|wanted| COLORS.into_iter().find(|(name, _)| *name == wanted))
        .map_or(EnvironmentColor::Gray, |(_, color)| color);
    Some(Environment::Custom { name, color })
}

impl ConnectionRecord {
    fn decode(self) -> Result<StoredConnection, CoreError> {
        let id = ConnectionId(self.id);
        let name = self.name.clone();
        let ssh_secret_saved = match self.kind {
            KindRecord::Sqlite => false,
            _ => self.ssh.as_ref().is_some_and(|ssh| ssh.secret_saved),
        };
        let (endpoint, password_saved) = match self.kind {
            KindRecord::Postgres => {
                let password_saved = self.password_saved;
                (self.server_endpoint(ServerKind::Postgres)?, password_saved)
            }
            KindRecord::Mysql => {
                let password_saved = self.password_saved;
                (self.server_endpoint(ServerKind::MySql)?, password_saved)
            }
            // @NOTE: a file has no password, whatever a hand-edited record claims.
            KindRecord::Sqlite => (self.file_endpoint()?, false),
        };
        Ok(StoredConnection {
            id,
            settings: ConnectionSettings::new(name, endpoint),
            password_saved,
            ssh_secret_saved,
            folder: None,
        })
    }

    fn server_endpoint(self, kind: ServerKind) -> Result<Endpoint, CoreError> {
        let id = self.id;
        let tls = required(self.tls, id, "tls")?;
        Ok(Endpoint::Server(ServerEndpoint {
            kind,
            host: required(self.host, id, "host")?,
            port: required(self.port, id, "port")?,
            user: required(self.user, id, "user")?,
            database: required(self.database, id, "database")?,
            tls: match tls {
                TlsRecord::Disable => TlsMode::Disable,
                TlsRecord::Prefer => TlsMode::Prefer,
                TlsRecord::Require => TlsMode::Require,
                TlsRecord::VerifyFull => TlsMode::VerifyFull,
            },
            ca_file: self.ca_file.map(PathBuf::from),
            ssh: self.ssh.map(|ssh| ssh.decode(id)).transpose()?,
        }))
    }

    fn file_endpoint(self) -> Result<Endpoint, CoreError> {
        let path = required(self.path, self.id, "path")?;
        Ok(Endpoint::File(FileEndpoint {
            path: PathBuf::from(path),
        }))
    }
}

fn required<T>(value: Option<T>, id: u64, field: &str) -> Result<T, CoreError> {
    value.ok_or_else(|| {
        CoreError::Storage(format!(
            "invalid [[connections]]: connection {id} is missing `{field}`"
        ))
    })
}
