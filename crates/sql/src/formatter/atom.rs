//! The tokens of one statement without their whitespace, remembering what the whitespace said.

use crate::scanner::tokenize;
use crate::token::{Dialect, Token, TokenKind};

#[derive(Debug, Clone, Copy)]
pub(super) struct Atom<'a> {
    pub kind: TokenKind,
    /// Without the `\r` a line comment keeps from a CRLF break.
    pub text: &'a str,
    pub space_before: bool,
    pub newline_before: bool,
    pub newline_after: bool,
}

impl Atom<'_> {
    pub fn is_comment(&self) -> bool {
        matches!(
            self.kind,
            TokenKind::LineComment | TokenKind::BlockComment | TokenKind::ExecutableComment
        )
    }

    pub fn is(&self, word: &str) -> bool {
        self.kind == TokenKind::Word && self.text.eq_ignore_ascii_case(word)
    }

    pub fn is_any(&self, words: &[&str]) -> bool {
        words.iter().any(|word| self.is(word))
    }

    /// A comment that must be the last thing on its line.
    pub fn ends_its_line(&self) -> bool {
        self.kind == TokenKind::LineComment || (self.is_comment() && self.newline_after)
    }

    /// A comment that stands alone on its line.
    pub fn owns_its_line(&self) -> bool {
        self.is_comment() && self.newline_before && self.ends_its_line()
    }
}

/// Whether an `end` right after `previous` can close a `CASE`, rather than name a column.
pub(super) fn may_precede_end(previous: &Atom) -> bool {
    let expects_value = previous.kind == TokenKind::Operator
        || matches!(previous.text, "," | "(" | ".")
        || previous.is_any(&["and", "case", "else", "or", "then", "when"]);
    !expects_value
}

pub(super) fn atoms(source: &str, dialect: Dialect) -> Vec<Atom<'_>> {
    let mut atoms: Vec<Atom> = Vec::new();
    let mut space = false;
    let mut newline = false;
    for token in tokenize(source, dialect) {
        if token.kind == TokenKind::Whitespace {
            space = true;
            newline = token.text(source).contains('\n');
            if let Some(last) = atoms.last_mut() {
                last.newline_after = newline;
            }
            continue;
        }
        atoms.push(atom(source, &token, space, newline));
        space = false;
        newline = false;
    }
    atoms
}

fn atom<'a>(source: &'a str, token: &Token, space_before: bool, newline_before: bool) -> Atom<'a> {
    let text = token.text(source);
    let text = if token.kind == TokenKind::LineComment {
        text.trim_end_matches('\r')
    } else {
        text
    };
    Atom {
        kind: token.kind,
        text,
        space_before,
        newline_before,
        newline_after: false,
    }
}
