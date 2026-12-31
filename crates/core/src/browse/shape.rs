use dbased_commands::{
    BrowseColumn, BrowseInfo, BrowseReadOnly, ColumnMeta, ColumnReadOnly, ResultId, RowIdentity,
};

use super::filter::FilterTerm;
use crate::TableRef;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableKind {
    Table,
    View,
    VirtualTable,
    ForeignTable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeColumn {
    pub name: String,
    /// What the grid header shows.
    pub declared_type: String,
    pub nullable: bool,
    pub has_default: bool,
    pub read_only: Option<ColumnReadOnly>,
    /// The type name the driver's value decoder keys on; domains are resolved to their base type
    /// (docs/PROJECT.md 13.1).
    pub decode_type: String,
    /// What a bound text is converted to: the Postgres type without its modifier, or the MySQL
    /// `CAST` target; `None` when the driver binds the text as is (13.3).
    pub assign_type: Option<String>,
    /// SQLite key columns: the collation of the index that makes them unique, which is the one
    /// paging must order and compare by.
    pub collation: Option<String>,
}

/// Which row identity a table has (docs/PROJECT.md 13.2). Columns are indexes into the shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShapeIdentity {
    PrimaryKey {
        columns: Vec<u32>,
    },
    UniqueIndex {
        name: String,
        columns: Vec<u32>,
    },
    /// SQLite; `alias` is the hidden column name that is not shadowed by a real column.
    RowId {
        alias: String,
    },
    None,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TableShape {
    pub table: TableRef,
    pub kind: TableKind,
    pub columns: Vec<ShapeColumn>,
    pub identity: ShapeIdentity,
    pub read_only: Option<BrowseReadOnly>,
    /// Postgres inheritance: the rows also come from child tables, so each one is loaded with
    /// the table it lives in and matched in that table alone.
    pub rows_from_children: bool,
    /// The server's statistics, read with the shape (docs/PROJECT.md 26.2).
    pub row_estimate: Option<u64>,
    /// Only these rows are read and counted (docs/PROJECT.md 33.1); empty for the whole table.
    pub filter: Vec<FilterTerm>,
}

impl TableShape {
    /// The key columns that order and page the table; empty for `RowId` and `None`.
    pub fn key_columns(&self) -> &[u32] {
        match &self.identity {
            ShapeIdentity::PrimaryKey { columns } | ShapeIdentity::UniqueIndex { columns, .. } => {
                columns
            }
            ShapeIdentity::RowId { .. } | ShapeIdentity::None => &[],
        }
    }

    pub fn has_identity(&self) -> bool {
        self.identity != ShapeIdentity::None
    }

    /// Whether pages follow a key (`true`) or an offset (`false`).
    pub fn pages_by_key(&self) -> bool {
        !self.key_columns().is_empty() || matches!(self.identity, ShapeIdentity::RowId { .. })
    }

    pub fn info(&self, result: ResultId) -> BrowseInfo {
        let columns = self
            .columns
            .iter()
            .map(|column| BrowseColumn {
                meta: ColumnMeta {
                    name: column.name.clone(),
                    type_name: column.declared_type.clone(),
                    nullable: Some(column.nullable),
                },
                has_default: column.has_default,
                read_only: column.read_only,
            })
            .collect();
        let identity = match &self.identity {
            ShapeIdentity::PrimaryKey { columns } => RowIdentity::PrimaryKey {
                columns: columns.clone(),
            },
            ShapeIdentity::UniqueIndex { name, columns } => RowIdentity::UniqueIndex {
                name: name.clone(),
                columns: columns.clone(),
            },
            ShapeIdentity::RowId { .. } => RowIdentity::RowId,
            ShapeIdentity::None => RowIdentity::None,
        };
        BrowseInfo {
            result,
            columns,
            identity,
            read_only: self.read_only,
            row_estimate: self.row_estimate,
            sort: None,
        }
    }
}

/// Picks the identity of 13.2 from what a driver found: the primary key first, else the unique
/// index with the fewest columns, then the smallest name. Every candidate already passed the
/// driver's own tests (not partial, no expressions, valid).
pub fn choose_identity(
    primary: Option<Vec<u32>>,
    mut unique: Vec<(String, Vec<u32>)>,
    columns: &[ShapeColumn],
) -> ShapeIdentity {
    if let Some(columns) = primary {
        return ShapeIdentity::PrimaryKey { columns };
    }
    unique.retain(|(_, indexes)| {
        !indexes.is_empty()
            && indexes.iter().all(|index| {
                columns
                    .get(*index as usize)
                    .is_some_and(|column| !column.nullable)
            })
    });
    unique.sort_by(|left, right| {
        left.1
            .len()
            .cmp(&right.1.len())
            .then_with(|| left.0.cmp(&right.0))
    });
    match unique.into_iter().next() {
        Some((name, columns)) => ShapeIdentity::UniqueIndex { name, columns },
        None => ShapeIdentity::None,
    }
}
