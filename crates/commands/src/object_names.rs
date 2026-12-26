//! The names of a connection's objects, as the global search loads them, and the columns
//! autocomplete asks for (docs/PROJECT.md 14.6, 15.6).

use crate::{ErrorInfo, TableName};

/// How many tables, views and routines one connection's answer holds at most.
pub const OBJECT_NAME_LIMIT: usize = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectKind {
    /// Materialized views count as views, partitioned tables as tables.
    Table,
    View,
    Function,
    Procedure,
}

/// One row of a search: overloads of a routine are one name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectName {
    pub kind: ObjectKind,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaObjects {
    pub schema: String,
    /// May be empty.
    pub objects: Vec<ObjectName>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ObjectNames {
    pub schemas: Vec<SchemaObjects>,
    /// The cap was reached; which names are missing is unspecified.
    pub truncated: bool,
    /// Tables and views are complete, routines are missing.
    pub routines_error: Option<ErrorInfo>,
    /// The schemas an unqualified name is looked up in, in order, as a new session starts.
    pub search_path: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnInfo {
    pub name: String,
    pub type_name: String,
    pub nullable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableColumns {
    /// Spelled as it was asked for.
    pub table: TableName,
    /// In table order.
    pub columns: Vec<ColumnInfo>,
}
