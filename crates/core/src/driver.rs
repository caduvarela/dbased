use dbased_commands::CoreSentence;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use dbased_commands::{
    ColumnMeta, DetailObject, DetailSection, Details, LimitKey, Limits, ListLimit, MetadataItem,
    MetadataItemKind, MetadataNode, ObjectNames, Value,
};
use futures_util::future::BoxFuture;
use tokio::sync::{RwLock, mpsc};
use tokio_util::sync::{CancellationToken, WaitForCancellationFutureOwned};

use crate::browse::{ApplyReport, BrowsePage, EditDialect, EditPlan, PageCursor, TableShape};
use crate::portion::PortionGate;
use crate::{
    ControlReport, CoreError, DatabaseErrorInfo, Portion, Resume, TransactionControl, UserSql,
};

/// Backend identifier captured when a session opens (`pg_backend_pid()` /
/// `CONNECTION_ID()`), used by cancellation (docs/PROJECT.md 2.1, 3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TableRef {
    pub schema: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewRef {
    pub schema: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routine {
    pub schema: String,
    pub name: String,
    /// The argument list as the server prints it, without parentheses; it tells overloads apart.
    pub arguments: String,
    pub kind: RoutineKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoutineKind {
    Function { return_type: String },
    Procedure,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
}

/// The items of one group of the tree (docs/PROJECT.md 33.2) and what it cannot show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ObjectList {
    pub items: Vec<MetadataItem>,
    pub limits: Vec<ListLimit>,
}

impl ObjectList {
    /// Cuts what was read past `limit`, which says that there is more, and sorts the rest.
    pub(crate) fn new(
        mut items: Vec<MetadataItem>,
        limit: usize,
        mut limits: Vec<ListLimit>,
    ) -> Self {
        if items.len() > limit {
            items.truncate(limit);
            let shown = u64::try_from(limit).unwrap_or(u64::MAX);
            limits.push(ListLimit::Cut { shown });
        }
        items.sort_by_cached_key(sort_key);
        Self { items, limits }
    }
}

// @NOTE: triggers and accounts can share a name, which their table or host tells apart.
fn sort_key(item: &MetadataItem) -> (String, Option<String>) {
    let second = match &item.kind {
        MetadataItemKind::Trigger { table } => Some(table.clone()),
        MetadataItemKind::Role { host, .. } => host.clone(),
        _ => None,
    };
    (item.name.clone(), second)
}

/// What a tab's session holds that changes what a statement means there (docs/PROJECT.md 3.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionContext {
    /// Names and values only the driver that read them understands, applied in order.
    pub settings: Vec<(String, String)>,
    /// Temporary tables and views, which no other session can see.
    pub temporary_objects: Vec<String>,
}

/// The two result caps of docs/PROJECT.md 2.3; whichever is reached first wins. A driver's
/// own are its ceiling; the user's `max_rows` and `max_result_mb` apply below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionLimits {
    pub max_rows: u64,
    pub max_bytes: usize,
}

impl Default for SessionLimits {
    /// The most the user can ask for, so that no ceiling lies below a setting.
    fn default() -> Self {
        let mut highest = Limits::default();
        highest.set(LimitKey::MaxRows, u64::MAX);
        highest.set(LimitKey::MaxResultMb, u64::MAX);
        Self::from(&highest)
    }
}

impl From<&Limits> for SessionLimits {
    fn from(limits: &Limits) -> Self {
        Self {
            max_rows: limits.get(LimitKey::MaxRows),
            max_bytes: limits.max_result_bytes(),
        }
    }
}

impl SessionLimits {
    /// The lower of each cap.
    pub(crate) fn within(self, ceiling: Self) -> Self {
        Self {
            max_rows: self.max_rows.min(ceiling.max_rows),
            max_bytes: self.max_bytes.min(ceiling.max_bytes),
        }
    }
}

/// How long a tab's session waits for a server to answer a cancel, and how the user ends the
/// wait. Shared, so it reaches a statement that already holds the session.
#[derive(Debug, Clone, Default)]
pub struct CancelPatience(Arc<Mutex<Patience>>);

#[derive(Debug, Default)]
struct Patience {
    in_transaction: Duration,
    give_up: CancellationToken,
}

impl CancelPatience {
    // @NOTE: two plain values, so a poisoned lock holds no broken invariant.
    fn lock(&self) -> MutexGuard<'_, Patience> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts the patience of a new request. `in_transaction` counts while a transaction holds
    /// the user's work; outside one the driver's own waits apply.
    pub fn renew(&self, in_transaction: Duration) {
        *self.lock() = Patience {
            in_transaction,
            give_up: CancellationToken::new(),
        };
    }

    pub fn give_up(&self) {
        self.lock().give_up.cancel();
    }

    pub fn in_transaction(&self) -> Duration {
        self.lock().in_transaction
    }

    /// Ends when the user gives up on the current request.
    pub fn given_up(&self) -> WaitForCancellationFutureOwned {
        self.lock().give_up.clone().cancelled_owned()
    }
}

/// Why the Core asked the server to stop a statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelReason {
    User,
    RowCap,
    MemoryCap,
    /// The receiving end of the sink went away.
    ConsumerGone,
    /// The portion asked for is loaded and there are more rows (26.1).
    PortionEnd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    ClosedByCaller,
    /// The statement did not reach its terminal result within the drain timeout.
    DrainTimeout,
    HealthCheckFailed,
    ConnectionError,
    /// An `execute` future was dropped mid-operation, so protocol state is unknown.
    FutureDropped,
}

impl CloseReason {
    pub(crate) fn sentence(self) -> CoreSentence {
        match self {
            Self::ClosedByCaller => CoreSentence::SessionClosedByCaller,
            Self::DrainTimeout => CoreSentence::SessionDrainTimeout,
            Self::HealthCheckFailed => CoreSentence::SessionCheckFailed,
            Self::ConnectionError => CoreSentence::SessionConnectionError,
            Self::FutureDropped => CoreSentence::SessionInterrupted,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionHealth {
    Healthy,
    /// Alive and reusable like `Healthy`, but a user transaction is open: releasing the session
    /// rolls it back. Also reported when the driver cannot tell.
    InTransaction,
    /// SQLSTATE 25P02: alive, but the user's transaction needs a ROLLBACK.
    TransactionAborted,
    /// The session was closed; the next run needs a fresh one.
    Closed(CloseReason),
}

impl SessionHealth {
    pub(crate) fn within_transaction(self, open: bool) -> Self {
        match self {
            Self::Healthy if open => Self::InTransaction,
            other => other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementStatus {
    Completed,
    /// The server reported an error and the Core did not cancel.
    Failed,
    /// The Core issued a cancel for the user. The server outcome is in
    /// `server_error`: `None` means the server reported success and the
    /// statement may have taken effect.
    Cancelled,
    /// A row or memory cap stopped the statement (2.3).
    Truncated,
    /// The statement was stopped after a portion; there are more rows (26.1).
    MoreRows,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatementOutcome {
    pub status: StatementStatus,
    pub rows_received: u64,
    /// Only for statements that return no rows (2.3).
    pub rows_affected: Option<u64>,
    /// Rows received so far are kept but the result is incomplete.
    pub partial: bool,
    pub server_error: Option<DatabaseErrorInfo>,
    /// Set when the side-connection cancel itself failed (3.2: reported, not swallowed).
    pub cancel_error: Option<String>,
    /// The call carried more than one statement; at most the first one's rows were
    /// streamed. Callers must split scripts first (1.2 rule 2).
    pub extra_statements_discarded: bool,
    /// The database rolled back the user's open transaction on its own (12.5).
    pub transaction_rolled_back: bool,
    pub session: SessionHealth,
}

/// The table column a result column shows, as the server reported it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnSource {
    pub table: SourceTable,
    pub column: SourceColumn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceTable {
    /// A Postgres table, named only when a copy needs it.
    Oid(u32),
    Named {
        schema: Option<String>,
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceColumn {
    /// A Postgres attribute number.
    Number(i16),
    Named(String),
}

/// The names behind a `SourceTable::Oid`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedSource {
    pub table: TableRef,
    pub columns: Vec<NamedColumn>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedColumn {
    pub number: i16,
    pub name: String,
    pub generated: bool,
    /// A Postgres identity that only takes a value when told to.
    pub identity_always: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RowSinkMessage {
    /// Always first, exactly once (empty for statements without columns).
    Columns(Vec<ColumnMeta>),
    /// Where each column comes from, at most once, after `Columns`. A driver that cannot
    /// tell sends none.
    Origins(Vec<Option<ColumnSource>>),
    Row(Vec<Value>),
    /// A portion is loaded, there are more rows, and the statement waits for a `Resume`. Only
    /// from a sink whose portion keeps the statement open.
    Paused,
    /// Always last; also returned by `Session::execute`.
    Outcome(StatementOutcome),
}

/// Bounded channel the driver streams a result into; a full channel slows the read.
#[derive(Debug, Clone)]
pub struct RowSink {
    sender: mpsc::Sender<RowSinkMessage>,
    pub(crate) portion: Option<PortionGate>,
}

impl RowSink {
    pub fn channel(capacity: usize) -> (Self, mpsc::Receiver<RowSinkMessage>) {
        let (sender, receiver) = mpsc::channel(capacity.max(1));
        let sink = Self {
            sender,
            portion: None,
        };
        (sink, receiver)
    }

    /// A channel whose statement stops after `portion.rows` rows, if it is clearly read-only.
    /// The sender answers `RowSinkMessage::Paused`.
    pub fn portioned(
        capacity: usize,
        portion: Portion,
    ) -> (
        Self,
        mpsc::Receiver<RowSinkMessage>,
        mpsc::UnboundedSender<Resume>,
    ) {
        let (mut sink, receiver) = Self::channel(capacity);
        let (gate, resume) = PortionGate::new(portion);
        sink.portion = Some(gate);
        (sink, receiver, resume)
    }

    /// Whether a statement may wait at its portion.
    pub(crate) fn keeps_open(&self) -> bool {
        self.portion
            .as_ref()
            .is_some_and(|gate| gate.portion.keep_open)
    }

    /// For a session on which waiting would do harm.
    pub(crate) fn close_at_portion(&mut self) {
        if let Some(gate) = &mut self.portion {
            gate.portion.keep_open = false;
        }
    }

    /// Fails only when the receiver is gone.
    pub async fn send(&self, message: RowSinkMessage) -> Result<(), CoreError> {
        self.sender
            .send(message)
            .await
            .map_err(|_| CoreError::Connection(CoreSentence::ReceiverDropped.english().to_owned()))
    }
}

#[async_trait]
pub trait Driver: Send + Sync {
    /// Opens a dedicated session (one physical connection, outside the pool) (2.2).
    async fn open_session(&self) -> Result<Box<dyn Session>, CoreError>;

    /// Like `open_session`, but without the row and memory caps of 2.3: export is the one
    /// operation that must see the whole result (3.3).
    async fn open_export_session(&self) -> Result<Box<dyn Session>, CoreError>;

    async fn list_schemas(&self) -> Result<Vec<Schema>, CoreError>;
    async fn list_tables(&self, schema: &str) -> Result<Vec<TableRef>, CoreError>;
    async fn list_columns(&self, table: &TableRef) -> Result<Vec<Column>, CoreError>;
    async fn list_views(&self, schema: &str) -> Result<Vec<ViewRef>, CoreError>;
    async fn list_routines(&self, schema: &str) -> Result<Vec<Routine>, CoreError>;

    /// The columns of the tables and views that exist among `tables`, which are spelled as
    /// asked for (docs/PROJECT.md 15.3). Runs on the pool. Callers pass each table once.
    async fn columns_of(
        &self,
        tables: &[TableRef],
    ) -> Result<Vec<(TableRef, Vec<Column>)>, CoreError> {
        let mut found = Vec::new();
        for table in tables {
            let columns = self.list_columns(table).await?;
            if !columns.is_empty() {
                found.push((table.clone(), columns));
            }
        }
        Ok(found)
    }

    /// The names of at most `limit` tables, views and routines, outside the system schemas,
    /// and every such schema (docs/PROJECT.md 14.6). Runs on the pool, one query at a time.
    async fn object_names(&self, _limit: usize) -> Result<ObjectNames, CoreError> {
        Err(CoreError::NotImplemented("object_names"))
    }

    /// The triggers, sequences, events or roles under `node` with one query, reading at most
    /// one more than `limit`. Empty for a group this database cannot have.
    async fn list_objects(
        &self,
        _node: &MetadataNode,
        _limit: usize,
    ) -> Result<ObjectList, CoreError> {
        Err(CoreError::NotImplemented("this list of objects"))
    }

    /// One view of a table, view or routine (docs/PROJECT.md Part 19). Read-only, on the pool.
    /// A routine is only ever asked for its DDL.
    async fn details(
        &self,
        _object: &DetailObject,
        _section: DetailSection,
    ) -> Result<Details, CoreError> {
        Err(CoreError::NotImplemented("details"))
    }

    /// The shape of a table or view for a browse: columns, row identity, what is read-only
    /// (docs/PROJECT.md 13.2). Runs on the pool.
    async fn describe_table(&self, _table: &TableRef) -> Result<TableShape, CoreError> {
        Err(CoreError::NotImplemented("describe_table"))
    }

    /// The names of a table and of its columns `numbers`, for copying an `INSERT`
    /// (docs/PROJECT.md 22.5). `None` when the table is gone or the driver has no numbers.
    /// Read-only, on the pool.
    async fn name_source(
        &self,
        _table: u32,
        _numbers: &[i16],
    ) -> Result<Option<NamedSource>, CoreError> {
        Ok(None)
    }

    /// The table and column name of each `(table, column number)`, in one look; `None` for
    /// one the server no longer has or cannot number. Read-only, on the pool.
    async fn name_columns(
        &self,
        columns: &[(u32, i16)],
    ) -> Result<Vec<Option<(TableRef, String)>>, CoreError> {
        Ok(vec![None; columns.len()])
    }

    /// One portion of a browse: up to `limit` rows after `cursor`, values decoded like an
    /// ad-hoc `SELECT *` (13.1). Runs on the pool.
    async fn fetch_browse_page(
        &self,
        _shape: &TableShape,
        _cursor: &PageCursor,
        _limit: u64,
    ) -> Result<BrowsePage, CoreError> {
        Err(CoreError::NotImplemented("fetch_browse_page"))
    }

    /// Like `fetch_browse_page`, and `stop` ends the query on the server. A driver without one
    /// reads to the end.
    async fn fetch_browse_page_until(
        &self,
        shape: &TableShape,
        cursor: &PageCursor,
        limit: u64,
        _stop: &CancellationToken,
    ) -> Result<BrowsePage, CoreError> {
        self.fetch_browse_page(shape, cursor, limit).await
    }

    /// Lets the server refuse a filter value it cannot read, before the first page.
    async fn check_filter(&self, _shape: &TableShape) -> Result<(), CoreError> {
        Ok(())
    }

    /// Sends every row of the browse from `cursor` on to `sink`, outside the pool's budget.
    /// `false` when `stop` ended the read on the server.
    async fn stream_browse(
        &self,
        _shape: &TableShape,
        _cursor: &PageCursor,
        _sink: RowSink,
        _stop: &CancellationToken,
    ) -> Result<bool, CoreError> {
        Err(CoreError::NotImplemented("stream_browse"))
    }

    /// How many rows the table or view holds, those its filter keeps, asked on the pool. `None`
    /// when `stop` ended the count on the server.
    async fn count_table(
        &self,
        _shape: &TableShape,
        _stop: &CancellationToken,
    ) -> Result<Option<u64>, CoreError> {
        Err(CoreError::NotImplemented("count_table"))
    }

    /// Runs the whole plan in one transaction, all or nothing (13.6 steps 2 to 4). The only
    /// method that writes. Statement failures come back as `RolledBack`; `Err` is for
    /// everything before the transaction starts.
    async fn apply_edits(&self, _plan: &EditPlan) -> Result<ApplyReport, CoreError> {
        Err(CoreError::NotImplemented("apply_edits"))
    }

    /// The pure SQL forms of this driver; `None` when it cannot browse.
    fn edit_dialect(&self) -> Option<&'static dyn EditDialect> {
        None
    }

    /// The caps that bound a browse buffer too (2.3, 13.1).
    fn session_limits(&self) -> SessionLimits {
        SessionLimits::default()
    }

    /// Why the server can no longer be reached at all, once that is so (docs/PROJECT.md 28.6).
    /// Only a new driver gets back.
    fn lost(&self) -> Option<CoreError> {
        None
    }

    /// Resolves when `lost` may start to answer, which closing the driver also does. `None`
    /// for a driver that cannot be lost.
    fn loss(&self) -> Option<BoxFuture<'static, ()>> {
        None
    }

    /// Closes the pool. Callers close every session first: cancels use the pool (2.2).
    async fn close(&self);
}

/// Free constructor kept off `Driver` so `dyn Driver` stays usable.
#[async_trait]
pub trait DriverFactory {
    type Config: Send;

    async fn connect(config: Self::Config) -> Result<Box<dyn Driver>, CoreError>;
}

#[async_trait]
pub trait Session: Send {
    fn session_id(&self) -> SessionId;

    /// The caps of the statements run from now on.
    fn set_limits(&mut self, _limits: SessionLimits) {}

    fn set_cancel_patience(&mut self, _patience: CancelPatience) {}

    /// A cloneable handle that cancels this session's running statement from a separate
    /// connection. It stops working once the session releases its connection (3.2).
    fn cancel_handle(&self) -> CancelHandle;

    /// Runs ONE statement and streams its rows into the sink. On cancel it
    /// drains to the terminal result; it never returns with the statement
    /// still in flight (3.2). Server errors come back in the outcome; `Err` is
    /// for failures of the session itself.
    async fn execute(
        &mut self,
        sql: UserSql,
        sink: RowSink,
        token: CancellationToken,
    ) -> Result<StatementOutcome, CoreError>;

    /// Opens or ends a transaction. `Err` means the session is closed, and after a `Commit`
    /// that nobody can tell whether it happened (docs/PROJECT.md Part 27).
    async fn control(&mut self, _control: TransactionControl) -> Result<ControlReport, CoreError> {
        Err(CoreError::NotImplemented("transactions"))
    }

    /// The schemas the session looks unqualified names up in, in order, asked without
    /// disturbing its transaction (docs/PROJECT.md 15.3). `None` when the driver cannot say;
    /// `Err` means the session is closed.
    async fn search_path(&mut self) -> Result<Option<Vec<String>>, CoreError> {
        Ok(None)
    }

    /// What another session needs to read like this one, asked without disturbing its
    /// transaction. `Err` other than a database error means the session is closed.
    async fn session_context(&mut self) -> Result<SessionContext, CoreError> {
        Ok(SessionContext::default())
    }

    /// Takes over the settings another session of the same driver reported.
    async fn adopt_context(&mut self, _context: &SessionContext) -> Result<(), CoreError> {
        Ok(())
    }

    /// Cheap liveness probe (`SELECT 1`) used after a cancel (3.2).
    async fn health_check(&mut self) -> Result<SessionHealth, CoreError>;

    /// Whether the server still answers, asked without running a statement, so that nothing the
    /// user may still ask about changes (`ROW_COUNT()`, warnings). `false` means the session is
    /// closed.
    async fn is_alive(&mut self) -> bool {
        true
    }

    /// Closes the physical connection.
    async fn close(self: Box<Self>);
}

/// Driver-side cancel mechanism, addressed by backend id. Only `CancelHandle` calls it, and
/// only while the session still holds that backend's connection.
#[async_trait]
pub trait Canceller: Send + Sync {
    /// Issues a cancel from a SEPARATE connection (3.2).
    async fn cancel_backend(&self, backend: SessionId) -> Result<(), CoreError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelOutcome {
    /// The cancel was delivered to the server.
    Sent,
    /// The session already released its connection; nothing was sent.
    SessionClosed,
}

/// Cancels the statement of ONE live session. A cancel after the session released its
/// connection is a no-op, so it can never reach a stranger that reused the backend id.
#[derive(Clone)]
pub struct CancelHandle {
    backend: SessionId,
    canceller: Arc<dyn Canceller>,
    // @NOTE: `true` while the connection is held. Cancels hold the read side while sending and
    // the session takes the write side before dropping the socket, so none can follow the close.
    held: Arc<RwLock<bool>>,
}

impl CancelHandle {
    pub fn new(backend: SessionId, canceller: Arc<dyn Canceller>) -> Self {
        Self {
            backend,
            canceller,
            held: Arc::new(RwLock::new(true)),
        }
    }

    pub async fn cancel(&self) -> Result<CancelOutcome, CoreError> {
        let held = self.held.read().await;
        if !*held {
            return Ok(CancelOutcome::SessionClosed);
        }
        self.canceller.cancel_backend(self.backend).await?;
        Ok(CancelOutcome::Sent)
    }

    /// Called by the owning session right before it drops its connection.
    pub async fn mark_released(&self) {
        *self.held.write().await = false;
    }

    /// Cancel for the session's own abnormal-close path, which still holds the connection.
    pub async fn cancel_while_held(&self) -> Result<(), CoreError> {
        self.canceller.cancel_backend(self.backend).await
    }
}
