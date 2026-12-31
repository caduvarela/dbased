/// One variant per `CoreError` variant (docs/PROJECT.md 11.2); the mapping lives in `core`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    Connection,
    Authentication,
    Tls,
    /// The server has no TLS at all; the UI offers an explicit unencrypted retry (docs/PROJECT.md 5.3).
    TlsUnsupported,
    Timeout,
    Configuration,
    Database,
    Protocol,
    SessionClosed,
    CancelFailed,
    NotImplemented,
    Unsupported,
    PasswordRequired,
    /// The saved connection has an SSH tunnel, written by a newer version. Nothing was opened.
    NeedsNewerVersion,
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
    /// The commit failed and the database undid the changes itself.
    CommitRolledBack,
    /// Stopped before the commit was sent; nothing was saved.
    CommitCancelled,
    UnknownBrowse,
    BrowseBusy,
    StaleBrowse,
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
    Internal,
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
}
