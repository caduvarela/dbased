//! Table details and DDL (docs/PROJECT.md Part 19). Plain data only: names, types and SQL are
//! the server's own text, and everything the UI has to put into words is an enum.

use crate::TableName;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DetailObject {
    /// A table or a view; the Core finds out which.
    Relation(TableName),
    /// Has only `DetailSection::Ddl`; the other sections are not applicable.
    Routine {
        schema: String,
        name: String,
        /// As in `MetadataItemKind`.
        arguments: String,
        procedure: bool,
    },
    // @NOTE: like a routine, the ones below have only `DetailSection::Ddl`.
    Trigger {
        table: TableName,
        name: String,
    },
    Sequence {
        schema: String,
        name: String,
    },
    Event {
        schema: String,
        name: String,
    },
    Role {
        name: String,
        /// As in `MetadataItemKind`.
        host: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DetailSection {
    Columns,
    Indexes,
    Keys,
    Triggers,
    Ddl,
}

/// The answer for one section of one object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Details {
    Columns {
        summary: ObjectSummary,
        columns: Vec<ColumnDetail>,
    },
    Indexes(Vec<IndexDetail>),
    Keys {
        own: Vec<KeyDetail>,
        referenced_by: Vec<ReferenceDetail>,
        limits: Vec<DetailLimit>,
    },
    Triggers(Vec<TriggerDetail>),
    Ddl(Ddl),
    /// An answer, not a failure.
    Unavailable(DetailUnavailable),
}

/// What a list cannot tell, so that the UI says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailLimit {
    /// Checks and constraint names are only in the DDL.
    ChecksOnlyInDdl,
    /// "Referenced by" lists only the tables the user has access to.
    OnlyVisibleTables,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailUnavailable {
    NotApplicable,
    /// The database does not show triggers to this user, which is not the same as none.
    TriggersHidden,
    SourceHidden,
    Aggregate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationKind {
    Table,
    Partitioned,
    Partition,
    View,
    MaterializedView,
    Virtual,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectSummary {
    pub kind: RelationKind,
    pub comment: Option<String>,
    pub owner: Option<String>,
    pub engine: Option<String>,
    pub partitions: u64,
    /// `None`: not cheap to know, or it could not be read.
    pub size: Option<ObjectSize>,
    pub rows: RowEstimate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectSize {
    pub table_bytes: u64,
    pub index_bytes: u64,
    /// `false` is shown as "about".
    pub exact: bool,
}

/// Never an exact count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowEstimate {
    About(u64),
    NotAnalyzed,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnDetail {
    /// From 1, in table order.
    pub position: u32,
    pub name: String,
    pub type_name: String,
    pub nullable: bool,
    /// The expression, without the word `DEFAULT`.
    pub default: Option<String>,
    pub primary_key: bool,
    pub foreign_key: bool,
    pub extras: Vec<ColumnExtra>,
    /// Only when it is not the default one.
    pub collation: Option<String>,
    pub comment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColumnExtra {
    IdentityAlways,
    IdentityByDefault,
    Generated {
        /// `None`: the database does not report it.
        expression: Option<String>,
        stored: bool,
    },
    AutoIncrement,
    OnUpdate {
        expression: String,
    },
    Invisible,
    /// `NOT NULL` holds for new rows only: older ones may be `NULL` (Postgres 18).
    NotNullNotValidated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexDetail {
    pub name: String,
    /// The key columns, in index order.
    pub columns: Vec<IndexColumn>,
    pub unique: bool,
    pub method: Option<String>,
    pub condition: Option<IndexCondition>,
    pub included: Vec<String>,
    pub size_bytes: Option<u64>,
    /// Empty for an index in normal use.
    pub states: Vec<IndexState>,
    /// The kind of key this index is behind.
    pub backs: Option<IndexKeyKind>,
    pub comment: Option<String>,
    /// The full statement, when the database has one.
    pub definition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexColumn {
    /// A column name or an expression. `None`: an expression the database does not report.
    pub expression: Option<String>,
    pub descending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexCondition {
    Text(String),
    /// A partial index whose condition is only in its definition.
    NotReported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexState {
    Invalid,
    Invisible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexKeyKind {
    Primary,
    Unique,
    Exclusion,
}

/// A constraint of the object itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyDetail {
    pub kind: KeyKind,
    /// `None`: the database does not report constraint names.
    pub name: Option<String>,
    pub columns: Vec<String>,
    /// Empty for a key that is validated and enforced.
    pub states: Vec<KeyState>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyKind {
    Primary,
    Unique,
    Foreign {
        target: TableName,
        /// In the order of `KeyDetail::columns`.
        target_columns: Vec<String>,
        on_update: ReferentialAction,
        on_delete: ReferentialAction,
    },
    Check {
        condition: String,
    },
    Exclusion {
        condition: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferentialAction {
    NoAction,
    Restrict,
    Cascade,
    SetNull,
    SetDefault,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyState {
    NotValidated,
    NotEnforced,
    /// Compares a period for overlap or cover: `WITHOUT OVERLAPS`, `PERIOD` (Postgres 18).
    Temporal,
}

/// A foreign key of another table (or of this one) that points here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceDetail {
    pub table: TableName,
    pub name: Option<String>,
    /// Columns of `table`.
    pub columns: Vec<String>,
    /// Columns of the object asked about, in the order of `columns`.
    pub referenced_columns: Vec<String>,
    pub on_update: ReferentialAction,
    pub on_delete: ReferentialAction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerDetail {
    pub name: String,
    /// `None`, like an empty `events`: the database keeps only the statement.
    pub timing: Option<TriggerTiming>,
    pub events: Vec<TriggerEvent>,
    /// The function or the body, in one line.
    pub action: Option<String>,
    pub enabled: TriggerEnabled,
    /// The partitioned table this trigger was cloned from.
    pub from_parent: Option<TableName>,
    pub definition: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerTiming {
    Before,
    After,
    InsteadOf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TriggerEvent {
    Insert,
    /// `columns` is empty when any column fires it.
    Update {
        columns: Vec<String>,
    },
    Delete,
    Truncate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerEnabled {
    Yes,
    No,
    ReplicaOnly,
    Always,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ddl {
    /// Starts with the `INCOMPLETE` comment when there are gaps, so a copy cannot lose it.
    pub sql: String,
    pub origin: DdlOrigin,
    /// What the object has that the text does not.
    pub gaps: Vec<DdlGap>,
    pub notes: Vec<DdlNote>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DdlOrigin {
    /// Written by DBased from the catalog.
    Rebuilt,
    /// The server's own statement.
    Server,
    /// The text as it was stored.
    AsTyped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DdlGap {
    NewerServer {
        major: u32,
    },
    TypedTable {
        type_name: String,
    },
    InvalidIndex {
        name: String,
    },
    ForeignKeyChecksOff,
    OtherGrantor,
    SecurityLabel,
    DetachPending {
        parent: String,
    },
    Extension {
        name: String,
    },
    TriggersHidden,
    /// A parent changed after the table was created, so the order of its columns cannot be
    /// rebuilt.
    ColumnOrder,
    /// A constraint the table only inherits, whose name or validation creating the table again
    /// would not give (Postgres).
    InheritedConstraint {
        name: String,
    },
    /// A virtual column the table only inherits has another expression than its parent's, and
    /// the server refuses to set it (Postgres 18).
    InheritedExpression {
        column: String,
    },
    /// Named by the server.
    Other {
        description: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DdlNote {
    SeparatePartitions(u64),
    SeparateChildren(u64),
    /// A trigger or routine created under another `sql_mode` than the connection's.
    SqlMode {
        object: String,
        mode: String,
    },
    /// A role may have a password, which is never read.
    PasswordNotShown,
    /// Settings kept with a role may hold secrets: only their number is told.
    RoleSettings(u64),
    /// This user may not read the last value of the sequence.
    LastValueHidden,
}
