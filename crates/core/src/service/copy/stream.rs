//! The JSON and `INSERT` writers of a copy, a row at a time, for an export: the same rows give
//! the same text (docs/PROJECT.md 22.5, 25.2).

use dbased_commands::{ColumnMeta, DatabaseKind, Value};

use super::json::Json;
use super::output::Output;
use super::source::SourceTarget;
use super::sql::{Insert, InsertTarget, Literals};
use super::value::{ColumnClass, column_class};
use super::{Format, Stop};
use crate::CoreError;
use crate::browse::EditDialect;

pub(in crate::service) struct RowText {
    shape: Shape,
    /// Holds one call's text, drained into the caller's buffer.
    out: Output,
    rows: u64,
}

enum Shape {
    Json(Json),
    JsonLines(Json),
    Insert {
        insert: Box<Insert>,
        note_written: bool,
    },
}

impl RowText {
    pub fn json(columns: &[ColumnMeta], kind: DatabaseKind) -> Result<Self, CoreError> {
        Ok(Self::of(Shape::Json(json(columns, kind)?)))
    }

    pub fn json_lines(columns: &[ColumnMeta], kind: DatabaseKind) -> Result<Self, CoreError> {
        Ok(Self::of(Shape::JsonLines(json(columns, kind)?)))
    }

    /// `table` is already quoted. `found` is the table the columns come from, when it is the
    /// one named: its own column names are written and what the server computes is left out.
    pub fn insert(
        columns: &[ColumnMeta],
        kind: DatabaseKind,
        dialect: &'static dyn EditDialect,
        table: String,
        found: Option<&SourceTarget>,
    ) -> Self {
        let mut target = match found {
            Some(found) => InsertTarget::found(found, dialect),
            None => {
                let headers: Vec<String> =
                    columns.iter().map(|column| column.name.clone()).collect();
                InsertTarget::unknown(&headers, dialect)
            }
        };
        target.table = Some(table);
        let insert = Insert {
            target,
            classes: classes(columns, kind),
            literals: Literals { kind, dialect },
        };
        Self::of(Shape::Insert {
            insert: Box::new(insert),
            note_written: false,
        })
    }

    fn of(shape: Shape) -> Self {
        Self {
            shape,
            out: Output::new(u64::MAX),
            rows: 0,
        }
    }

    pub fn begin(&mut self, buffer: &mut Vec<u8>) -> Result<(), CoreError> {
        if let Shape::Json(json) = &mut self.shape {
            json.begin(&mut self.out).map_err(failure)?;
            buffer.append(&mut self.out.bytes);
        }
        Ok(())
    }

    pub fn row(&mut self, row: &[Value], buffer: &mut Vec<u8>) -> Result<(), CoreError> {
        let cells: Vec<Option<&Value>> = row.iter().map(Some).collect();
        match &mut self.shape {
            Shape::Json(json) => {
                json.row(&cells, &mut self.out).map_err(failure)?;
                buffer.append(&mut self.out.bytes);
            }
            Shape::JsonLines(json) => {
                json.row(&cells, &mut self.out).map_err(failure)?;
                one_line(&self.out.bytes, buffer);
                self.out.bytes.clear();
            }
            Shape::Insert {
                insert,
                note_written,
            } => {
                // @NOTE: as in a copy, a table with nothing to write gets no statement.
                if insert.target.generated() == insert.target.columns.len() {
                    return Ok(());
                }
                insert.row(&cells, &mut self.out).map_err(failure)?;
                if self.rows > 0 {
                    buffer.push(b'\n');
                }
                // @NOTE: a stream cannot open with the comment a copy adds afterwards, so it
                // goes before the first statement that needs it.
                let text = std::str::from_utf8(&self.out.bytes).unwrap_or_default();
                let note = insert.literals.dialect.preview_note(text);
                if let Some(note) = note.filter(|_| !*note_written) {
                    *note_written = true;
                    buffer.extend_from_slice(note.as_bytes());
                    buffer.push(b'\n');
                }
                buffer.append(&mut self.out.bytes);
            }
        }
        self.rows += 1;
        Ok(())
    }

    pub fn finish(&mut self, buffer: &mut Vec<u8>) -> Result<(), CoreError> {
        if let Shape::Json(json) = &mut self.shape {
            json.finish(&mut self.out).map_err(failure)?;
            buffer.append(&mut self.out.bytes);
        }
        Ok(())
    }

    pub fn generated_left_out(&self) -> u32 {
        match &self.shape {
            Shape::Insert { insert, .. } => {
                u32::try_from(insert.target.generated()).unwrap_or(u32::MAX)
            }
            Shape::Json(_) | Shape::JsonLines(_) => 0,
        }
    }
}

fn json(columns: &[ColumnMeta], kind: DatabaseKind) -> Result<Json, CoreError> {
    let headers: Vec<String> = columns.iter().map(|column| column.name.clone()).collect();
    Json::new(&headers, classes(columns, kind))
}

fn classes(columns: &[ColumnMeta], kind: DatabaseKind) -> Vec<ColumnClass> {
    columns
        .iter()
        .map(|column| column_class(kind, &column.type_name))
        .collect()
}

/// The object of an array element as a line of its own. Raw line breaks can only come from an
/// embedded JSON value, between its tokens, where a space means the same.
fn one_line(element: &[u8], buffer: &mut Vec<u8>) {
    let object = element
        .iter()
        .position(|byte| *byte == b'{')
        .and_then(|start| element.get(start..))
        .unwrap_or_default();
    buffer.extend(object.iter().map(|byte| match byte {
        b'\n' | b'\r' => b' ',
        other => *other,
    }));
    buffer.push(b'\n');
}

/// An export has no size limit and its cancel is the statement's, so only a failure is left.
fn failure(stop: Stop) -> CoreError {
    match stop {
        Stop::Failed(error) => error,
        Stop::TooLarge | Stop::Cancelled => {
            CoreError::Internal("an export writer stopped on a copy limit".into())
        }
    }
}
