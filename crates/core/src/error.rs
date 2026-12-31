use std::fmt;
use std::time::SystemTime;

use dbased_commands::ConnectionsFileProblem;
use dbased_sql::ValueRefusal;
use thiserror::Error;

use crate::driver::CloseReason;
use crate::service::refusal_message;
use crate::ssh::SshError;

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

/// Why a server's certificate was not accepted (docs/PROJECT.md 28.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertificateFailure {
    UnknownAuthority,
    WrongName,
    /// Expired, or not valid yet.
    OutsideDates,
    /// An authority's certificate used as the server's own.
    SelfSigned,
}

/// What is known of a certificate that failed: the TLS library does not give every part for
/// every failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateProblem {
    pub failure: CertificateFailure,
    /// The hosts and addresses it is for, with a wrong name.
    pub names: Vec<String>,
    pub valid_from: Option<SystemTime>,
    pub valid_until: Option<SystemTime>,
}

impl CertificateProblem {
    pub(crate) fn new(failure: CertificateFailure) -> Self {
        Self {
            failure,
            names: Vec::new(),
            valid_from: None,
            valid_until: None,
        }
    }
}

impl fmt::Display for CertificateProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the server's certificate ")?;
        match self.failure {
            CertificateFailure::UnknownAuthority => {
                formatter.write_str("is signed by an unknown authority")
            }
            CertificateFailure::WrongName if self.names.is_empty() => {
                formatter.write_str("names no server")
            }
            CertificateFailure::WrongName => {
                let names = self.names.join(", ");
                write!(formatter, "is for {names}, not for this host")
            }
            CertificateFailure::OutsideDates => formatter
                .write_str("has expired or is not valid yet (check this computer's clock too)"),
            CertificateFailure::SelfSigned => {
                formatter.write_str("is signed by itself as an authority, which cannot be checked")
            }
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
    /// The server would not let this login in, and says it is not the password.
    #[error("the server refused the login: {0}")]
    LoginRefused(String),
    #[error("TLS failure: {0}")]
    Tls(String),
    /// The certificate failed the check of `VerifyFull`; nothing was sent to the server.
    #[error("{0}")]
    Certificate(Box<CertificateProblem>),
    /// The server answered the TLS handshake request with "no TLS here" (docs/PROJECT.md 5.3).
    #[error("the server does not support TLS, so an encrypted connection could not be made")]
    TlsUnsupported,
    /// A tunnel could not be opened or stopped working. Never answered by going direct.
    #[error("SSH: {0}")]
    Ssh(Box<SshError>),
    /// Something of SSH that cannot be done with this driver.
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
    #[error("the session is closed {}", .0.sentence().english())]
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
    /// Markers with no value, each name once.
    #[error("no value for the parameters: {}", .0.join(", "))]
    ParametersMissing(Vec<String>),
    /// `statement` counts from 0.
    #[error("{}", refusal_message(*.reason))]
    ParametersNotAllowed {
        statement: u32,
        reason: ValueRefusal,
    },
    /// A value, or a `$1` beside names, that cannot be sent.
    #[error("the parameter {0} cannot be sent")]
    ParameterInvalid(String),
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
    #[error(
        "the connection was lost while this was running: the server may or may not have \
         finished it, so it was not run again; check before running it again"
    )]
    LostWhileRunning,
    #[error(
        "the connection had dropped, and what was set in it is gone (SET, USE, temporary \
         tables): nothing was run; run it again to use a new session"
    )]
    SessionSettingsLost,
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
    #[error("the browse was cancelled")]
    BrowseCancelled,
    // @NOTE: says nothing about the values, which may be personal data.
    #[error("the filter does not fit the table")]
    InvalidFilter,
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
    /// A file of connections that cannot be read at all, or answers that do not fit it (33.3).
    #[error("{}", connections_file_message(*.0))]
    ConnectionsFile(ConnectionsFileProblem),
    #[error("secret store failure: {0}")]
    SecretStore(String),
    #[error("internal error: {0}")]
    Internal(String),
}

fn connections_file_message(problem: ConnectionsFileProblem) -> String {
    match problem {
        ConnectionsFileProblem::Unreadable => "not a file of connections, or a cut one".to_owned(),
        ConnectionsFileProblem::Newer { format } => {
            format!("the file is from a newer version of DBased (format {format})")
        }
        ConnectionsFileProblem::TooLarge => "the file is larger than 5 MB".to_owned(),
        ConnectionsFileProblem::TooMany => "the file has too many entries".to_owned(),
        ConnectionsFileProblem::AnswersMismatch => {
            "the answers do not fit the plan of the import".to_owned()
        }
    }
}

impl From<SshError> for CoreError {
    fn from(error: SshError) -> Self {
        Self::Ssh(Box::new(error))
    }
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
