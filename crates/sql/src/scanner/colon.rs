//! What decides whether a `:name` is a parameter: what it touches, and the brackets around it
//! (docs/PROJECT.md 29.1).

use super::Scanner;
use crate::token::{ParameterKind, Token, TokenKind};

/// What is still open around the position, tracked only from the first `[` on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Open {
    /// `a[1:n]`: a colon here separates the bounds.
    Slice,
    /// `ARRAY[…]` and the lists inside it.
    Values,
    /// An expression of its own again, as in `a[:(:n)]`.
    Parenthesis,
}

/// The tokens behind the position, read only when a `:` or a `[` asks about them.
// @NOTE: this is noted for every token of every scan, so it only copies.
#[derive(Debug, Default)]
pub(super) struct Behind {
    previous: Option<Token>,
    significant: Option<Token>,
}

impl Behind {
    pub(super) fn note(&mut self, token: Token) {
        self.previous = Some(token);
        if !token.kind.is_trivia() {
            self.significant = Some(token);
        }
    }

    /// Whether the token just before, with nothing in between, is a word, a value or a closing
    /// bracket.
    fn ends_a_value(&self, source: &str) -> bool {
        self.previous.is_some_and(|token| {
            matches!(
                token.kind,
                TokenKind::Word
                    | TokenKind::Number
                    | TokenKind::String
                    | TokenKind::DollarString
                    | TokenKind::QuotedIdentifier
                    | TokenKind::Parameter(_)
            ) || matches!(token.text(source), ")" | "]" | "}")
        })
    }

    /// Whether the last token that is not trivia is `ARRAY`, `[` or `,`.
    fn opens_values(&self, source: &str) -> bool {
        self.significant.is_some_and(|token| {
            let text = token.text(source);
            matches!(text, "[" | ",")
                || (token.kind == TokenKind::Word && text.eq_ignore_ascii_case("array"))
        })
    }
}

impl Scanner<'_> {
    pub(super) fn open_bracket(&mut self) -> TokenKind {
        let open = match self.behind.opens_values(self.source) {
            true => Open::Values,
            false => Open::Slice,
        };
        self.open.push(open);
        self.advance_punctuation()
    }

    pub(super) fn close_bracket(&mut self) -> TokenKind {
        while let Some(open) = self.open.pop() {
            if open != Open::Parenthesis {
                break;
            }
        }
        self.advance_punctuation()
    }

    pub(super) fn open_parenthesis(&mut self) -> TokenKind {
        if !self.open.is_empty() {
            self.open.push(Open::Parenthesis);
        }
        self.advance_punctuation()
    }

    pub(super) fn close_parenthesis(&mut self) -> TokenKind {
        if self.open.last() == Some(&Open::Parenthesis) {
            self.open.pop();
        }
        self.advance_punctuation()
    }

    pub(super) fn scan_colon(&mut self) -> TokenKind {
        let next = self.byte_at(self.position + 1);
        if matches!(next, Some(b':' | b'=')) {
            self.position += 2;
            return TokenKind::Operator;
        }
        self.position += 1;
        // @NOTE: `'a':x` in `JSON_OBJECT` and MySQL's `label:loop` touch what is before them.
        let separates =
            self.open.last() == Some(&Open::Slice) || self.behind.ends_a_value(self.source);
        if separates || !self.consume_name() {
            return TokenKind::Punctuation;
        }
        TokenKind::Parameter(ParameterKind::Named)
    }

    /// Letters, digits and `_`, not starting with a digit.
    fn consume_name(&mut self) -> bool {
        let rest = self.source.get(self.position..).unwrap_or("");
        let starts_name = rest
            .chars()
            .next()
            .is_some_and(|first| first.is_alphabetic() || first == '_');
        if !starts_name {
            return false;
        }
        let end = rest
            .find(|character: char| !(character.is_alphanumeric() || character == '_'))
            .unwrap_or(rest.len());
        self.position += end;
        true
    }
}
