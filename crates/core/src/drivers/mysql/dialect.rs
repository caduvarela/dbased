use dbased_commands::Value;

use super::filter;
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

/// `ENUM` and `SET` sort by their number, but compare with a string as text.
fn sorts_by_number(column: &ShapeColumn) -> bool {
    matches!(column.decode_type.as_str(), "ENUM" | "SET")
}

/// The member names of a catalog type such as `enum('a','it''s')`, in declaration order.
fn members(column_type: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut current: Option<String> = None;
    let mut characters = column_type.chars().peekable();
    while let Some(character) = characters.next() {
        match (&mut current, character) {
            (None, '\'') => current = Some(String::new()),
            (None, _) => {}
            (Some(name), '\\') => name.extend(characters.next()),
            (Some(name), '\'') if characters.peek() == Some(&'\'') => {
                name.push('\'');
                characters.next();
            }
            (Some(_), '\'') => found.extend(current.take()),
            (Some(name), other) => name.push(other),
        }
    }
    found
}

/// The number the server sorts an `ENUM` or `SET` value by: the position of the member, or
/// one bit per member. Zero is the empty value of both.
fn member_number(column: &ShapeColumn, text: &str) -> u64 {
    let names = members(&column.declared_type);
    let position = |wanted: &str| names.iter().position(|name| name == wanted);
    if column.decode_type == "ENUM" {
        return position(text).map_or(0, |found| found as u64 + 1);
    }
    text.split(',').filter_map(position).fold(0, |bits, found| {
        bits | 1_u64.checked_shl(found as u32).unwrap_or(0)
    })
}

/// `BIT` is loaded as bytes, but a comparison with a binary string does not match it.
fn bit_operand(out: &mut Template, value: &Value) {
    let Value::Bytes(bytes) = value else {
        out.bind(bind_of(value));
        return;
    };
    let number = bytes
        .iter()
        .fold(0_u64, |number, byte| (number << 8) | u64::from(*byte));
    match i64::try_from(number) {
        Ok(number) => {
            out.bind(Bind::Int(number));
        }
        // @NOTE: a `BIT(64)` with its top bit set does not fit a signed bind.
        Err(_) => {
            out.sql("CAST(")
                .bind(Bind::Text(number.to_string()))
                .sql(" AS DECIMAL(20,0))");
        }
    }
}

/// `ZEROFILL` pads the column's own text but not that of a cast value, so those compare as
/// numbers.
fn is_zerofill(column: &ShapeColumn) -> bool {
    column.assign_type.is_some() && column.declared_type.ends_with("zerofill")
}

/// `CAST(? AS ct)`, or a bare `?` for strings and binary values.
fn operand(out: &mut Template, column: &ShapeColumn, value: &Value) {
    if column.decode_type == "BIT" {
        bit_operand(out, value);
        return;
    }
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
    fn names_ignore_case(&self) -> bool {
        true
    }

    fn can_filter_by(&self, column: &ShapeColumn, value: &Value) -> bool {
        filter::reads(column, value)
    }

    // @NOTE: MySQL has no `NULLS LAST`.
    fn sort_term(&self, qualified: String, descending: bool) -> String {
        let direction = if descending { "DESC" } else { "ASC" };
        format!("{qualified} IS NULL, {qualified} {direction}")
    }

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
    fn assigned(&self, out: &mut Template, column: &ShapeColumn, text: &str) {
        // @NOTE: a `TINYINT(1)` is shown as true or false, so those are accepted back.
        let number = match text {
            _ if column.decode_type != "BOOLEAN" => text,
            _ if text.eq_ignore_ascii_case("true") => "1",
            _ if text.eq_ignore_ascii_case("false") => "0",
            _ => text,
        };
        out.bind(Bind::Text(number.to_owned()));
    }

    fn after_term(&self, qualified: String, column: &ShapeColumn) -> String {
        if sorts_by_number(column) {
            format!("{qualified} + 0")
        } else {
            qualified
        }
    }

    fn after_operand(&self, out: &mut Template, column: &ShapeColumn, value: &Value) {
        match value {
            Value::Text(text) if sorts_by_number(column) => {
                let number = member_number(column, text);
                out.sql("CAST(")
                    .bind(Bind::Text(number.to_string()))
                    .sql(" AS DECIMAL(20,0))");
            }
            _ => operand(out, column, value),
        }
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
        // @NOTE: a `YEAR` of zero renders as `0000`, so years compare as numbers too.
        if is_binary(column) || is_zerofill(column) || column.decode_type == "YEAR" {
            out.sql(&name).sql(" <=> ");
            operand(out, column, value);
            return;
        }
        out.sql(&rendered(&name, column))
            .sql(" COLLATE ")
            .sql(EXACT_COLLATION);
        // @NOTE: a date or time was loaded as this very text, and casting a zero date back
        // fails under strict mode.
        if matches!(
            column.decode_type.as_str(),
            "DATE" | "DATETIME" | "TIMESTAMP" | "TIME"
        ) {
            out.sql(" <=> ").bind(bind_of(value));
            return;
        }
        out.sql(" <=> CAST(");
        operand(out, column, value);
        out.sql(" AS CHAR)");
    }

    fn default_values_insert(&self, table_sql: &str) -> String {
        format!("INSERT INTO {table_sql} () VALUES ()")
    }

    fn preview_note(&self, sql: &str) -> Option<&'static str> {
        sql.contains('\\')
            .then_some("-- literals assume default backslash escapes (no NO_BACKSLASH_ESCAPES)")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_names_are_read_from_the_catalog_type() {
        assert_eq!(members("enum('a','it''s','b\\\\c')"), ["a", "it's", "b\\c"]);
        assert_eq!(members("set('X','y')"), ["X", "y"]);
    }
}
