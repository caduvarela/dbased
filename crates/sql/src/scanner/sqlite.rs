//! Where SQLite lexes differently from the shared rules; follows SQLite's `tokenize.c`.

use super::{Scanner, is_word_continue};
use crate::token::{ParameterKind, TokenKind};

const BYTE_ORDER_MARK: &str = "\u{feff}";
// @NOTE: a separate table, since `<@x` must lex as `<` followed by the parameter `@x`.
// @NOTE: longer operators come first so the first prefix match wins.
const OPERATORS: [&str; 21] = [
    "->>", "->", "||", "<=", ">=", "<>", "<<", ">>", "==", "!=", "+", "-", "*", "/", "%", "<", ">",
    "=", "&", "|", "~",
];

impl Scanner<'_> {
    /// Consumes a token that needs a SQLite rule; `None` leaves the position untouched.
    pub(super) fn scan_sqlite_token(&mut self, byte: u8) -> Option<TokenKind> {
        let next = self.byte_at(self.position + 1);
        let kind = match byte {
            b'`' => {
                self.scan_quoted(b'`', false);
                TokenKind::QuotedIdentifier
            }
            b'[' => self.scan_bracket_identifier(),
            b'x' | b'X' if next == Some(b'\'') => self.scan_blob(),
            b'?' => self.scan_sqlite_question_mark(),
            b':' | b'@' | b'$' => self.scan_sqlite_variable(),
            b']' | b'{' | b'}' | b'#' | b'^' => self.scan_unknown(),
            _ if self.starts_with_at(self.position, BYTE_ORDER_MARK) => {
                self.position += BYTE_ORDER_MARK.len();
                TokenKind::Whitespace
            }
            _ => return self.scan_sqlite_operator(),
        };
        Some(kind)
    }

    /// `[...]` has no escape: the first `]` closes it.
    fn scan_bracket_identifier(&mut self) -> TokenKind {
        self.consume_while(|b| b != b']');
        self.position = (self.position + 1).min(self.source.len());
        TokenKind::QuotedIdentifier
    }

    // @NOTE: a blob ends at the first quote, even when malformed; `''` is not an escape here.
    fn scan_blob(&mut self) -> TokenKind {
        self.position += 2;
        self.consume_while(|b| b != b'\'');
        self.position = (self.position + 1).min(self.source.len());
        TokenKind::String
    }

    fn scan_sqlite_question_mark(&mut self) -> TokenKind {
        self.position += 1;
        let digits_start = self.position;
        self.consume_while(|b| b.is_ascii_digit());
        if self.position == digits_start {
            TokenKind::Parameter(ParameterKind::Anonymous)
        } else {
            TokenKind::Parameter(ParameterKind::Numbered)
        }
    }

    /// `:name`, `@name` or `$name`. The name may hold `::` and end in a `(...)` suffix
    /// without whitespace (Tcl variable syntax).
    fn scan_sqlite_variable(&mut self) -> TokenKind {
        self.position += 1;
        let mut name_length = 0usize;
        while let Some(byte) = self.byte_at(self.position) {
            if is_word_continue(byte) {
                name_length += 1;
                self.position += 1;
            } else if self.starts_with_at(self.position, "::") {
                self.position += 2;
            } else if byte == b'(' && name_length > 0 {
                return self.scan_variable_suffix();
            } else {
                break;
            }
        }
        if name_length == 0 {
            return TokenKind::Unknown;
        }
        TokenKind::Parameter(ParameterKind::Named)
    }

    fn scan_variable_suffix(&mut self) -> TokenKind {
        self.position += 1;
        self.consume_while(|b| !b.is_ascii_whitespace() && b != b')');
        if self.byte_at(self.position) != Some(b')') {
            return TokenKind::Unknown;
        }
        self.position += 1;
        TokenKind::Parameter(ParameterKind::Named)
    }

    /// Handles every operator except those starting a comment, which the shared rules own.
    fn scan_sqlite_operator(&mut self) -> Option<TokenKind> {
        let starts_comment =
            self.starts_with_at(self.position, "--") || self.starts_with_at(self.position, "/*");
        if starts_comment {
            return None;
        }
        let operator = OPERATORS
            .iter()
            .find(|operator| self.starts_with_at(self.position, operator))?;
        self.position += operator.len();
        Some(TokenKind::Operator)
    }
}
