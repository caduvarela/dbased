use std::path::{Path, PathBuf};

use dbased_commands::{
    ConnectionId, ConnectionSettings, Endpoint, FileEndpoint, ServerEndpoint, ServerKind, TlsMode,
};
use etcetera::BaseStrategy;
use serde::{Deserialize, Serialize};

use crate::CoreError;

const CONNECTIONS_KEY: &str = "connections";

/// One `[[connections]]` entry of the config file (docs/PROJECT.md 5.2). Never holds a password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredConnection {
    pub id: ConnectionId,
    pub settings: ConnectionSettings,
    pub password_saved: bool,
}

/// The fields past `kind` depend on it: server records need the server ones, SQLite records
/// the file ones (docs/PROJECT.md 12.2).
#[derive(Serialize, Deserialize)]
struct ConnectionRecord {
    id: u64,
    name: String,
    kind: KindRecord,
    #[serde(skip_serializing_if = "Option::is_none")]
    host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    database: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tls: Option<TlsRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    read_only: Option<bool>,
    #[serde(default)]
    password_saved: bool,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum KindRecord {
    Postgres,
    Mysql,
    Sqlite,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum TlsRecord {
    Disable,
    Prefer,
    Require,
}

impl ConnectionRecord {
    fn encode(stored: &StoredConnection) -> Result<Self, CoreError> {
        let id = stored.id.0;
        let name = stored.settings.name.clone();
        match &stored.settings.endpoint {
            Endpoint::Server(server) => Ok(Self::server(id, name, server, stored.password_saved)),
            Endpoint::File(file) => Self::file(id, name, file),
        }
    }

    fn server(id: u64, name: String, server: &ServerEndpoint, password_saved: bool) -> Self {
        Self {
            id,
            name,
            kind: match server.kind {
                ServerKind::Postgres => KindRecord::Postgres,
                ServerKind::MySql => KindRecord::Mysql,
            },
            host: Some(server.host.clone()),
            port: Some(server.port),
            user: Some(server.user.clone()),
            database: Some(server.database.clone()),
            tls: Some(match server.tls {
                TlsMode::Disable => TlsRecord::Disable,
                TlsMode::Prefer => TlsRecord::Prefer,
                TlsMode::Require => TlsRecord::Require,
            }),
            path: None,
            read_only: None,
            password_saved,
        }
    }

    fn file(id: u64, name: String, file: &FileEndpoint) -> Result<Self, CoreError> {
        let path = file.path.to_str().ok_or_else(|| {
            CoreError::Storage(format!("connection {id}: the path is not valid UTF-8"))
        })?;
        Ok(Self {
            id,
            name,
            kind: KindRecord::Sqlite,
            host: None,
            port: None,
            user: None,
            database: None,
            tls: None,
            path: Some(path.to_owned()),
            read_only: Some(file.read_only),
            password_saved: false,
        })
    }

    fn decode(self) -> Result<StoredConnection, CoreError> {
        let id = ConnectionId(self.id);
        let name = self.name.clone();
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
            settings: ConnectionSettings {
                name,
                endpoint,
                environment: None,
                confirm_writes: false,
            },
            password_saved,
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
            },
        }))
    }

    fn file_endpoint(self) -> Result<Endpoint, CoreError> {
        let path = required(self.path, self.id, "path")?;
        Ok(Endpoint::File(FileEndpoint {
            path: PathBuf::from(path),
            read_only: self.read_only.unwrap_or(false),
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

/// The connection list inside the TOML config file. The path is injected; other tables of the
/// file (settings, workspace) are preserved on every write.
#[derive(Debug, Clone)]
pub struct ConnectionStore {
    path: PathBuf,
}

impl ConnectionStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// `<config dir>/dbased/config.toml` (XDG on Linux).
    pub fn default_path() -> Result<PathBuf, CoreError> {
        let strategy = etcetera::choose_base_strategy()
            .map_err(|error| CoreError::Storage(format!("no config directory: {error}")))?;
        Ok(strategy.config_dir().join("dbased").join("config.toml"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A missing file is an empty list; an unreadable or malformed one is an error.
    pub fn load(&self) -> Result<Vec<StoredConnection>, CoreError> {
        let mut document = self.read_document()?;
        let Some(value) = document.remove(CONNECTIONS_KEY) else {
            return Ok(Vec::new());
        };
        let records: Vec<ConnectionRecord> = value
            .try_into()
            .map_err(|error| CoreError::Storage(format!("invalid [[connections]]: {error}")))?;
        records.into_iter().map(ConnectionRecord::decode).collect()
    }

    /// Atomic replace: write a temp file next to the target, then rename it over.
    pub fn save(&self, connections: &[StoredConnection]) -> Result<(), CoreError> {
        let mut document = self.read_document()?;
        let records = connections
            .iter()
            .map(ConnectionRecord::encode)
            .collect::<Result<Vec<_>, _>>()?;
        let value = toml::Value::try_from(records)
            .map_err(|error| CoreError::Storage(format!("cannot encode connections: {error}")))?;
        document.insert(CONNECTIONS_KEY.to_owned(), value);
        let text = toml::to_string_pretty(&document)
            .map_err(|error| CoreError::Storage(format!("cannot encode config: {error}")))?;
        self.write_atomically(&text)
    }

    fn read_document(&self) -> Result<toml::Table, CoreError> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(toml::Table::new());
            }
            Err(error) => return Err(storage_error("cannot read config", &error)),
        };
        text.parse::<toml::Table>()
            .map_err(|error| CoreError::Storage(format!("invalid config file: {error}")))
    }

    fn write_atomically(&self, text: &str) -> Result<(), CoreError> {
        let parent = self.path.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)
            .map_err(|error| storage_error("cannot create config directory", &error))?;
        let mut temporary = self.path.clone().into_os_string();
        temporary.push(".tmp");
        let temporary = PathBuf::from(temporary);
        std::fs::write(&temporary, text)
            .map_err(|error| storage_error("cannot write config", &error))?;
        std::fs::rename(&temporary, &self.path).map_err(|error| {
            std::fs::remove_file(&temporary).ok();
            storage_error("cannot replace config", &error)
        })
    }
}

fn storage_error(context: &str, error: &std::io::Error) -> CoreError {
    CoreError::Storage(format!("{context}: {error}"))
}
