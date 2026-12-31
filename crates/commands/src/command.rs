use std::path::PathBuf;

use crate::{
    BrowseId, ChangeSet, ConnectionId, ConnectionSettings, CopyFormat, CopySelection, CountTarget,
    DetailObject, DetailSection, ExecuteTarget, ExportFormat, FolderId, HistoryId, HistoryQuery,
    HostKey, ImportAction, ImportPlanId, LimitKey, Limits, MetadataNode, Parameters,
    PasswordSource, PasswordUpdate, QueryTarget, QueryText, RequestId, ResultId, RowFilter,
    SaveSource, SaveTarget, SavedText, SessionLayout, SettingValue, SettingsTable, SortKey, TabId,
    TableName, TransactionEnd, TransactionMode,
};

/// Requests the UI sends to the Core. No `PartialEq`: secrets cannot be compared.
#[derive(Debug, Clone)]
pub enum Command {
    SaveConnection {
        request: RequestId,
        id: Option<ConnectionId>,
        settings: ConnectionSettings,
        password: PasswordUpdate,
        /// The SSH password or passphrase.
        ssh_secret: PasswordUpdate,
        /// Used only for a new connection.
        folder: Option<FolderId>,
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
        ssh_secret: PasswordSource,
    },
    Connect {
        request: RequestId,
        id: ConnectionId,
        password: PasswordSource,
        ssh_secret: PasswordSource,
    },
    /// Saves the key the user was shown as that server's, in DBased's own `known_hosts`. The
    /// terminal event is `RequestCompleted` or `RequestFailed`.
    TrustHostKey {
        request: RequestId,
        key: HostKey,
    },
    /// Removes it, from DBased's own file only. The same terminal events.
    ForgetHostKey {
        request: RequestId,
        key: HostKey,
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
        /// The user agreed to the writes; a connection that asks refuses them otherwise (16.5).
        confirmed: bool,
        /// The values of the script's `:name` parameters.
        parameters: Parameters,
    },
    /// `request` is the `Execute` request to stop.
    Cancel {
        tab: TabId,
        request: RequestId,
    },
    /// Stops waiting for the server to answer the `Cancel` of `request`: the tab's session is
    /// closed, and with it an open transaction. No reply of its own.
    GiveUpCancel {
        tab: TabId,
        request: RequestId,
    },
    /// What this tab does from the next run on; `None` follows its connection. Not saved, and
    /// an open transaction stays open. No reply.
    SetTransactionMode {
        tab: TabId,
        mode: Option<TransactionMode>,
    },
    /// The rows of a portion for what this tab runs and loads from now on; `None` follows
    /// `rows_per_query`. Not saved. No reply.
    SetPortionRows {
        tab: TabId,
        rows: Option<u64>,
    },
    /// Commits or rolls back the tab's transaction, whoever opened it. A paused result is
    /// drained first; `Cancel` takes `request` and then nothing is committed. The terminal
    /// event is `RequestCompleted` or `RequestFailed`, after `TransactionChanged`.
    EndTransaction {
        request: RequestId,
        tab: TabId,
        end: TransactionEnd,
    },
    /// The user agreed that the tab's next `Execute` may save `statements` waiting ones, the
    /// number `ErrorKind::ImplicitCommit` gave. Only that run takes it. No reply.
    AllowImplicitCommit {
        tab: TabId,
        statements: u32,
    },
    /// Reads more of a result that is `Paused` or `MoreRows`: `rows` of them, or the
    /// tab's portion. A statement still open is read on; otherwise it runs again and the
    /// rows are replaced (`RowsReplaced`). Progress and `ResultFinished` follow, and the
    /// terminal event is `RequestCompleted` or `RequestFailed`. `Cancel` takes `request`.
    LoadMore {
        request: RequestId,
        tab: TabId,
        result: ResultId,
        rows: Option<u64>,
    },
    FetchRows {
        result: ResultId,
        start: u64,
        count: u32,
        /// Without it each text and each run of bytes comes cut to what a cell draws.
        whole: bool,
    },
    /// The terminal event is `ValueLoaded` or `RequestFailed` (docs/PROJECT.md 23.8).
    FetchValue {
        request: RequestId,
        result: ResultId,
        row: u64,
        column: u32,
        limit: u64,
    },
    /// The terminal event is `ValueSaved` or `RequestFailed`.
    SaveValue {
        request: RequestId,
        source: SaveSource,
        target: SaveTarget,
    },
    ReleaseResult {
        result: ResultId,
    },
    /// Builds the text of a selection of a result's loaded rows (docs/PROJECT.md 22.6). The
    /// terminal event is `RowsCopied` or `RequestFailed`. A newer copy cancels the one running.
    CopyRows {
        request: RequestId,
        result: ResultId,
        selection: CopySelection,
        format: CopyFormat,
    },
    /// `request` is the `CopyRows` request to stop; a no-op when it is not running.
    CancelCopy {
        request: RequestId,
    },
    /// Reusing a live `browse` id replaces it.
    OpenBrowse {
        request: RequestId,
        browse: BrowseId,
        connection: ConnectionId,
        table: TableName,
        /// Every later portion, sort, count and export of this browse follows it.
        filter: Option<RowFilter>,
    },
    BrowseMore {
        request: RequestId,
        browse: BrowseId,
    },
    /// Stops the `OpenBrowse`, `BrowseMore` or `SortBrowse` of `request` on the server. That
    /// request ends with `RequestFailed` and `ErrorKind::BrowseCancelled`. A no-op when it is
    /// not running.
    CancelBrowse {
        request: RequestId,
    },
    /// Streams the table of a browse to `path`, with its filter and order. Staged changes are
    /// not in it. Ends as `Export` does, and `CancelExport` stops it.
    ExportBrowse {
        request: RequestId,
        browse: BrowseId,
        path: PathBuf,
        format: ExportFormat,
    },
    /// Where each column of a query's result comes from (docs/PROJECT.md 33.1). The terminal
    /// event is `ColumnOriginsLoaded` or `RequestFailed`.
    LoadColumnOrigins {
        request: RequestId,
        result: ResultId,
    },
    /// Reads the rows again in this order, on the server; `None` is the order of the key
    /// (docs/PROJECT.md 32.5). The terminal event is `BrowseSorted` or `RequestFailed`, which
    /// leaves the rows and the order as they were.
    SortBrowse {
        request: RequestId,
        browse: BrowseId,
        sort: Option<SortKey>,
    },
    /// Orders the loaded rows of a result in memory; `None` is the order they arrived in.
    /// Every later `FetchRows`, copy and value read follows it. Rows loaded afterwards are at
    /// the end until it is sent again. The terminal event is `ResultSorted` or
    /// `RequestFailed`.
    SortResult {
        request: RequestId,
        result: ResultId,
        sort: Option<SortKey>,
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
        confirmed: bool,
    },
    /// Streams a fresh run of ONE statement to `path` (docs/PROJECT.md 3.3). The terminal event
    /// is `ExportFinished` or `RequestFailed`.
    Export {
        request: RequestId,
        connection: ConnectionId,
        /// The tab the statement was run from, whose schema and settings the export takes.
        tab: Option<TabId>,
        sql: String,
        path: PathBuf,
        format: ExportFormat,
        confirmed: bool,
        /// Those of the run that made the result being exported.
        parameters: Parameters,
    },
    /// `request` is the `Export` request to stop; a no-op when it is not running.
    CancelExport {
        request: RequestId,
    },
    /// An exact count, never run by itself (docs/PROJECT.md 26.2). The terminal event is
    /// `RowsCounted` or `RequestFailed`.
    CountRows {
        request: RequestId,
        target: CountTarget,
    },
    /// `request` is the `CountRows` request to stop; a no-op when it is not running.
    CancelCount {
        request: RequestId,
    },
    /// The table all columns of a result come from, to fill in the name of an `INSERT`
    /// (docs/PROJECT.md 22.5). The terminal event is `SourceTableLoaded` or `RequestFailed`.
    LoadSourceTable {
        request: RequestId,
        result: ResultId,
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
    /// One view of a table, view or routine of a connected connection (docs/PROJECT.md 19.3).
    /// It only reads. The terminal event is `DetailsLoaded` or `RequestFailed`.
    LoadDetails {
        request: RequestId,
        connection: ConnectionId,
        object: DetailObject,
        section: DetailSection,
    },
    /// Writes the text of a query tab to a file (docs/PROJECT.md 32.7). The terminal event is
    /// `QuerySaved`, `QueryConflict` or `RequestFailed`.
    SaveQuery {
        request: RequestId,
        target: QueryTarget,
        text: QueryText,
    },
    /// Gives a query file another name in its folder, keeping its extension. An existing
    /// file is never replaced. The terminal event is `QuerySaved` or `RequestFailed`.
    RenameQueryFile {
        request: RequestId,
        file: PathBuf,
        name: String,
    },
    /// Creates an empty SQLite database file, only on the user's explicit request: connecting
    /// never does (docs/PROJECT.md 12.2). An existing file is left untouched and fails the
    /// request. The terminal event is `RequestCompleted` or `RequestFailed`.
    CreateDatabaseFile {
        request: RequestId,
        path: PathBuf,
    },
    /// `id: None` creates one, last. This and the three below end with `ConnectionsChanged`,
    /// then `RequestCompleted`; or with `RequestFailed` and nothing changed.
    SaveFolder {
        request: RequestId,
        id: Option<FolderId>,
        name: String,
    },
    /// Its connections move to the end of the root; none is deleted.
    DeleteFolder {
        request: RequestId,
        id: FolderId,
    },
    /// `before: None` means last.
    MoveFolder {
        request: RequestId,
        id: FolderId,
        before: Option<FolderId>,
    },
    /// `before: None` means last in `folder`.
    MoveConnection {
        request: RequestId,
        id: ConnectionId,
        folder: Option<FolderId>,
        before: Option<ConnectionId>,
    },
    /// Writes the named connections and folders to a file, never with a password
    /// (docs/PROJECT.md 33.3). The terminal event is `RequestCompleted` or `RequestFailed`.
    ExportConnections {
        request: RequestId,
        path: PathBuf,
        folders: Vec<FolderId>,
        connections: Vec<ConnectionId>,
    },
    /// Plans an import; nothing is written. The terminal event is `ConnectionsFileRead` or
    /// `RequestFailed`.
    ReadConnectionsFile {
        request: RequestId,
        path: PathBuf,
    },
    /// Writes what the user agreed to, all or nothing. The terminal event is
    /// `ConnectionsImported`, after `ConnectionsChanged`; or `ConnectionsFileRead` with a new
    /// plan when the file or the saved connections changed; or `RequestFailed`.
    ImportConnections {
        request: RequestId,
        path: PathBuf,
        plan: ImportPlanId,
        /// One for each connection of the plan, in its order.
        actions: Vec<ImportAction>,
    },
    /// Asks GitHub for a newer version, only when the user allowed it or asked now
    /// (docs/PROJECT.md 33.5). The terminal event is `UpdateChecked` or `RequestFailed`.
    CheckForUpdate {
        request: RequestId,
    },
    /// Downloads and verifies what the last check found. The terminal event is
    /// `UpdateDownloaded` or `RequestFailed`.
    DownloadUpdate {
        request: RequestId,
    },
    /// `request` is the `DownloadUpdate` request to stop; a no-op when it is not running.
    CancelUpdate {
        request: RequestId,
    },
    /// Verifies the downloaded file again and starts it. The UI quits on `RequestCompleted`.
    InstallUpdate {
        request: RequestId,
    },
    /// How many history entries `limits` would delete. The terminal event is
    /// `HistoryOverLimits` or `RequestFailed`.
    CountHistoryOverLimits {
        request: RequestId,
        limits: Limits,
    },
    /// Ends with `RequestCompleted` or `RequestFailed`.
    SetLimits {
        request: RequestId,
        /// The values that changed. They apply from the next action on and are written to
        /// `[limits]` (docs/PROJECT.md Part 24); a default removes its key.
        changes: Vec<(LimitKey, u64)>,
    },
    /// Writes one key of the config file. The terminal event is `RequestCompleted` or
    /// `RequestFailed`.
    SaveSetting {
        request: RequestId,
        table: SettingsTable,
        key: String,
        value: SettingValue,
    },
    /// Only the changed texts, and always the whole layout.
    SaveSession {
        request: RequestId,
        layout: Box<SessionLayout>,
        texts: Vec<SavedText>,
    },
    /// Turning it off also deletes the saved files (18.6).
    SetSessionSaving {
        request: RequestId,
        enabled: bool,
    },
    /// The terminal event is `HistoryLoaded` or `RequestFailed` (docs/PROJECT.md 20.6).
    SearchHistory {
        request: RequestId,
        query: HistoryQuery,
    },
    /// This and the two below end with `RequestCompleted` or `RequestFailed`. An unknown id
    /// completes.
    DeleteHistoryEntry {
        request: RequestId,
        id: HistoryId,
    },
    ClearHistory {
        request: RequestId,
    },
    /// Writes the setting; turning it off also deletes every entry (20.5).
    SetHistoryKeeping {
        request: RequestId,
        enabled: bool,
    },
}
