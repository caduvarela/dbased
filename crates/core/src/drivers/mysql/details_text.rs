//! How the text of MySQL's catalog is turned into what is shown.

use dbased_sql::{Dialect, TokenKind, tokenize};
use sqlx::Row as _;
use sqlx::mysql::MySqlRow;

use crate::CoreError;

/// `SHOW` output cannot be cast and is partly marked as binary, so it is read as bytes.
pub(super) fn shown_text(row: &MySqlRow, column: usize) -> Result<Option<String>, CoreError> {
    let bytes = row
        .try_get_unchecked::<Option<Vec<u8>>, _>(column)
        .map_err(|error| CoreError::Protocol(format!("cannot read column {column}: {error}")))?;
    bytes
        .map(String::from_utf8)
        .transpose()
        .map_err(|error| CoreError::Protocol(format!("column {column} is not UTF-8: {error}")))
}

/// The catalog escapes the text of an expression once more than its SQL is written.
pub(super) fn unescape_expression(text: &str) -> String {
    let mut unescaped = String::with_capacity(text.len());
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        if character == '\\' {
            unescaped.extend(characters.next());
        } else {
            unescaped.push(character);
        }
    }
    unescaped
}

pub(super) fn quote_literal(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "''"))
}

pub(super) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn non_empty(text: String) -> Option<String> {
    Some(text).filter(|text| !text.is_empty())
}

/// The statement with its `;`, on a line of its own when a comment would swallow it.
pub(super) fn terminated(statement: &str) -> String {
    let statement = statement.trim_end();
    let last = tokenize(statement, Dialect::MySql)
        .into_iter()
        .rfind(|token| token.kind != TokenKind::Whitespace);
    match last {
        Some(token) if token.kind == TokenKind::LineComment => format!("{statement}\n;"),
        _ => format!("{statement};"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_one_level_of_escaping() {
        assert_eq!(
            unescape_expression(r"concat(_latin1\'y\\\\z\',_latin1\'q\\\'r\')"),
            r"concat(_latin1'y\\z',_latin1'q\'r')"
        );
    }

    #[test]
    fn quotes_a_literal() {
        assert_eq!(quote_literal(r"a'b\c"), r"'a''b\\c'");
    }

    #[test]
    fn a_trailing_line_comment_does_not_swallow_the_semicolon() {
        assert_eq!(terminated("SELECT 1\n"), "SELECT 1;");
        assert_eq!(terminated("SELECT 1 -- x"), "SELECT 1 -- x\n;");
        assert_eq!(terminated("SELECT 1 # x"), "SELECT 1 # x\n;");
        assert_eq!(terminated("SELECT '-- x'"), "SELECT '-- x';");
    }
}
