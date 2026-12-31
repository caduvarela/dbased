use crate::{
    ConnectionsFileProblem, IdentityProblem, NetworkCause, SshLoginProblem, SshRefusal, SshSecret,
    UpdateProblem,
};

/// Why a statement takes no values (docs/PROJECT.md 29.1 and 29.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParameterRefusal {
    /// A statement of a kind that never takes one.
    Statement,
    /// It asks about the statement before it, which sending the values would replace.
    ReadsStatementBefore,
}

/// One variant per `CoreError` variant (docs/PROJECT.md 11.2); the mapping lives in `core`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    Connection,
    Authentication,
    /// Refused for another reason than the password, so none is asked for.
    LoginRefused,
    Tls,
    /// The server has no TLS at all; the UI offers an explicit unencrypted retry (docs/PROJECT.md 5.3).
    TlsUnsupported,
    /// The certificate kinds come with `IdentityProblem::Certificate` (docs/PROJECT.md 28.1).
    TlsUnknownAuthority,
    TlsWrongName,
    /// Expired, or not valid yet.
    TlsExpired,
    /// A server signs its own certificate as an authority, which cannot be checked.
    TlsSelfSigned,
    SshUnreachable {
        /// `host:port`.
        server: String,
        cause: NetworkCause,
    },
    /// `TrustHostKey` answers; the key comes with `IdentityProblem::HostKey`.
    SshHostKeyUnknown,
    SshHostKeyChanged,
    SshHostKeyRevoked,
    /// Answered as `PasswordRequired` is, through `ssh_secret`.
    SshSecretRequired(SshSecret),
    SshLoginRefused(SshLoginProblem),
    SshForwardingRefused,
    /// SSH works, but the database could not be reached from there.
    SshTargetUnreachable {
        /// `host:port`, as the SSH server was asked for it.
        target: String,
    },
    /// Something of SSH that DBased does not do.
    SshUnsupported(SshRefusal),
    SshLost(NetworkCause),
    Timeout,
    /// The server did not answer within the connect limit (Settings > Limits).
    ConnectTimeout {
        seconds: u64,
    },
    Configuration,
    Database,
    Protocol,
    SessionClosed,
    CancelFailed,
    NotImplemented,
    Unsupported,
    PasswordRequired,
    UnknownConnection,
    UnknownTab,
    TabBusy,
    EmptyScript,
    /// The connection asks before writing and the command was not confirmed (16.5).
    WriteNotConfirmed,
    /// MySQL would save the waiting statements by itself; `AllowImplicitCommit` answers (27).
    /// Nothing ran.
    ImplicitCommit {
        statements: u32,
    },
    /// Commit or roll back with no transaction open.
    NoTransaction,
    /// The transaction has failed: only a rollback works.
    TransactionAborted,
    /// The connection was lost before the commit was sent: the changes are lost.
    TransactionLost,
    /// The connection was lost during the commit: the database may or may not have saved.
    CommitUnknown,
    /// The connection was lost after the statement was sent. It is never run again by itself.
    LostWhileRunning,
    /// The session was found gone before anything was sent, with settings of the user in it, so
    /// a script that writes was not run on a new one. The next run is.
    SessionSettingsLost,
    /// The commit failed and the database undid the changes itself.
    CommitRolledBack,
    /// Stopped before the commit was sent; nothing was saved.
    CommitCancelled,
    UnknownBrowse,
    BrowseBusy,
    StaleBrowse,
    /// The user stopped it with `CancelBrowse`.
    BrowseCancelled,
    /// A filter names a column the table does not have, or a value it cannot compare.
    InvalidFilter,
    InvalidChange,
    /// A copy of a result the Core does not hold.
    UnknownResult,
    /// A copy with no column, an index out of range or an `IN` list of several columns.
    InvalidSelection,
    Storage,
    /// The saved session could not be written (18.3).
    SessionStorage(crate::StorageProblem),
    /// The query history could not be read or written (20.4).
    HistoryStorage(crate::HistoryProblem),
    SecretStore,
    ConnectionsFile(ConnectionsFileProblem),
    Update(UpdateProblem),
    Internal,
    /// Markers with no value, each name once, in the order they appear. Nothing ran (29.6).
    ParametersMissing {
        names: Vec<String>,
    },
    /// The statement takes no values. `statement` counts from 0, as `StatementSpan::index`.
    /// Nothing ran.
    ParametersNotAllowed {
        statement: u32,
        reason: ParameterRefusal,
    },
    /// The value of this name, or a `$1` or `?` beside names, cannot be sent. Nothing ran.
    ParameterInvalid {
        name: String,
    },
}

/// Server-side error details; `position` is the 1-based character offset into the statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseError {
    pub sqlstate: String,
    pub message: String,
    pub detail: Option<String>,
    pub hint: Option<String>,
    pub position: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorInfo {
    pub kind: ErrorKind,
    pub message: String,
    pub database: Option<DatabaseError>,
    /// What the server showed, when it could not be accepted.
    pub identity: Option<Box<IdentityProblem>>,
}
