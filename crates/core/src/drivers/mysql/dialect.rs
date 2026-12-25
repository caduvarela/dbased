use dbased_commands::Value;

use super::values::is_binary_type;
use crate::browse::{Bind, EditDialect, ShapeColumn, TableShape, Template, hex};

/// The MySQL forms of docs/PROJECT.md 13.3.
pub(super) struct MysqlDialect;

pub(super) static DIALECT: MysqlDialect = MysqlDialect;

/// `NO PAD`, so a trailing space is a difference; `utf8mb4_bin` would ignore it (13.3).
const EXACT_COLLATION: &str = "utf8mb4_0900_bin";

fn is_binary(column: &ShapeColumn) -> bool {
    is_binary_type(&column.decode_type)
}

/// The column as the browse reads it. A `FLOAT` is widened first, because its own rendering
/// keeps about six digits and would not tell neighbouring values apart.
fn rendered(name: &str, column: &ShapeColumn) -> String {
    if column.decode_type == "FLOAT" {
        format!("CAST({name} + 0e0 AS CHAR)")
    } else {
        format!("CAST({name} AS CHAR)")
    }
}

/// A loaded value as what is bound: binary stays bytes, everything else is its text.
fn bind_of(value: &Value) -> Bind {
    let text = match value {
        Value::Null => return Bind::Null,
        Value::Bytes(bytes) => return Bind::Bytes(bytes.clone()),
        Value::Bool(true) => "1".to_owned(),
        Value::Bool(false) => "0".to_owned(),
        Value::Int(number) => number.to_string(),
        Value::Float(number) => number.to_string(),
        Value::Decimal(text)
        | Value::Text(text)
        | Value::Timestamp(text)
        | Value::Date(text)
        | Value::Time(text)
        | Value::Uuid(text)
        | Value::Json(text)
        | Value::Unknown(text) => text.clone(),
    };
    Bind::Text(text)
}

/// `CAST(? AS ct)`, or a bare `?` for strings and binary values.
fn operand(out: &mut Template, column: &ShapeColumn, value: &Value) {
    match (&column.assign_type, is_binary(column)) {
        (Some(target), false) => {
            out.sql("CAST(")
                .bind(bind_of(value))
                .sql(" AS ")
                .sql(target)
                .sql(")");
        }
        _ => {
            out.bind(bind_of(value));
        }
    }
}

impl EditDialect for MysqlDialect {
    fn quote_identifier(&self, identifier: &str) -> String {
        super::quote_identifier(identifier)
    }

    fn select_list(&self, shape: &TableShape) -> String {
        let items: Vec<String> = shape
            .columns
            .iter()
            .map(|column| {
                let name = self.quote_identifier(&column.name);
                if is_binary(column) {
                    name
                } else {
                    rendered(&name, column)
                }
            })
            .collect();
        items.join(", ")
    }

    // @NOTE: no cast, so a string key compares under the column's own collation.
    fn assigned(&self, out: &mut Template, _column: &ShapeColumn, text: &str) {
        out.bind(Bind::Text(text.to_owned()));
    }

    fn key_operand(&self, out: &mut Template, column: &ShapeColumn, value: &Value) {
        operand(out, column, value);
    }

    fn key_match(&self, out: &mut Template, column: &ShapeColumn, value: &Value) {
        out.sql(&self.quote_identifier(&column.name)).sql(" = ");
        operand(out, column, value);
        // @NOTE: a string key compares under its column's collation, which may call different
        // texts equal; the exact term tells them apart.
        if column.assign_type.is_none() && !is_binary(column) {
            out.sql(" AND ");
            self.value_match(out, column, value);
        }
    }

    fn value_match(&self, out: &mut Template, column: &ShapeColumn, value: &Value) {
        let name = self.quote_identifier(&column.name);
        if is_binary(column) {
            out.sql(&name).sql(" <=> ").bind(bind_of(value));
            return;
        }
        out.sql(&rendered(&name, column))
            .sql(" COLLATE ")
            .sql(EXACT_COLLATION)
            .sql(" <=> CAST(");
        operand(out, column, value);
        out.sql(" AS CHAR)");
    }

    fn default_values_insert(&self, table_sql: &str) -> String {
        format!("INSERT INTO {table_sql} () VALUES ()")
    }

    fn literal(&self, bind: &Bind) -> String {
        match bind {
            Bind::Null => "NULL".to_owned(),
            Bind::Text(text) => quoted(text),
            Bind::Int(number) => number.to_string(),
            Bind::Float(number) => format!("{number:?}"),
            Bind::Bytes(bytes) => format!("X'{}'", hex(bytes)),
        }
    }
}

/// A string literal under the default `sql_mode`, where the backslash escapes.
fn quoted(text: &str) -> String {
    let mut literal = String::with_capacity(text.len() + 2);
    literal.push('\'');
    for character in text.chars() {
        match character {
            '\'' => literal.push_str("''"),
            '\\' => literal.push_str("\\\\"),
            '\0' => literal.push_str("\\0"),
            '\u{1a}' => literal.push_str("\\Z"),
            other => literal.push(other),
        }
    }
    literal.push('\'');
    literal
}
