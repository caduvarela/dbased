//! Shapes and rows shared by the unit tests of the pure modules and of each dialect.

use dbased_commands::{ColumnReadOnly, Value};

use super::{LoadedRow, ShapeColumn, ShapeIdentity, TableKind, TableShape};
use crate::TableRef;

pub(crate) fn column(name: &str, decode_type: &str, assign_type: Option<&str>) -> ShapeColumn {
    ShapeColumn {
        name: name.to_owned(),
        declared_type: decode_type.to_owned(),
        nullable: true,
        has_default: false,
        read_only: None,
        decode_type: decode_type.to_owned(),
        assign_type: assign_type.map(str::to_owned),
        collation: None,
    }
}

/// `items(id PRIMARY KEY, name, qty, total GENERATED)`; the assign types read like Postgres'.
pub(crate) fn items(identity: ShapeIdentity) -> TableShape {
    let mut total = column("total", "int4", Some("integer"));
    total.read_only = Some(ColumnReadOnly::Generated);
    TableShape {
        table: TableRef {
            schema: "public".to_owned(),
            name: "items".to_owned(),
        },
        kind: TableKind::Table,
        columns: vec![
            column("id", "int4", Some("integer")),
            column("name", "text", Some("text")),
            column("qty", "int4", Some("integer")),
            total,
        ],
        identity,
        read_only: None,
        rows_from_children: false,
        row_estimate: None,
        filter: Vec::new(),
    }
}

pub(crate) fn primary_key() -> ShapeIdentity {
    ShapeIdentity::PrimaryKey { columns: vec![0] }
}

pub(crate) fn loaded(id: i64, name: &str, qty: i64) -> LoadedRow {
    LoadedRow {
        values: vec![
            Value::Int(id),
            Value::Text(name.to_owned()),
            Value::Int(qty),
            Value::Int(qty * 2),
        ],
        rowid: None,
    }
}
