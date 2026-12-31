use std::path::PathBuf;

use crate::{
    ApplyOutcome, AvailableUpdate, BrowseId, BrowseInfo, ColumnMeta, ColumnOrigin, ConnectionId,
    ConnectionState, ConnectionSummary, CopyOutcome, CountOutcome, Details, DownloadedUpdate,
    ErrorInfo, ExecutionStatus, ExportNote, ExportStatus, FileConflict, FileStamp, FolderSummary,
    HistoryPage, ImportCounts, ImportPlan, ListLimit, LoadedRows, MetadataItem, MetadataNode,
    ObjectNames, RequestId, ResultId, ResultOutcome, SessionState, SortKey, StatementSpan, TabId,
    TableColumns, TransactionInfo, Value, ValuePart,
};

/// Notifications the Core sends back to the UI.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Both full lists in display order, after load and every change: the folders, and the
    /// connections of each folder followed by those of the root.
    ConnectionsChanged {
        folders: Vec<FolderSummary>,
        connections: Vec<ConnectionSummary>,
    },
    ConnectionStateChanged {
        id: ConnectionId,
        state: ConnectionState,
    },
    ConnectionSaved {
        request: RequestId,
        id: ConnectionId,
    },
    /// Terminal event of delete, test, connect and disconnect.
    RequestCompleted {
        request: RequestId,
    },
    RequestFailed {
        request: RequestId,
        error: ErrorInfo,
    },
    TabClosed {
        tab: TabId,
    },
    SessionStateChanged {
        tab: TabId,
        state: SessionState,
    },
    /// A tab's transaction opened, changed or ended (`None`). Not a request's answer.
    TransactionChanged {
        tab: TabId,
        transaction: Option<TransactionInfo>,
    },
    /// The session ended with a transaction open and nobody committing or rolling it back:
    /// the database discarded those changes. Sent for a lost connection, and also when a tab,
    /// a connection or a changed setting closes it.
    ChangesLost {
        tab: TabId,
        statements: u32,
    },
    /// The tab's session was found gone before anything was sent, and what was asked for runs on
    /// a new one: settings and temporary tables started over.
    SessionReplaced {
        tab: TabId,
    },
    ExecutionStarted {
        request: RequestId,
        tab: TabId,
        statements: Vec<StatementSpan>,
    },
    ResultStarted {
        result: ResultId,
        columns: Vec<ColumnMeta>,
    },
    ResultProgress {
        result: ResultId,
        rows_buffered: u64,
    },
    ResultFinished {
        result: ResultId,
        outcome: ResultOutcome,
    },
    /// A `Paused` result is now `MoreRows`: its statement is no longer open.
    PauseEnded {
        result: ResultId,
    },
    /// The statement ran again: every row of the result was replaced at once, so rows fetched
    /// before are stale.
    RowsReplaced {
        result: ResultId,
        columns: Vec<ColumnMeta>,
    },
    ExecutionFinished {
        request: RequestId,
        status: ExecutionStatus,
    },
    RowsWindow {
        result: ResultId,
        start: u64,
        rows: Vec<Vec<Value>>,
        /// As `FetchRows` asked.
        whole: bool,
    },
    /// Terminal event of a `FetchValue` that did not fail.
    ValueLoaded {
        request: RequestId,
        part: ValuePart,
    },
    /// Terminal event of a `SaveValue` that did not fail.
    ValueSaved {
        request: RequestId,
        path: PathBuf,
        bytes: u64,
    },
    /// Terminal event of a `SaveQuery` or a `RenameQueryFile` that did not fail: where the
    /// query now is.
    QuerySaved {
        request: RequestId,
        file: PathBuf,
        /// What the file holds now; `None` when only its name changed.
        stamp: Option<FileStamp>,
    },
    /// Terminal event of a `SaveQuery` that expected other content in the file. Nothing was
    /// written.
    QueryConflict {
        request: RequestId,
        file: PathBuf,
        conflict: FileConflict,
    },
    /// Terminal event of a `CopyRows` that did not fail.
    RowsCopied {
        request: RequestId,
        outcome: CopyOutcome,
    },
    /// Terminal event of a `CountRows` that did not fail.
    RowsCounted {
        request: RequestId,
        outcome: CountOutcome,
    },
    ChildrenLoaded {
        request: RequestId,
        connection: ConnectionId,
        node: MetadataNode,
        items: Vec<MetadataItem>,
        /// What the list cannot show.
        limits: Vec<ListLimit>,
    },
    /// Terminal event of a `LoadObjectNames` that did not fail.
    ObjectNamesLoaded {
        request: RequestId,
        connection: ConnectionId,
        names: ObjectNames,
    },
    /// Terminal event of a `LoadColumns` that did not fail.
    ColumnsLoaded {
        request: RequestId,
        connection: ConnectionId,
        tables: Vec<TableColumns>,
    },
    /// Terminal event of a `LoadDetails` that did not fail.
    DetailsLoaded {
        request: RequestId,
        details: Details,
    },
    /// The statements of a tab may have changed where its session finds unqualified names. Not
    /// a request's answer; sent before `ExecutionFinished`. A session that closes or resets is
    /// back on the connection's default, with no event.
    SearchPathChanged {
        tab: TabId,
        schemas: Vec<String>,
    },
    BrowseOpened {
        request: RequestId,
        browse: BrowseId,
        info: BrowseInfo,
        rows: LoadedRows,
    },
    /// Terminal event of `SortBrowse`: the rows are new ones.
    BrowseSorted {
        request: RequestId,
        browse: BrowseId,
        sort: Option<SortKey>,
        rows: LoadedRows,
    },
    /// Terminal event of `SortResult`.
    ResultSorted {
        request: RequestId,
        result: ResultId,
        sort: Option<SortKey>,
    },
    /// Terminal event of `BrowseMore`.
    BrowseRows {
        request: RequestId,
        browse: BrowseId,
        rows: LoadedRows,
    },
    ChangesPreview {
        request: RequestId,
        browse: BrowseId,
        sql: String,
    },
    /// Also reports a conflict or a database error of the apply: those are not
    /// `RequestFailed`.
    ChangesApplied {
        request: RequestId,
        browse: BrowseId,
        outcome: ApplyOutcome,
    },
    /// The browse no longer reflects what its connection points to: its rows stay readable,
    /// and it takes nothing but a new `OpenBrowse` or a close.
    BrowseStale {
        browse: BrowseId,
    },
    /// The Core closed the browse because its connection was deleted.
    BrowseClosed {
        browse: BrowseId,
    },
    /// Dropped when the event channel is full; `ExportFinished` carries the final counts.
    ExportProgress {
        request: RequestId,
        rows_written: u64,
        bytes_written: u64,
    },
    /// Terminal event of an export that did not fail.
    ExportFinished {
        request: RequestId,
        status: ExportStatus,
        rows_written: u64,
        bytes_written: u64,
        notes: Vec<ExportNote>,
    },
    /// Terminal event of a `LoadSourceTable` that did not fail.
    SourceTableLoaded {
        request: RequestId,
        /// `schema.name` as `ExportFormat::SqlInsert` takes it; `None` when no single table
        /// is certain.
        table: Option<String>,
    },
    /// Terminal event of a `LoadColumnOrigins` that did not fail: one for each column. `None`
    /// is an expression, or a column whose table is not certain.
    ColumnOriginsLoaded {
        request: RequestId,
        origins: Vec<Option<ColumnOrigin>>,
    },
    ConnectionsFileRead {
        request: RequestId,
        plan: Box<ImportPlan>,
    },
    /// Terminal event of an `ImportConnections` that wrote what was agreed to.
    ConnectionsImported {
        request: RequestId,
        counts: ImportCounts,
    },
    /// Terminal event of a `CheckForUpdate` that did not fail; `None`: this is the newest.
    UpdateChecked {
        request: RequestId,
        available: Option<AvailableUpdate>,
    },
    /// Dropped when the event channel is full.
    UpdateProgress {
        request: RequestId,
        bytes: u64,
        total: u64,
    },
    /// Terminal event of a `DownloadUpdate` that did not fail.
    UpdateDownloaded {
        request: RequestId,
        update: DownloadedUpdate,
    },
    /// Statements run on the connection may have changed its schema, so metadata loaded
    /// before is stale. At most one per execution, sent before `ExecutionFinished`; also sent
    /// when a commit publishes a change made earlier in the same tab (docs/PROJECT.md 4.2).
    MetadataInvalidated {
        connection: ConnectionId,
    },
    /// Terminal event of a `CountHistoryOverLimits` that did not fail.
    HistoryOverLimits {
        request: RequestId,
        entries: u64,
    },
    /// Terminal event of a `SearchHistory` that did not fail.
    HistoryLoaded {
        request: RequestId,
        page: HistoryPage,
    },
    /// Not tied to a request (startup, config file).
    Error {
        error: ErrorInfo,
    },
}
