use std::path::PathBuf;

use secrecy::SecretString;

use crate::{
    ConnectionId, DatabaseError, Environment, ErrorInfo, FolderId, SshTunnel, TransactionMode,
};

/// Picks the SQL dialect and the labels of a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatabaseKind {
    Postgres,
    MySql,
    Sqlite,
}

/// The databases reached over the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerKind {
    Postgres,
    MySql,
}

impl From<ServerKind> for DatabaseKind {
    fn from(kind: ServerKind) -> Self {
        match kind {
            ServerKind::Postgres => Self::Postgres,
            ServerKind::MySql => Self::MySql,
        }
    }
}

/// How a connection is encrypted (docs/PROJECT.md 28.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsMode {
    Disable,
    Prefer,
    Require,
    /// Encrypted, and the server's certificate and name are checked.
    VerifyFull,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionSettings {
    pub name: String,
    pub endpoint: Endpoint,
    pub environment: Option<Environment>,
    /// Ask before running a statement that may write. Already resolved, never "default".
    pub confirm_writes: bool,
    /// What a tab of this connection starts with (27).
    pub transaction_mode: TransactionMode,
    /// The server, or SQLite's open mode, refuses writes on every connection opened for it
    /// (docs/PROJECT.md 32.3).
    pub read_only: bool,
}

impl ConnectionSettings {
    /// A connection with no environment, which asks nothing.
    pub fn new(name: impl Into<String>, endpoint: Endpoint) -> Self {
        Self {
            name: name.into(),
            endpoint,
            environment: None,
            confirm_writes: false,
            transaction_mode: TransactionMode::Off,
            read_only: false,
        }
    }

    /// Whether a connection opened with these settings may go on serving `other`: the same
    /// target, reached the same way. A change of TLS mode, certificate file, tunnel or read
    /// only needs a new connection.
    pub fn same_connection(&self, other: &ConnectionSettings) -> bool {
        fn way(
            settings: &ConnectionSettings,
        ) -> Option<(TlsMode, &Option<PathBuf>, &Option<SshTunnel>)> {
            match &settings.endpoint {
                Endpoint::Server(server) => Some((server.tls, &server.ca_file, &server.ssh)),
                Endpoint::File(_) => None,
            }
        }
        self.same_target(other) && way(self) == way(other) && self.read_only == other.read_only
    }

    /// Whether both lead to the same data as the same user, so what was loaded through one
    /// still belongs to the other. The name, the TLS mode, the environment and the confirmation do not
    /// change that. The SSH server does: `localhost` behind another one is another database.
    pub fn same_target(&self, other: &ConnectionSettings) -> bool {
        match (&self.endpoint, &other.endpoint) {
            (Endpoint::Server(left), Endpoint::Server(right)) => {
                let target = |server: &ServerEndpoint| {
                    let tunnel = server
                        .ssh
                        .as_ref()
                        .map(|ssh| (ssh.host.clone(), ssh.port, ssh.user.clone()));
                    let database = (server.host.clone(), server.port, server.database.clone());
                    (server.kind, database, server.user.clone(), tunnel)
                };
                target(left) == target(right)
            }
            (Endpoint::File(left), Endpoint::File(right)) => left == right,
            _ => false,
        }
    }
}

/// Where a connection leads (docs/PROJECT.md 12.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    Server(ServerEndpoint),
    File(FileEndpoint),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerEndpoint {
    pub kind: ServerKind,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub database: String,
    pub tls: TlsMode,
    /// Authorities trusted besides the system's; used by `VerifyFull` only.
    pub ca_file: Option<PathBuf>,
    /// `None` connects directly.
    pub ssh: Option<SshTunnel>,
}

/// A SQLite database: the file is its whole identity.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileEndpoint {
    pub path: PathBuf,
}

/// Why a path cannot name a SQLite database file (docs/PROJECT.md 12.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathProblem {
    Empty,
    NotUtf8,
    InMemory,
    Uri,
    Relative,
}

impl PathProblem {
    pub fn message(self) -> &'static str {
        match self {
            Self::Empty => "the database file path is empty",
            Self::NotUtf8 => "the database file path is not valid UTF-8",
            Self::InMemory => "in-memory databases are not supported",
            Self::Uri => "the database file path must not be a `file:` URI",
            Self::Relative => "the database file path must be absolute",
        }
    }
}

impl FileEndpoint {
    /// The checks the Core and the connection dialog share. Nothing is read from disk.
    pub fn check_path(&self) -> Result<(), PathProblem> {
        let Some(text) = self.path.to_str() else {
            return Err(PathProblem::NotUtf8);
        };
        if text.is_empty() {
            return Err(PathProblem::Empty);
        }
        if text == ":memory:" {
            return Err(PathProblem::InMemory);
        }
        // @NOTE: the driver opens with URI filenames enabled, so this prefix changes the meaning.
        if text.starts_with("file:") {
            return Err(PathProblem::Uri);
        }
        if !self.path.is_absolute() {
            return Err(PathProblem::Relative);
        }
        Ok(())
    }
}

impl ConnectionSettings {
    pub fn kind(&self) -> DatabaseKind {
        match &self.endpoint {
            Endpoint::Server(server) => server.kind.into(),
            Endpoint::File(_) => DatabaseKind::Sqlite,
        }
    }

    pub fn needs_password(&self) -> bool {
        matches!(self.endpoint, Endpoint::Server(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    Disconnected,
    Connecting,
    Connected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionSummary {
    pub id: ConnectionId,
    pub settings: ConnectionSettings,
    pub password_saved: bool,
    /// The SSH password or passphrase is in the keychain.
    pub ssh_secret_saved: bool,
    pub state: ConnectionState,
    /// `None` is the root of the explorer.
    pub folder: Option<FolderId>,
}

/// Used by `SaveConnection`.
#[derive(Debug, Clone)]
pub enum PasswordUpdate {
    Keep,
    Save(SecretString),
    Forget,
}

/// Used by `TestConnection` and `Connect`.
#[derive(Debug, Clone)]
pub enum PasswordSource {
    Saved,
    Typed(SecretString),
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecuteTarget {
    /// Byte offset into the script.
    Current {
        cursor: usize,
    },
    /// Byte range into the script.
    Selection {
        start: usize,
        end: usize,
    },
    All,
}

/// Byte range of one statement in the script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatementSpan {
    pub index: u32,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetadataNode {
    Connection,
    Schema {
        schema: String,
    },
    Table {
        schema: String,
        name: String,
    },
    /// The functions of a schema, loaded apart from its tables and views.
    Functions {
        schema: String,
    },
    Procedures {
        schema: String,
    },
    Triggers {
        schema: String,
    },
    /// Postgres only.
    Sequences {
        schema: String,
    },
    /// MySQL only.
    Events {
        schema: String,
    },
    /// The roles of a Postgres server, or the users and roles of a MySQL one.
    Roles,
}

/// What a list of objects cannot show, so that the UI says it (docs/PROJECT.md 33.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListLimit {
    /// Triggers are hidden from this user, which is not the same as none.
    TriggersHidden,
    OnlyVisibleEvents,
    OnlyOwnUser,
    /// Cut at `LimitKey::TreeObjects`.
    Cut {
        shown: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetadataItemKind {
    Schema,
    Table,
    View,
    /// `arguments` is the list without parentheses; overloads share a name and differ here.
    Function {
        arguments: String,
        return_type: String,
    },
    Procedure {
        arguments: String,
    },
    Column {
        type_name: String,
        nullable: bool,
    },
    Trigger {
        /// In the schema of the trigger.
        table: String,
    },
    Sequence {
        /// `table.column` of the identity or serial column it feeds.
        owned_by: Option<String>,
    },
    Event,
    Role {
        /// MySQL's part after the `@`.
        host: Option<String>,
        can_log_in: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetadataItem {
    pub kind: MetadataItemKind,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionResetReason {
    DrainTimeout,
    HealthCheckFailed,
    ConnectionError,
    FutureDropped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    NotOpen,
    Open,
    /// A user transaction is open (or the driver cannot tell): releasing the session rolls it
    /// back.
    InTransaction,
    TransactionAborted,
    Reset {
        reason: SessionResetReason,
    },
}

/// Mirrors the core's statement status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultStatus {
    Completed,
    Failed,
    Cancelled,
    Truncated,
    /// There are more rows, and the statement is open: `LoadMore` reads on from here
    /// (docs/PROJECT.md 26.1).
    Paused,
    /// There are more rows, and `LoadMore` runs the statement again.
    MoreRows,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultOutcome {
    pub status: ResultStatus,
    pub rows_received: u64,
    pub rows_affected: Option<u64>,
    pub partial: bool,
    pub error: Option<DatabaseError>,
    /// Set when what failed is not an error the server sent, for the UI to say it in the
    /// user's language. `error` then only carries the English text.
    pub failure: Option<Box<ErrorInfo>>,
    pub cancel_error: Option<String>,
    /// The database ended the open transaction by itself while running the statement
    /// (docs/PROJECT.md 12.5).
    pub transaction_rolled_back: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionStatus {
    Completed,
    StoppedOnError { statement: u32 },
    Cancelled { statement: u32 },
    Aborted { statement: u32, error: ErrorInfo },
}

/// How an export writes its file (docs/PROJECT.md 3.3). The default is comma, header, no BOM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CsvOptions {
    /// One ASCII character other than a quote or a line break.
    pub delimiter: char,
    pub header: bool,
    /// A UTF-8 byte order mark, for spreadsheets that need it to detect the encoding.
    pub bom: bool,
}

impl Default for CsvOptions {
    fn default() -> Self {
        Self {
            delimiter: ',',
            header: true,
            bom: false,
        }
    }
}

/// How an export that did not fail ended. Failures end with `RequestFailed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportStatus {
    Completed,
    /// Stopped on request; the partial file was removed.
    Cancelled,
}
