use dbased_commands::Value;

use crate::browse::{
    Bind, EditDialect, ShapeColumn, TableKind, TableShape, Template, hex, quoted_text,
};

/// The Postgres forms of docs/PROJECT.md 13.3: values travel as text and the server converts them.
pub(super) struct PostgresDialect;

pub(super) static DIALECT: PostgresDialect = PostgresDialect;

/// Types read as they are, without the cast to text: `bpchar` must keep its padding and `bytea`
/// stays raw bytes (docs/PROJECT.md 13.1).
pub(super) fn is_read_raw(decode_type: &str) -> bool {
    matches!(
        decode_type.to_ascii_lowercase().as_str(),
        "text" | "varchar" | "bpchar" | "name" | "bytea"
    )
}

fn type_of(column: &ShapeColumn) -> &str {
    column.assign_type.as_deref().unwrap_or("text")
}

/// A loaded value as the text the server parses back.
fn text_of(value: &Value) -> Bind {
    let text = match value {
        Value::Null => return Bind::Null,
        Value::Bool(true) => "true".to_owned(),
        Value::Bool(false) => "false".to_owned(),
        Value::Int(number) => number.to_string(),
        Value::Float(number) => number.to_string(),
        Value::Bytes(bytes) => format!("\\x{}", hex(bytes)),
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

impl EditDialect for PostgresDialect {
    fn quote_identifier(&self, identifier: &str) -> String {
        super::quote_identifier(identifier)
    }

    fn select_list(&self, shape: &TableShape) -> String {
        let items: Vec<String> = shape
            .columns
            .iter()
            .map(|column| {
                let name = self.quote_identifier(&column.name);
                if is_read_raw(&column.decode_type) {
                    name
                } else {
                    format!("CAST({name} AS text)")
                }
            })
            .collect();
        if shape.rows_from_children {
            return format!("CAST(tableoid AS bigint), {}", items.join(", "));
        }
        items.join(", ")
    }

    fn hidden_select_items(&self, shape: &TableShape) -> usize {
        usize::from(shape.rows_from_children)
    }

    // @NOTE: `ctid` repeats between the partitions or children of a table.
    fn keyless_order(&self, shape: &TableShape) -> Option<String> {
        (shape.kind == TableKind::Table).then(|| "tableoid, ctid".to_owned())
    }

    fn origin_match(&self, out: &mut Template, origin: i64) {
        out.sql("tableoid = CAST(")
            .bind(Bind::Text(origin.to_string()))
            .sql(" AS oid)");
    }

    fn assigned(&self, out: &mut Template, column: &ShapeColumn, text: &str) {
        out.sql("CAST(")
            .bind(Bind::Text(text.to_owned()))
            .sql(" AS ")
            .sql(type_of(column))
            .sql(")");
    }

    fn key_operand(&self, out: &mut Template, column: &ShapeColumn, value: &Value) {
        out.sql("CAST(")
            .bind(text_of(value))
            .sql(" AS ")
            .sql(type_of(column))
            .sql(")");
    }

    // @NOTE: the plain term can use the key index; the exact one tells apart values that the
    // type or a nondeterministic collation calls equal.
    fn key_match(&self, out: &mut Template, column: &ShapeColumn, value: &Value) {
        out.sql(&self.quote_identifier(&column.name)).sql(" = ");
        self.key_operand(out, column, value);
        out.sql(" AND ");
        self.value_match(out, column, value);
    }

    fn value_match(&self, out: &mut Template, column: &ShapeColumn, value: &Value) {
        out.sql("CAST(")
            .sql(&self.quote_identifier(&column.name))
            .sql(" AS text) COLLATE \"C\" IS NOT DISTINCT FROM CAST(CAST(")
            .bind(text_of(value))
            .sql(" AS ")
            .sql(type_of(column))
            .sql(") AS text)");
    }

    fn literal(&self, bind: &Bind) -> String {
        match bind {
            Bind::Null => "NULL".to_owned(),
            Bind::Text(text) => quoted_text(text),
            Bind::Int(number) => number.to_string(),
            Bind::Float(number) => format!("{number:?}"),
            Bind::Bytes(bytes) => format!("'\\x{}'", hex(bytes)),
        }
    }
}
