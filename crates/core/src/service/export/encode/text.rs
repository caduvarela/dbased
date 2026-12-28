//! CSV, JSON, JSON Lines and `INSERT` files.

use dbased_commands::CoreSentence;
use std::io::{BufWriter, Write as _};

use dbased_commands::{ColumnMeta, CsvOptions, DatabaseKind, ExportNote, Value, table_name_parts};

use super::{FileEncoder, Output, write_failure};
use crate::CoreError;
use crate::browse::EditDialect;
use crate::service::copy::{RowText, SourceTarget};
use crate::service::csv::CsvEncoder;

const BUFFER_BYTES: usize = 64 * 1024;

pub(super) struct TextFile {
    format: Format,
    out: BufWriter<Output>,
    /// One call's text, reused.
    scratch: Vec<u8>,
}

enum Format {
    Csv(CsvEncoder, CsvOptions),
    /// The row writers need the columns, so they are built by `begin`.
    Waiting(Waiting),
    Rows(RowText),
}

enum Waiting {
    Json(DatabaseKind),
    JsonLines(DatabaseKind),
    Insert {
        typed: String,
        kind: DatabaseKind,
        dialect: &'static dyn EditDialect,
    },
}

impl TextFile {
    pub fn csv(encoder: CsvEncoder, options: CsvOptions, output: Output) -> Self {
        Self::of(Format::Csv(encoder, options), output)
    }

    pub fn json(kind: DatabaseKind, output: Output) -> Self {
        Self::of(Format::Waiting(Waiting::Json(kind)), output)
    }

    pub fn json_lines(kind: DatabaseKind, output: Output) -> Self {
        Self::of(Format::Waiting(Waiting::JsonLines(kind)), output)
    }

    pub fn insert(
        typed: &str,
        kind: DatabaseKind,
        dialect: &'static dyn EditDialect,
        output: Output,
    ) -> Self {
        let typed = typed.to_owned();
        let waiting = Waiting::Insert {
            typed,
            kind,
            dialect,
        };
        Self::of(Format::Waiting(waiting), output)
    }

    fn of(format: Format, output: Output) -> Self {
        Self {
            format,
            out: BufWriter::with_capacity(BUFFER_BYTES, output),
            scratch: Vec::new(),
        }
    }

    fn write_scratch(&mut self) -> Result<(), CoreError> {
        self.out.write_all(&self.scratch).map_err(write_failure)?;
        self.scratch.clear();
        Ok(())
    }
}

impl FileEncoder for TextFile {
    fn begin(
        &mut self,
        columns: &[ColumnMeta],
        found: Option<&SourceTarget>,
    ) -> Result<(), CoreError> {
        if let Format::Waiting(waiting) = &self.format {
            self.format = Format::Rows(row_text(waiting, columns, found)?);
        }
        match &mut self.format {
            Format::Csv(encoder, options) => {
                if options.bom {
                    encoder.write_byte_order_mark(&mut self.scratch);
                }
                if options.header {
                    encoder.write_header(columns, &mut self.scratch);
                }
            }
            Format::Rows(rows) => rows.begin(&mut self.scratch)?,
            Format::Waiting(_) => {}
        }
        self.write_scratch()
    }

    fn row(&mut self, row: Vec<Value>) -> Result<(), CoreError> {
        match &mut self.format {
            Format::Csv(encoder, _) => encoder.write_row(&row, &mut self.scratch),
            Format::Rows(rows) => rows.row(&row, &mut self.scratch)?,
            Format::Waiting(_) => return Err(not_begun()),
        }
        self.write_scratch()
    }

    fn finish(mut self: Box<Self>) -> Result<Vec<ExportNote>, CoreError> {
        let mut notes = Vec::new();
        if let Format::Rows(rows) = &mut self.format {
            rows.finish(&mut self.scratch)?;
            let generated = rows.generated_left_out();
            if generated > 0 {
                notes.push(ExportNote::GeneratedLeftOut(generated));
            }
        }
        self.write_scratch()?;
        self.out.flush().map_err(write_failure)?;
        Ok(notes)
    }
}

fn not_begun() -> CoreError {
    CoreError::Internal("an export row arrived before its columns".into())
}

fn row_text(
    waiting: &Waiting,
    columns: &[ColumnMeta],
    found: Option<&SourceTarget>,
) -> Result<RowText, CoreError> {
    match waiting {
        Waiting::Json(kind) => RowText::json(columns, *kind),
        Waiting::JsonLines(kind) => RowText::json_lines(columns, *kind),
        Waiting::Insert {
            typed,
            kind,
            dialect,
        } => {
            let parts = table_name_parts(typed).ok_or_else(|| {
                CoreError::Configuration(CoreSentence::EmptyTableName.english().into())
            })?;
            let quoted: Vec<String> = parts
                .iter()
                .map(|part| dialect.quote_identifier(part))
                .collect();
            let found = found.filter(|found| names(&parts, found));
            Ok(RowText::insert(
                columns,
                *kind,
                *dialect,
                quoted.join("."),
                found,
            ))
        }
    }
}

/// Whether the typed name is that table, with or without its schema.
fn names(parts: &[&str], found: &SourceTarget) -> bool {
    let table = &found.table;
    match parts {
        [name] => *name == table.name,
        [schema, name] => *schema == table.schema && *name == table.name,
        _ => false,
    }
}
