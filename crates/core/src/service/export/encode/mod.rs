//! What turns a result into a file (docs/PROJECT.md 25.2). An encoder owns its output and
//! runs on the blocking writer task, a row at a time.

mod excel;
mod excel_cell;
mod text;

#[cfg(test)]
mod excel_tests;
#[cfg(test)]
mod text_tests;

use dbased_commands::CoreSentence;
use std::io::Write;

use dbased_commands::{
    ColumnMeta, DatabaseKind, ExportFormat, ExportNote, Value, table_name_parts,
};

use self::excel::ExcelFile;
use self::text::TextFile;
use crate::CoreError;
use crate::browse::EditDialect;
use crate::service::copy::SourceTarget;
use crate::service::csv::CsvEncoder;

/// Where a file's bytes go.
pub(super) type Output = Box<dyn Write + Send>;

pub(super) trait FileEncoder: Send {
    /// Called once, before any row. `found` is the table an `INSERT`'s columns come from.
    fn begin(
        &mut self,
        columns: &[ColumnMeta],
        found: Option<&SourceTarget>,
    ) -> Result<(), CoreError>;

    fn row(&mut self, row: Vec<Value>) -> Result<(), CoreError>;

    /// Writes what is left and flushes the output.
    fn finish(self: Box<Self>) -> Result<Vec<ExportNote>, CoreError>;
}

/// What an encoder needs to know of the database.
#[derive(Clone, Copy)]
pub(super) struct SqlForms {
    pub kind: DatabaseKind,
    pub dialect: Option<&'static dyn EditDialect>,
}

/// Refuses a format that cannot be written, before a file is created or anything runs.
pub(super) fn encoder_for(
    format: &ExportFormat,
    forms: SqlForms,
    output: Output,
) -> Result<Box<dyn FileEncoder>, CoreError> {
    check_format(format, forms)?;
    Ok(match format {
        ExportFormat::Csv(options) => {
            let encoder = CsvEncoder::new(options)?;
            Box::new(TextFile::csv(encoder, *options, output))
        }
        ExportFormat::Excel { header, .. } => Box::new(ExcelFile::new(*header, forms.kind, output)),
        ExportFormat::Json => Box::new(TextFile::json(forms.kind, output)),
        ExportFormat::JsonLines => Box::new(TextFile::json_lines(forms.kind, output)),
        ExportFormat::SqlInsert { table } => {
            let dialect = forms.dialect.ok_or_else(no_dialect)?;
            Box::new(TextFile::insert(table, forms.kind, dialect, output))
        }
    })
}

pub(super) fn check_format(format: &ExportFormat, forms: SqlForms) -> Result<(), CoreError> {
    match format {
        ExportFormat::Csv(options) => CsvEncoder::new(options).map(drop),
        ExportFormat::Excel {
            columns: Some(columns),
            ..
        } => excel::check_columns(*columns as usize),
        ExportFormat::SqlInsert { table } => {
            if forms.dialect.is_none() {
                return Err(no_dialect());
            }
            table_name_parts(table).map(drop).ok_or_else(|| {
                CoreError::Configuration(CoreSentence::EmptyTableName.english().into())
            })
        }
        ExportFormat::Excel { columns: None, .. }
        | ExportFormat::Json
        | ExportFormat::JsonLines => Ok(()),
    }
}

fn no_dialect() -> CoreError {
    CoreError::Unsupported(CoreSentence::NoSqlToExport.english())
}

fn write_failure(error: impl std::fmt::Display) -> CoreError {
    CoreError::Storage(format!(
        "{}{error}",
        CoreSentence::WriteExportFile.english()
    ))
}
