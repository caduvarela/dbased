use thiserror::Error;

use crate::driver::CloseReason;

/// A database-reported error, with everything the editor needs to explain it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseErrorInfo {
    pub sqlstate: String,
    pub message: String,
    pub detail: Option<String>,
    pub hint: Option<String>,
    /// 1-based character offset into the statement, when the server gives one.
    pub position: Option<u32>,
}

impl DatabaseErrorInfo {
    pub fn new(sqlstate: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            sqlstate: sqlstate.into(),
            message: message.into(),
            detail: None,
            hint: None,
            position: None,
        }
    }
}

/// What is said of everything SSH until the Core opens tunnels.
pub(crate) const SSH_NOT_YET: &str = "SSH tunnels are not available yet";

const SERVER_WITHOUT_TLS: &str = "server does not support TLS";

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("could not connect: {0}")]
    Connection(String),
    #[error("authentication failed: {0}")]
    Authentication(String),
    #[error("TLS failure: {0}")]
    Tls(String),
    /// The server answered the TLS handshake request with "no TLS here" (docs/PROJECT.md 5.3).
    #[error("the server does not support TLS, so an encrypted connection could not be made")]
    TlsUnsupported,
    /// A tunnel, or something of SSH, that cannot be done. Never answered by going direct.
    #[error("SSH: {0}")]
    SshUnsupported(&'static str),
    #[error("timed out: {0}")]
    Timeout(&'static str),
    /// The limit in force, in seconds, and where to change it (docs/PROJECT.md Part 24).
    #[error(
        "timed out: the server did not answer within {0} s while connecting (Settings > Limits)"
    )]
    ConnectTimeout(u64),
    #[error("invalid configuration: {0}")]
    Configuration(String),
    #[error("{} (SQLSTATE {})", .0.message, .0.sqlstate)]
    Database(DatabaseErrorInfo),
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("the session is closed ({0:?})")]
    SessionClosed(CloseReason),
    #[error("cancel failed: {0}")]
    CancelFailed(String),
    #[error("not implemented yet: {0}")]
    NotImplemented(&'static str),
    #[error("operation not supported by this driver: {0}")]
    Unsupported(&'static str),
    #[error("a password is required")]
    PasswordRequired,
    #[error("unknown connection")]
    UnknownConnection,
    #[error("unknown tab")]
    UnknownTab,
    #[error("the tab is already running a statement")]
    TabBusy,
    #[error("there is no statement to run")]
    EmptyScript,
    /// A connection that confirms writes got a possible write without the confirmation.
    #[error("the statement may write and was not confirmed")]
    WriteNotConfirmed,
    #[error("the statement commits by itself, which would save the {0} waiting statements")]
    ImplicitCommit(u32),
    #[error("there is no open transaction")]
    NoTransaction,
    #[error("the transaction has failed; it can only be rolled back")]
    TransactionAborted,
    #[error("the connection was lost before the commit: the changes are lost")]
    TransactionLost,
    #[error(
        "the connection was lost during the commit: the database may or may not have saved \
         the changes; check before running them again"
    )]
    CommitUnknown,
    #[error("the commit failed and the database undid the changes: {}", .0.message)]
    CommitRolledBack(DatabaseErrorInfo),
    #[error("the commit was cancelled; nothing was saved")]
    CommitCancelled,
    #[error("unknown browse")]
    UnknownBrowse,
    #[error("the browse already has a request in flight")]
    BrowseBusy,

    /// The browse no longer reflects the database; only a new open brings it back.
    #[error("the browse is out of date; refresh it")]
    StaleBrowse,
    #[error("invalid change set: {0}")]
    InvalidChange(&'static str),
    #[error("unknown result")]
    UnknownResult,
    #[error("invalid selection: {0}")]
    InvalidSelection(&'static str),
    /// The saved session could not be read or written (18.3).
    #[error("storage failure: {context}")]
    SessionStorage {
        problem: dbased_commands::StorageProblem,
        context: String,
    },
    /// The query history could not be read or written (20.4).
    #[error("storage failure: {context}")]
    HistoryStorage {
        problem: dbased_commands::HistoryProblem,
        context: String,
    },
    #[error("storage failure: {0}")]
    Storage(String),
    #[error("secret store failure: {0}")]
    SecretStore(String),
    #[error("internal error: {0}")]
    Internal(String),
}

impl CoreError {
    /// Maps a sqlx TLS failure; "the server has no TLS" gets its own stable kind.
    // @NOTE: sqlx reports it only as this message; the driver integration tests fail loudly if a
    // sqlx upgrade rewords it.
    pub(crate) fn from_tls_failure(message: String) -> Self {
        if message == SERVER_WITHOUT_TLS {
            return Self::TlsUnsupported;
        }
        Self::Tls(message)
    }
}
