//! Formats SQL text in a `FormatStyle` (docs/PROJECT.md 9.6 and 33.6), by default with
//! upper-case keywords, one clause a line, 4-space indent and lines of up to 100 columns. It
//! works on a whole script or on a
//! fragment of a statement, leaves what it does not understand as it was, and refuses to return
//! text whose tokens differ from the input's in more than whitespace and keyword case.

mod atom;
mod casing;
mod clause;
mod fragment;
mod layout;
mod merge;
mod render;
mod river;
mod script;
mod spacing;
mod statement;
mod tree;
mod verify;

use std::fmt;

pub use fragment::{OffsetMap, Replacement, format_selection, format_selection_with};

use crate::indentation::Indentation;
use crate::token::Dialect;

/// Where the clauses of a query stand.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FormatLayout {
    #[default]
    Standard,
    /// The first words of the clauses end in one column, and their content starts after it.
    River,
}

/// What to do with the case of the words read as keywords.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum KeywordCase {
    #[default]
    Upper,
    Lower,
    /// As typed.
    Keep,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FormatStyle {
    pub layout: FormatLayout,
    pub keywords: KeywordCase,
    /// Of the standard layout; the river is always aligned with spaces.
    pub indentation: Indentation,
}

impl From<Indentation> for FormatStyle {
    fn from(indentation: Indentation) -> Self {
        Self {
            indentation,
            ..Self::default()
        }
    }
}

const BYTE_ORDER_MARK: char = '\u{feff}';

/// Why a text could not be formatted; the input should then stay as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatError {
    /// The result did not hold the same tokens as the input.
    TokensChanged,
    /// The result did not split into the same statements as the input.
    StatementsChanged,
    /// Every statement of the text was left as written.
    NotUnderstood,
}

impl fmt::Display for FormatError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = match self {
            FormatError::TokensChanged => "formatting would have changed the SQL",
            FormatError::StatementsChanged => "formatting would have changed the statements",
            FormatError::NotUnderstood => "no statement was understood",
        };
        formatter.write_str(reason)
    }
}

impl std::error::Error for FormatError {}

/// Whether `after` holds the same tokens and statements as `before` when read as `dialect`: for a
/// caller that formatted under one dialect without being sure of it.
pub fn is_same_sql(before: &str, after: &str, dialect: Dialect) -> bool {
    verify::check(before, after, dialect).is_ok()
}

/// Formats a script, or a selected fragment of one. The line ending of the input is kept, as is
/// whether it ends with one.
pub fn format_sql(source: &str, dialect: Dialect) -> Result<String, FormatError> {
    format_sql_with(source, dialect, FormatStyle::default())
}

/// `format_sql` with a style other than the default. An `Indentation` alone is the default style
/// with that level.
pub fn format_sql_with(
    source: &str,
    dialect: Dialect,
    style: impl Into<FormatStyle>,
) -> Result<String, FormatError> {
    let body = source.strip_prefix(BYTE_ORDER_MARK).unwrap_or(source);
    let line_ending = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let script = script::format_script(body, dialect, line_ending, style.into());
    if script.not_understood {
        return Err(FormatError::NotUnderstood);
    }
    let mut formatted = script.text;
    if formatted.is_empty() {
        return Ok(source.to_string());
    }
    if body.ends_with('\n') && !formatted.ends_with('\n') {
        formatted.push_str(line_ending);
    }
    verify::check(body, &formatted, dialect)?;
    if body.len() != source.len() {
        formatted.insert(0, BYTE_ORDER_MARK);
    }
    Ok(formatted)
}

#[cfg(test)]
mod river_tests;
#[cfg(test)]
mod safety_tests;
#[cfg(test)]
mod style_tests;
