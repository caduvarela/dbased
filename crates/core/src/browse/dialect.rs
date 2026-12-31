use dbased_commands::Value;

use super::shape::{ShapeColumn, TableShape};
use crate::TableRef;

/// A value that is bound, never interpolated (docs/PROJECT.md 1.2 rule 1).
#[derive(Debug, Clone, PartialEq)]
pub enum Bind {
    Null,
    Text(String),
    Int(i64),
    Float(f64),
    Bytes(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    /// Text DBased assembled itself: fixed keywords and quoted identifiers.
    Sql(String),
    Bind(Bind),
}

/// A statement as text with its values left out: apply binds them, preview renders them as
/// literals, so the two cannot drift (docs/PROJECT.md 13.5).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Template {
    parts: Vec<Part>,
}

impl Template {
    pub fn sql(&mut self, text: &str) -> &mut Self {
        if let Some(Part::Sql(last)) = self.parts.last_mut() {
            last.push_str(text);
        } else {
            self.parts.push(Part::Sql(text.to_owned()));
        }
        self
    }

    pub fn bind(&mut self, bind: Bind) -> &mut Self {
        self.parts.push(Part::Bind(bind));
        self
    }

    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// The statement with every value written as a literal of the dialect.
    pub fn render(&self, dialect: &dyn EditDialect) -> String {
        self.parts
            .iter()
            .map(|part| match part {
                Part::Sql(text) => text.clone(),
                Part::Bind(bind) => dialect.literal(bind),
            })
            .collect()
    }
}

/// The SQL forms that differ per driver (docs/PROJECT.md 13.3, 13.8). Pure: no I/O.
pub trait EditDialect: Send + Sync {
    fn quote_identifier(&self, identifier: &str) -> String;

    /// The schema-qualified, quoted name of a table.
    fn table_name(&self, table: &TableRef) -> String {
        format!(
            "{}.{}",
            self.quote_identifier(&table.schema),
            self.quote_identifier(&table.name)
        )
    }

    /// The items of a browse `SELECT`, one per shape column in order (13.1). A driver that
    /// needs a hidden leading column returns it as the first item.
    fn select_list(&self, shape: &TableShape) -> String;

    /// How many leading items of `select_list` are not table columns.
    fn hidden_select_items(&self, _shape: &TableShape) -> usize {
        0
    }

    /// The `ORDER BY` of a table without a key, when one exists (Postgres `ctid`, 2.4).
    fn keyless_order(&self, _shape: &TableShape) -> Option<String> {
        None
    }

    /// An assigned value: `SET c = <this>` and `VALUES (<this>)`.
    fn assigned(&self, out: &mut Template, column: &ShapeColumn, text: &str);

    /// The column the user sorts by, NULL last in both directions.
    fn sort_term(&self, qualified: String, descending: bool) -> String {
        let direction = if descending { "DESC" } else { "ASC" };
        format!("{qualified} {direction} NULLS LAST")
    }
    /// A key column as `ORDER BY` and the keyset condition name it; `qualified` is its quoted
    /// `table.column` name.
    fn order_term(&self, qualified: String, _column: &ShapeColumn) -> String {
        qualified
    }
    /// The left-hand side of the keyset condition, which must order like `order_term`.
    fn after_term(&self, qualified: String, column: &ShapeColumn) -> String {
        self.order_term(qualified, column)
    }
    /// The right-hand side of the keyset condition for one key column.
    fn after_operand(&self, out: &mut Template, column: &ShapeColumn, value: &Value) {
        self.key_operand(out, column, value);
    }
    /// The right-hand side of a key comparison and of a keyset cursor.
    fn key_operand(&self, out: &mut Template, column: &ShapeColumn, value: &Value);

    /// Matches the column against its loaded value, exactly (13.3).
    fn key_match(&self, out: &mut Template, column: &ShapeColumn, value: &Value) {
        out.sql(&self.quote_identifier(&column.name)).sql(" = ");
        self.key_operand(out, column, value);
    }

    /// The conflict check: the stored rendering still equals the loaded one (13.3).
    fn value_match(&self, out: &mut Template, column: &ShapeColumn, value: &Value);

    /// Whether a column name differing only in case is the same column.
    fn names_ignore_case(&self) -> bool {
        false
    }

    /// Whether a filter may compare the column with this value: a database that converts a
    /// value it cannot read to something else refuses it here.
    fn can_filter_by(&self, _column: &ShapeColumn, _value: &Value) -> bool {
        true
    }

    /// A comment the preview needs before `sql` can be trusted to run elsewhere.
    fn preview_note(&self, _sql: &str) -> Option<&'static str> {
        None
    }
    /// What opens an `UPDATE`, up to the table name.
    fn update_verb(&self) -> &'static str {
        "UPDATE "
    }
    /// What opens an `INSERT`, up to the table name.
    fn insert_verb(&self) -> &'static str {
        "INSERT INTO "
    }
    /// Restricts a match to the table a row was loaded from, for `rows_from_children`.
    fn origin_match(&self, _out: &mut Template, _origin: i64) {}
    fn default_values_insert(&self, table_sql: &str) -> String {
        format!("INSERT INTO {table_sql} DEFAULT VALUES")
    }

    /// SQLite stores a type per cell, so a cell holding a BLOB cannot be edited as text.
    fn blob_cells_are_read_only(&self) -> bool {
        false
    }

    /// A value as a literal, for the preview only.
    fn literal(&self, bind: &Bind) -> String;
}

/// A text literal with single quotes doubled; the base of every dialect's `literal`.
pub fn quoted_text(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        // @NOTE: writing to a String cannot fail.
        write!(text, "{byte:02x}").ok();
        text
    })
}
