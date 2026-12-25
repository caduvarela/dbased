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
    #[error("timed out: {0}")]
    Timeout(&'static str),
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
    #[error("unknown browse")]
    UnknownBrowse,
    #[error("the browse already has a request in flight")]
    BrowseBusy,
    #[error("invalid change set: {0}")]
    InvalidChange(&'static str),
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

    /// Stable machine-readable category, mirrored by the `commands` error shape (3.4).
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Connection(_) => "connection",
            Self::Authentication(_) => "authentication",
            Self::Tls(_) => "tls",
            Self::TlsUnsupported => "tls_unsupported",
            Self::Timeout(_) => "timeout",
            Self::Configuration(_) => "configuration",
            Self::Database(_) => "database",
            Self::Protocol(_) => "protocol",
            Self::SessionClosed(_) => "session_closed",
            Self::CancelFailed(_) => "cancel_failed",
            Self::NotImplemented(_) => "not_implemented",
            Self::Unsupported(_) => "unsupported",
            Self::PasswordRequired => "password_required",
            Self::UnknownConnection => "unknown_connection",
            Self::UnknownTab => "unknown_tab",
            Self::TabBusy => "tab_busy",
            Self::EmptyScript => "empty_script",
            Self::UnknownBrowse => "unknown_browse",
            Self::BrowseBusy => "browse_busy",
            Self::InvalidChange(_) => "invalid_change",
            Self::Storage(_) => "storage",
            Self::SecretStore(_) => "secret_store",
            Self::Internal(_) => "internal",
        }
    }
}
