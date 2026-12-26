use std::path::PathBuf;

use crate::{
    BrowseId, ChangeSet, ConnectionId, ConnectionSettings, CsvOptions, ExecuteTarget, MetadataNode,
    PasswordSource, PasswordUpdate, RequestId, ResultId, TabId, TableName,
};

/// Requests the UI sends to the Core. No `PartialEq`: secrets cannot be compared.
#[derive(Debug, Clone)]
pub enum Command {
    SaveConnection {
        request: RequestId,
        id: Option<ConnectionId>,
        settings: ConnectionSettings,
        password: PasswordUpdate,
    },
    DeleteConnection {
        request: RequestId,
        id: ConnectionId,
    },
    TestConnection {
        request: RequestId,
        id: Option<ConnectionId>,
        settings: ConnectionSettings,
        password: PasswordSource,
    },
    Connect {
        request: RequestId,
        id: ConnectionId,
        password: PasswordSource,
    },
    Disconnect {
        request: RequestId,
        id: ConnectionId,
    },
    OpenTab {
        tab: TabId,
        connection: ConnectionId,
    },
    CloseTab {
        tab: TabId,
    },
    Execute {
        request: RequestId,
        tab: TabId,
        script: String,
        target: ExecuteTarget,
    },
    /// `request` is the `Execute` request to stop.
    Cancel {
        tab: TabId,
        request: RequestId,
    },
    FetchRows {
        result: ResultId,
        start: u64,
        count: u32,
    },
    ReleaseResult {
        result: ResultId,
    },
    /// Reusing a live `browse` id replaces it.
    OpenBrowse {
        request: RequestId,
        browse: BrowseId,
        connection: ConnectionId,
        table: TableName,
    },
    BrowseMore {
        request: RequestId,
        browse: BrowseId,
    },
    /// Frees the buffer; no reply. A no-op for an unknown id.
    CloseBrowse {
        browse: BrowseId,
    },
    PreviewChanges {
        request: RequestId,
        browse: BrowseId,
        changes: ChangeSet,
    },
    ApplyChanges {
        request: RequestId,
        browse: BrowseId,
        changes: ChangeSet,
    },
    /// Streams a fresh run of ONE statement to `path` (docs/PROJECT.md 3.3). The terminal event
    /// is `ExportFinished` or `RequestFailed`.
    ExportCsv {
        request: RequestId,
        connection: ConnectionId,
        /// The tab the statement was run from, whose schema and settings the export takes.
        tab: Option<TabId>,
        sql: String,
        path: PathBuf,
        options: CsvOptions,
    },
    /// `request` is the `ExportCsv` request to stop; a no-op when it is not running.
    CancelExport {
        request: RequestId,
    },
    LoadChildren {
        request: RequestId,
        connection: ConnectionId,
        node: MetadataNode,
    },
    /// The names of every object of a connected connection. The terminal event is
    /// `ObjectNamesLoaded` or `RequestFailed`.
    LoadObjectNames {
        request: RequestId,
        connection: ConnectionId,
    },
    /// The columns of the named tables and views of a connected connection. A table that does
    /// not exist, or is not visible, is left out, and one named twice is answered once. The terminal event is
    /// `ColumnsLoaded` or `RequestFailed`.
    LoadColumns {
        request: RequestId,
        connection: ConnectionId,
        tables: Vec<TableName>,
    },
    /// Creates an empty SQLite database file, only on the user's explicit request: connecting
    /// never does (docs/PROJECT.md 12.2). An existing file is left untouched and fails the
    /// request. The terminal event is `RequestCompleted` or `RequestFailed`.
    CreateDatabaseFile {
        request: RequestId,
        path: PathBuf,
    },
}
