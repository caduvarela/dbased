//! The fixed table shapes the fake browses (docs/PROJECT.md 13.10). Rows are computed from
//! their index; applied changes live in a per-table overlay.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::samples;
use crate::{
    BrowseColumn, BrowseReadOnly, ColumnMeta, ColumnReadOnly, DatabaseKind, EditValue, RowIdentity,
    TableName, Value,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum FakeTable {
    /// Primary key.
    Users,
    /// Unique index, no primary key.
    Orders,
    /// No identity.
    Invoices,
    /// A view.
    ActiveUsers,
    /// Not listed by the explorer: its `BrowseMore` stays in flight until the browse or the
    /// connection is closed, like the `sleep` statement.
    Sleep,
    /// Not listed either: one value per case of the value viewer (23.8).
    Samples,
}

pub(super) struct Shape {
    pub columns: Vec<BrowseColumn>,
    pub identity: RowIdentity,
    pub read_only: Option<BrowseReadOnly>,
}

impl FakeTable {
    pub fn find(kind: DatabaseKind, table: &TableName) -> Option<Self> {
        if kind == DatabaseKind::Sqlite {
            return None;
        }
        match (table.schema.as_str(), table.name.as_str()) {
            ("public", "users") => Some(Self::Users),
            ("public", "orders") => Some(Self::Orders),
            ("sales", "invoices") => Some(Self::Invoices),
            ("public", "active_users") => Some(Self::ActiveUsers),
            ("public", "sleep") => Some(Self::Sleep),
            ("public", "samples") => Some(Self::Samples),
            _ => None,
        }
    }

    pub fn shape(self) -> Shape {
        match self {
            Self::Samples => Shape {
                columns: vec![
                    column("id", "bigint", false),
                    column("label", "text", false),
                    column("value", "text", true),
                    column("payload", "jsonb", true),
                    column("markup", "xml", true),
                    column("data", "bytea", true),
                ],
                identity: RowIdentity::PrimaryKey { columns: vec![0] },
                read_only: None,
            },
            Self::Users | Self::Sleep => Shape {
                columns: vec![
                    with_default(column("id", "bigint", false)),
                    column("email", "text", false),
                    column("nickname", "text", true),
                ],
                identity: RowIdentity::PrimaryKey { columns: vec![0] },
                read_only: None,
            },
            Self::Orders => Shape {
                columns: vec![
                    identity_always(column("id", "bigint", false)),
                    column("user_id", "bigint", false),
                    column("total", "numeric", false),
                ],
                identity: RowIdentity::UniqueIndex {
                    name: "orders_id_key".to_string(),
                    columns: vec![0],
                },
                read_only: None,
            },
            Self::Invoices => Shape {
                columns: vec![
                    with_default(column("id", "bigint", false)),
                    column("paid_at", "timestamp", true),
                ],
                identity: RowIdentity::None,
                read_only: None,
            },
            Self::ActiveUsers => Shape {
                columns: vec![column("id", "bigint", true), column("email", "text", true)],
                identity: RowIdentity::None,
                read_only: Some(BrowseReadOnly::View),
            },
        }
    }

    /// What the server's statistics would say; SQLite keeps none and a view has none.
    pub fn row_estimate(self, kind: DatabaseKind) -> Option<u64> {
        match self {
            Self::ActiveUsers => None,
            // @NOTE: never analyzed, as in the table details.
            Self::Invoices if kind == DatabaseKind::Postgres => None,
            _ => Some(self.base_rows()),
        }
    }

    fn base_rows(self) -> u64 {
        match self {
            Self::Users | Self::Sleep => 500,
            Self::Orders => 450,
            Self::Invoices => 30,
            Self::ActiveUsers => 100,
            Self::Samples => samples::ROWS,
        }
    }

    fn base_row(self, index: u64) -> Vec<Value> {
        let id = Value::Int(index as i64 + 1);
        let email = Value::Text(format!("user{}@example.com", index + 1));
        match self {
            Self::Users | Self::Sleep => {
                let nickname = if index.is_multiple_of(5) {
                    Value::Null
                } else {
                    Value::Text(format!("user {}", index + 1))
                };
                vec![id, email, nickname]
            }
            Self::Orders => vec![
                id,
                Value::Int((index % 500) as i64 + 1),
                Value::Decimal(format!("{index}.{:02}", index % 100)),
            ],
            Self::Invoices => {
                let paid_at = if index.is_multiple_of(3) {
                    Value::Null
                } else {
                    Value::Timestamp(format!("2026-01-{:02} 12:00:00", index % 28 + 1))
                };
                vec![id, paid_at]
            }
            Self::ActiveUsers => vec![id, email],
            Self::Samples => samples::row(index),
        }
    }
}

fn column(name: &str, type_name: &str, nullable: bool) -> BrowseColumn {
    BrowseColumn {
        meta: ColumnMeta {
            name: name.to_string(),
            type_name: type_name.to_string(),
            nullable: Some(nullable),
        },
        has_default: false,
        read_only: None,
    }
}

fn with_default(column: BrowseColumn) -> BrowseColumn {
    BrowseColumn {
        has_default: true,
        ..column
    }
}

fn identity_always(column: BrowseColumn) -> BrowseColumn {
    BrowseColumn {
        has_default: true,
        read_only: Some(ColumnReadOnly::IdentityAlways),
        ..column
    }
}

/// A row with the key that orders it; keys are never reused.
#[derive(Debug, Clone)]
pub(super) struct KeyedRow {
    pub key: u64,
    pub values: Vec<Value>,
}

/// One table as the applied changes left it.
pub(super) struct TableData {
    table: FakeTable,
    edited: HashMap<u64, Vec<Value>>,
    deleted: HashSet<u64>,
    inserted: BTreeMap<u64, Vec<Value>>,
    next_key: u64,
}

impl TableData {
    pub fn new(table: FakeTable) -> Self {
        Self {
            table,
            edited: HashMap::new(),
            deleted: HashSet::new(),
            inserted: BTreeMap::new(),
            next_key: table.base_rows(),
        }
    }

    /// Up to `limit` rows in key order, starting after the key `last`.
    pub fn rows_after(&self, last: Option<u64>, limit: usize) -> Vec<KeyedRow> {
        let first = last.map_or(0, |key| key + 1);
        let base = (first..self.table.base_rows()).filter(|key| !self.deleted.contains(key));
        let inserted = self.inserted.range(first..).map(|(key, _)| *key);
        base.chain(inserted)
            .filter_map(|key| self.row(key).map(|values| KeyedRow { key, values }))
            .take(limit)
            .collect()
    }

    pub fn row(&self, key: u64) -> Option<Vec<Value>> {
        if let Some(values) = self.inserted.get(&key) {
            return Some(values.clone());
        }
        if key >= self.table.base_rows() || self.deleted.contains(&key) {
            return None;
        }
        let values = self.edited.get(&key).cloned();
        Some(values.unwrap_or_else(|| self.table.base_row(key)))
    }

    pub fn update(&mut self, key: u64, cells: &[(u32, EditValue)]) {
        let Some(mut values) = self.row(key) else {
            return;
        };
        assign(&self.table.shape().columns, &mut values, cells);
        match self.inserted.get_mut(&key) {
            Some(inserted) => *inserted = values,
            None => {
                self.edited.insert(key, values);
            }
        }
    }

    pub fn delete(&mut self, key: u64) {
        if self.inserted.remove(&key).is_none() {
            self.deleted.insert(key);
        }
    }

    pub fn insert(&mut self, cells: &[(u32, EditValue)]) {
        let key = self.next_key;
        self.next_key += 1;
        let columns = self.table.shape().columns;
        let mut values: Vec<Value> = columns
            .iter()
            .map(|column| {
                if column.has_default {
                    Value::Int(key as i64 + 1)
                } else {
                    Value::Null
                }
            })
            .collect();
        assign(&columns, &mut values, cells);
        self.inserted.insert(key, values);
    }
}

/// `Default` leaves the value a new row already has.
fn assign(columns: &[BrowseColumn], values: &mut [Value], cells: &[(u32, EditValue)]) {
    for (index, edit) in cells {
        let index = *index as usize;
        let (Some(column), Some(value)) = (columns.get(index), values.get_mut(index)) else {
            continue;
        };
        match edit {
            EditValue::Text(text) => *value = typed_value(&column.meta.type_name, text),
            EditValue::Null => *value = Value::Null,
            EditValue::Default => {}
        }
    }
}

fn typed_value(type_name: &str, text: &str) -> Value {
    match type_name {
        "bigint" => text
            .parse()
            .map_or_else(|_| Value::Unknown(text.to_string()), Value::Int),
        "numeric" => Value::Decimal(text.to_string()),
        "timestamp" => Value::Timestamp(text.to_string()),
        _ => Value::Text(text.to_string()),
    }
}
