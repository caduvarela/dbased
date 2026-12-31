use dbased_commands::Value;

use crate::browse::{Bind, EditDialect, ShapeColumn, ShapeIdentity, TableShape, Template, hex};

/// The SQLite forms of docs/PROJECT.md 13.3: values keep the storage class they were loaded
/// with, and typed text becomes a number only when it is canonical.
pub(super) struct SqliteDialect;

pub(super) static DIALECT: SqliteDialect = SqliteDialect;

/// A loaded value as what is bound, keeping its storage class.
fn bind_of(value: &Value) -> Bind {
    match value {
        Value::Null => Bind::Null,
        Value::Int(number) => Bind::Int(*number),
        Value::Float(number) => Bind::Float(*number),
        Value::Bytes(bytes) => Bind::Bytes(bytes.clone()),
        Value::Bool(flag) => Bind::Int(i64::from(*flag)),
        Value::Decimal(text)
        | Value::Text(text)
        | Value::Timestamp(text)
        | Value::Date(text)
        | Value::Time(text)
        | Value::Uuid(text)
        | Value::Json(text)
        | Value::Unknown(text) => Bind::Text(text.clone()),
    }
}

/// Whether a column has no type affinity, so what is bound is stored as it is: no declared
/// type, `BLOB`, or `ANY` (which a `STRICT` table keeps untouched).
// @NOTE: the order of SQLite's own rules: `INT`, then the text names, then `BLOB`.
fn has_no_affinity(declared_type: &str) -> bool {
    let declared = declared_type.to_ascii_uppercase();
    if declared.is_empty() || declared == "ANY" {
        return true;
    }
    let converts_first = ["INT", "CHAR", "CLOB", "TEXT"]
        .iter()
        .any(|name| declared.contains(name));
    !converts_first && declared.contains("BLOB")
}

/// The text a person typed, as the storage class an SQL literal of the same spelling would
/// have. Only the canonical spelling of a number counts, so `007` and `1e3` stay text and an
/// untouched cell keeps its value.
pub(super) fn typed_bind(text: &str) -> Bind {
    if let Ok(number) = text.parse::<i64>()
        && number.to_string() == text
    {
        return Bind::Int(number);
    }
    if let Ok(number) = text.parse::<f64>()
        && number.is_finite()
        && format!("{number:?}") == text
    {
        return Bind::Float(number);
    }
    Bind::Text(text.to_owned())
}

impl EditDialect for SqliteDialect {
    fn names_ignore_case(&self) -> bool {
        true
    }

    // @NOTE: a column holds any type, so every value compares; a `NaN` would bind as `NULL`.
    fn can_filter_by(&self, _column: &ShapeColumn, value: &Value) -> bool {
        !matches!(value, Value::Float(number) if number.is_nan())
    }

    fn quote_identifier(&self, identifier: &str) -> String {
        super::quote_identifier(identifier)
    }

    // @NOTE: qualified, because SQLite reads an unknown bare "name" as a string: a column
    // renamed while browsing would fill the rows with its old name.
    fn select_list(&self, shape: &TableShape) -> String {
        let table = self.quote_identifier(&shape.table.name);
        let qualified = |name: &str| format!("{table}.{}", self.quote_identifier(name));
        let mut items = Vec::with_capacity(shape.columns.len() + 1);
        if let ShapeIdentity::RowId { alias } = &shape.identity {
            items.push(qualified(alias));
        }
        items.extend(shape.columns.iter().map(|column| qualified(&column.name)));
        items.join(", ")
    }

    fn hidden_select_items(&self, shape: &TableShape) -> usize {
        usize::from(matches!(shape.identity, ShapeIdentity::RowId { .. }))
    }

    // @NOTE: a column with an affinity converts text itself, exactly as it would a literal;
    // guessing for it would respell numbers typed into text.
    fn assigned(&self, out: &mut Template, column: &ShapeColumn, text: &str) {
        if has_no_affinity(&column.declared_type) {
            out.bind(typed_bind(text));
        } else {
            out.bind(Bind::Text(text.to_owned()));
        }
    }

    fn order_term(&self, qualified: String, column: &ShapeColumn) -> String {
        match &column.collation {
            Some(collation) => format!("{qualified} COLLATE {}", self.quote_identifier(collation)),
            None => qualified,
        }
    }

    fn key_operand(&self, out: &mut Template, _column: &ShapeColumn, value: &Value) {
        out.bind(bind_of(value));
    }

    fn key_match(&self, out: &mut Template, column: &ShapeColumn, value: &Value) {
        out.sql(&self.quote_identifier(&column.name)).sql(" IS ");
        self.key_operand(out, column, value);
        // @NOTE: the plain term above can use the index; this one tells apart texts the
        // column's collation calls equal.
        if matches!(bind_of(value), Bind::Text(_)) {
            out.sql(" AND ");
            self.value_match(out, column, value);
        }
    }

    fn value_match(&self, out: &mut Template, column: &ShapeColumn, value: &Value) {
        let name = self.quote_identifier(&column.name);
        // @NOTE: text that is not valid UTF-8 is loaded as its bytes, and a blob never equals
        // a text.
        if matches!(value, Value::Bytes(_)) {
            out.sql("CAST(").sql(&name).sql(" AS BLOB) IS ");
            out.bind(bind_of(value));
            return;
        }
        out.sql(&name).sql(" IS ");
        out.bind(bind_of(value));
        if matches!(bind_of(value), Bind::Text(_)) {
            out.sql(" COLLATE BINARY");
        }
    }

    // @NOTE: a constraint declared `ON CONFLICT REPLACE` would delete another row to make room,
    // and `IGNORE` or `ROLLBACK` would change what the row count means.
    fn update_verb(&self) -> &'static str {
        "UPDATE OR ABORT "
    }

    fn insert_verb(&self) -> &'static str {
        "INSERT OR ABORT INTO "
    }

    fn default_values_insert(&self, table_sql: &str) -> String {
        format!("INSERT OR ABORT INTO {table_sql} DEFAULT VALUES")
    }

    fn blob_cells_are_read_only(&self) -> bool {
        true
    }

    fn literal(&self, bind: &Bind) -> String {
        match bind {
            Bind::Null => "NULL".to_owned(),
            Bind::Text(text) => format!("'{}'", text.replace('\'', "''")),
            Bind::Int(number) => number.to_string(),
            Bind::Float(number) if number.is_infinite() => {
                if *number > 0.0 { "9e999" } else { "-9e999" }.to_owned()
            }
            Bind::Float(number) => format!("{number:?}"),
            Bind::Bytes(bytes) => format!("X'{}'", hex(bytes)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_canonical_numbers_bind_as_numbers() {
        assert_eq!(typed_bind("7"), Bind::Int(7));
        assert_eq!(typed_bind("-12"), Bind::Int(-12));
        assert_eq!(typed_bind("1.5"), Bind::Float(1.5));
        assert_eq!(typed_bind("0.30000000000000004"), Bind::Float(0.1 + 0.2));
        for text in [
            "007",
            "+7",
            "1e3",
            " 7",
            "7 ",
            "",
            "abc",
            "NaN",
            "inf",
            "-0",
            "9223372036854775808",
        ] {
            assert_eq!(typed_bind(text), Bind::Text(text.to_owned()), "{text:?}");
        }
    }

    #[test]
    fn literals_escape_quotes_and_spell_blobs() {
        assert_eq!(
            DIALECT.literal(&Bind::Text("o'neil\\".into())),
            "'o''neil\\'"
        );
        assert_eq!(DIALECT.literal(&Bind::Bytes(vec![0, 255])), "X'00ff'");
        assert_eq!(DIALECT.literal(&Bind::Float(f64::NEG_INFINITY)), "-9e999");
        assert_eq!(DIALECT.literal(&Bind::Float(1e300)), "1e300");
    }
}
