//! `INSERT` statements and `IN` lists (docs/PROJECT.md 22.5). Every value is written by the
//! dialect's own literal helper.

use std::collections::HashSet;

use dbased_commands::{ColumnReadOnly, CopyNote, DatabaseKind, Value};

use super::output::Output;
use super::source::SourceTarget;
use super::value::{ColumnClass, is_number};
use super::{Format, Stop};
use crate::browse::{Bind, EditDialect, TableShape};

/// What stands for a table that cannot be told: a syntax error in every database, so the
/// statement cannot run by mistake.
const NO_TABLE: &str = "<table>";

#[derive(Clone, Copy)]
pub(super) struct Literals {
    pub kind: DatabaseKind,
    pub dialect: &'static dyn EditDialect,
}

impl Literals {
    fn write(self, value: &Value, class: ColumnClass) -> String {
        let text = |text: &str| self.dialect.literal(&Bind::Text(text.to_owned()));
        match value {
            Value::Null => self.dialect.literal(&Bind::Null),
            Value::Bool(flag) => self.boolean(*flag),
            Value::Int(number) => self.dialect.literal(&Bind::Int(*number)),
            Value::Float(number) => self.float(*number),
            Value::Bytes(bytes) => self.dialect.literal(&Bind::Bytes(bytes.clone())),
            Value::Decimal(number) if is_number(number) => number.clone(),
            Value::Unknown(number) if class.number && is_number(number) => number.clone(),
            Value::Decimal(other)
            | Value::Text(other)
            | Value::Timestamp(other)
            | Value::Date(other)
            | Value::Time(other)
            | Value::Uuid(other)
            | Value::Json(other)
            | Value::Unknown(other) => text(other),
        }
    }

    // @NOTE: SQLite and MySQL have no boolean type, only the numbers.
    fn boolean(self, flag: bool) -> String {
        match self.kind {
            DatabaseKind::Postgres => flag.to_string(),
            DatabaseKind::MySql | DatabaseKind::Sqlite => u8::from(flag).to_string(),
        }
    }

    fn float(self, number: f64) -> String {
        if number.is_finite() || self.kind == DatabaseKind::Sqlite {
            return self.dialect.literal(&Bind::Float(number));
        }
        let name = match (number.is_nan(), number > 0.0) {
            (true, _) => "NaN",
            (false, true) => "Infinity",
            (false, false) => "-Infinity",
        };
        self.dialect.literal(&Bind::Text(name.to_owned()))
    }
}

/// The table an `INSERT` names and what it can take in each selected column.
pub(super) struct InsertTarget {
    /// `None` when no single table is certain.
    pub table: Option<String>,
    pub columns: Vec<InsertColumn>,
}

pub(super) struct InsertColumn {
    /// Quoted.
    pub name: String,
    /// The server computes it, so it cannot be written.
    pub generated: bool,
    /// A Postgres identity that only takes a value when told to.
    pub identity_always: bool,
}

impl InsertTarget {
    pub fn unknown(headers: &[String], dialect: &dyn EditDialect) -> Self {
        let columns = headers
            .iter()
            .map(|header| InsertColumn {
                name: dialect.quote_identifier(header),
                generated: false,
                identity_always: false,
            })
            .collect();
        Self {
            table: None,
            columns,
        }
    }

    /// The selected columns of the table a browse shows.
    pub fn browsed(shape: &TableShape, selected: &[u32], dialect: &dyn EditDialect) -> Self {
        let columns = selected
            .iter()
            .filter_map(|index| shape.columns.get(*index as usize))
            .map(|column| InsertColumn {
                name: dialect.quote_identifier(&column.name),
                generated: column.read_only == Some(ColumnReadOnly::Generated),
                identity_always: column.read_only == Some(ColumnReadOnly::IdentityAlways),
            })
            .collect();
        Self {
            table: Some(dialect.table_name(&shape.table)),
            columns,
        }
    }

    /// The selected columns of the one table a query result comes from.
    pub fn found(target: &SourceTarget, dialect: &dyn EditDialect) -> Self {
        let columns = target
            .columns
            .iter()
            .map(|column| InsertColumn {
                name: dialect.quote_identifier(&column.name),
                generated: column.generated,
                identity_always: column.identity_always,
            })
            .collect();
        Self {
            table: Some(dialect.table_name(&target.table)),
            columns,
        }
    }

    pub fn generated(&self) -> usize {
        self.columns
            .iter()
            .filter(|column| column.generated)
            .count()
    }

    pub fn notes(&self) -> Vec<CopyNote> {
        let mut notes = Vec::new();
        let generated = u32::try_from(self.generated()).unwrap_or(u32::MAX);
        if generated > 0 {
            notes.push(CopyNote::GeneratedLeftOut(generated));
        }
        if self.table.is_none() {
            notes.push(CopyNote::NoSingleTable);
        }
        notes
    }
}

/// One statement per row, because new rows can differ in columns and one huge statement hits
/// server limits.
pub(super) struct Insert {
    pub target: InsertTarget,
    pub classes: Vec<ColumnClass>,
    pub literals: Literals,
}

impl Format for Insert {
    fn row(&mut self, cells: &[Option<&Value>], out: &mut Output) -> Result<(), Stop> {
        let mut names = Vec::new();
        let mut values = Vec::new();
        let mut overriding = "";
        let mut written = 0_usize;
        for ((column, class), cell) in self.target.columns.iter().zip(&self.classes).zip(cells) {
            let (false, Some(value)) = (column.generated, cell) else {
                continue;
            };
            // @NOTE: counts the row being built, so wide rows stop before they are whole.
            written = written.saturating_add(super::value::written_at_least(value));
            out.fits_more(written)?;
            if column.identity_always {
                overriding = "OVERRIDING SYSTEM VALUE ";
            }
            names.push(column.name.as_str());
            values.push(self.literals.write(value, *class));
        }
        if !out.is_empty() {
            out.push("\n");
        }
        let table = self.target.table.as_deref().unwrap_or(NO_TABLE);
        if names.is_empty() {
            out.push(&self.literals.dialect.default_values_insert(table));
        } else {
            out.push("INSERT INTO ");
            out.push(table);
            out.push(" (");
            out.push(&names.join(", "));
            out.push(") ");
            out.push(overriding);
            out.push("VALUES (");
            out.push(&values.join(", "));
            out.push(")");
        }
        out.push(";");
        out.check()
    }

    /// The MySQL literals assume backslash escapes, which the text says when it has one.
    fn finish(&mut self, out: &mut Output) -> Result<(), Stop> {
        let text = std::str::from_utf8(&out.bytes).unwrap_or_default();
        let Some(note) = self.literals.dialect.preview_note(text) else {
            return Ok(());
        };
        out.bytes
            .splice(0..0, note.bytes().chain(std::iter::once(b'\n')));
        out.check()
    }
}

/// `(1, 2, 3)`: repeated values once and NULL left out, because `IN (NULL)` matches nothing
/// and `NOT IN` with a NULL rejects every row.
pub(super) struct InList {
    literals: Literals,
    class: ColumnClass,
    line_width: usize,
    line_length: usize,
    written: HashSet<String>,
    nulls: u64,
    repeats: u64,
}

impl InList {
    pub fn new(literals: Literals, class: ColumnClass, line_width: usize) -> Self {
        Self {
            literals,
            class,
            line_width,
            line_length: 0,
            written: HashSet::new(),
            nulls: 0,
            repeats: 0,
        }
    }

    pub fn notes(&self) -> Vec<CopyNote> {
        let mut notes = Vec::new();
        if self.repeats > 0 {
            notes.push(CopyNote::RepeatsLeftOut(self.repeats));
        }
        if self.nulls > 0 {
            notes.push(CopyNote::NullsLeftOut(self.nulls));
        }
        notes
    }
}

impl Format for InList {
    fn row(&mut self, cells: &[Option<&Value>], out: &mut Output) -> Result<(), Stop> {
        let Some(Some(value)) = cells.first() else {
            return Ok(());
        };
        if matches!(value, Value::Null) {
            self.nulls += 1;
            return Ok(());
        }
        out.fits_alone(value)?;
        let literal = self.literals.write(value, self.class);
        if self.written.contains(&literal) {
            self.repeats += 1;
            return Ok(());
        }
        let length = literal.chars().count();
        // @NOTE: a line holds the value and the comma or parenthesis after it.
        if out.is_empty() {
            out.push("(");
            self.line_length = 1 + length;
        } else if self.line_length + 2 + length + 1 > self.line_width {
            out.push(",\n");
            self.line_length = length;
        } else {
            out.push(", ");
            self.line_length += 2 + length;
        }
        out.push(&literal);
        self.written.insert(literal);
        out.check()
    }

    fn finish(&mut self, out: &mut Output) -> Result<(), Stop> {
        if !out.is_empty() {
            out.push(")");
        }
        out.check()
    }
}
