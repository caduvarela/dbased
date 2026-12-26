//! Grid selection copy DTOs (docs/PROJECT.md 22.7). Plain data only.

use std::ops::Range;

use crate::RowChange;

/// The most text one copy puts on the clipboard, in bytes, unless the user says otherwise
/// (docs/PROJECT.md 22.6).
pub const COPY_LIMIT_BYTES_DEFAULT: u64 = 10 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CopyFormat {
    Text,
    TextWithHeaders,
    Csv,
    Json,
    Markdown,
    SqlInsert,
    SqlInList,
}

/// A rectangle of a result: the chosen columns of the chosen rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopySelection {
    /// Loaded rows, ascending, not overlapping.
    pub rows: Vec<Range<u64>>,
    /// In grid order.
    pub columns: Vec<u32>,
    /// Selected columns only: `Insert` per selected new row in grid order, then `Update`s of
    /// selected rows. Never `Delete`.
    pub staged: Vec<RowChange>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyOutcome {
    Ready(CopiedText),
    /// Nothing left to write; the clipboard stays as it was.
    Nothing {
        notes: Vec<CopyNote>,
    },
    /// Over the limit; there is never a part of the text.
    TooLarge {
        /// The limit in force, in bytes.
        limit: u64,
    },
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopiedText {
    pub text: String,
    pub rows: u64,
    pub notes: Vec<CopyNote>,
}

/// What a copy could not say in the text itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyNote {
    NoSingleTable,
    GeneratedLeftOut(u32),
    NullsLeftOut(u64),
    RepeatsLeftOut(u64),
}
