//! Table browse and row editing DTOs (docs/PROJECT.md 13.7). Plain data only.

use std::fmt;

use crate::{ColumnMeta, DatabaseError, ErrorInfo, ResultId, SortKey, Value};

/// Browse id, allocated by the UI from a process-wide counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BrowseId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TableName {
    pub schema: String,
    pub name: String,
}

/// Only the rows where every column equals its value, by the column's own `=`
/// (docs/PROJECT.md 33.1).
#[derive(Debug, Clone, PartialEq)]
pub struct RowFilter {
    /// Never empty.
    pub conditions: Vec<FilterCondition>,
}

#[derive(Clone, PartialEq)]
pub struct FilterCondition {
    pub column: String,
    /// Whole, never `Null` and never cut for the grid.
    pub value: Value,
}

// @NOTE: the value may be personal data, so it is never printed.
impl fmt::Debug for FilterCondition {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FilterCondition")
            .field("column", &self.column)
            .finish_non_exhaustive()
    }
}

/// The table column a result column shows. Its foreign keys are in `DetailSection::Keys`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnOrigin {
    pub table: TableName,
    pub column: String,
    /// The statement names the table once, so columns of it in one row are of one row of it.
    pub table_named_once: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowseInfo {
    /// Rows are read with `FetchRows`.
    pub result: ResultId,
    /// In table order.
    pub columns: Vec<BrowseColumn>,
    pub identity: RowIdentity,
    /// `None`: editable, or editable only by opting into `KeyMode::AllColumns` when
    /// `identity` is `RowIdentity::None`.
    pub read_only: Option<BrowseReadOnly>,
    /// The server's statistics when the table was opened, never a count; `None` when it has
    /// none (docs/PROJECT.md 26.2).
    pub row_estimate: Option<u64>,
    /// The order the rows were read in; `None` is the order of the key.
    pub sort: Option<SortKey>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowseColumn {
    /// Name, declared type, nullability.
    pub meta: ColumnMeta,
    pub has_default: bool,
    pub read_only: Option<ColumnReadOnly>,
}

/// What tells one row from another (docs/PROJECT.md 13.2). Columns are indexes into
/// `BrowseInfo::columns`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowIdentity {
    PrimaryKey {
        columns: Vec<u32>,
    },
    UniqueIndex {
        name: String,
        columns: Vec<u32>,
    },
    /// The SQLite hidden row id.
    RowId,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowseReadOnly {
    View,
    VirtualTable,
    ForeignTable,
    ReadOnlyConnection,
    /// The server can show two different key values as the same text, so no row can be
    /// matched exactly.
    InexactKey,
    /// The table's engine cannot roll back, so a failed apply would leave part of it written.
    NonTransactional,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnReadOnly {
    Generated,
    IdentityAlways,
    Binary,
    Unsupported,
}

/// The state of a browse buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadedRows {
    pub count: u64,
    pub end: BrowseEnd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowseEnd {
    MoreAvailable,
    EndOfTable,
    CapReached,
}

/// Which columns find the row of an update or a delete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyMode {
    Identity,
    /// The explicit opt-in for tables without a row identity.
    AllColumns,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeSet {
    pub key: KeyMode,
    pub changes: Vec<RowChange>,
}

/// `row` is an index into the browse buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowChange {
    Update {
        row: u64,
        cells: Vec<CellEdit>,
    },
    /// Columns not named take their default.
    Insert {
        cells: Vec<CellEdit>,
    },
    Delete {
        row: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellEdit {
    /// Index into `BrowseInfo::columns`.
    pub column: u32,
    pub value: EditValue,
}

/// Typed text is converted to the column's type by the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditValue {
    Text(String),
    Null,
    /// Only in an insert.
    Default,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChangeCounts {
    pub updated: u64,
    pub inserted: u64,
    pub deleted: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Delete,
    Update,
    Insert,
}

impl ChangeCounts {
    pub fn record(&mut self, kind: ChangeKind) {
        match kind {
            ChangeKind::Delete => self.deleted += 1,
            ChangeKind::Update => self.updated += 1,
            ChangeKind::Insert => self.inserted += 1,
        }
    }
}

/// How an apply that reached its transaction ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// Committed. `rows` is the reloaded buffer; `reload_error` says why there is none.
    Applied {
        counts: ChangeCounts,
        rows: Option<LoadedRows>,
        reload_error: Option<ErrorInfo>,
    },
    /// The answer to the commit never came, so the changes may or may not be saved. The
    /// browse takes nothing but a new `OpenBrowse` afterwards.
    Unknown { error: ErrorInfo },
    /// Nothing was written. `change` is a position in the change set as sent; `None` means
    /// the commit itself failed.
    RolledBack {
        change: Option<u32>,
        reason: ChangeRejection,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeRejection {
    /// The statement matched `matched` rows instead of exactly one.
    Conflict {
        matched: u64,
    },
    Database(DatabaseError),
}
