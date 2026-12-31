//! Export formats (docs/PROJECT.md 25.2). Plain data only.

use crate::CsvOptions;

/// The most columns an Excel sheet holds.
pub const EXCEL_MAX_COLUMNS: u32 = 16_384;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportFormat {
    Csv(CsvOptions),
    Excel {
        header: bool,
        /// Of the result being exported, when known, so too many are refused before the
        /// statement runs again.
        columns: Option<u32>,
    },
    /// An array of one object per line.
    Json,
    /// One object per line, each ended by a line break.
    JsonLines,
    SqlInsert {
        /// As typed: split at dots and quoted by the database's dialect.
        table: String,
    },
}

/// What a finished export could not say in the file itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportNote {
    /// Texts longer than an Excel cell holds, which were cut.
    ValuesCut(u64),
    /// Columns the server computes, left out of the `INSERT`s.
    GeneratedLeftOut(u32),
}

/// The parts of a typed table name; `None` when one of them is empty.
pub fn table_name_parts(typed: &str) -> Option<Vec<&str>> {
    let parts: Vec<&str> = typed.trim().split('.').collect();
    let usable = parts
        .iter()
        .all(|part| !part.is_empty() && !part.contains('\0'));
    usable.then_some(parts)
}
