//! The guarantee: only whitespace and keyword case may differ.

use super::FormatError;
use super::atom::{Atom, atoms};
use crate::split::split_statements;
use crate::token::{Dialect, TokenKind};

pub(super) fn check(before: &str, after: &str, dialect: Dialect) -> Result<(), FormatError> {
    let original = atoms(before, dialect);
    let formatted = atoms(after, dialect);
    let same_tokens = original.len() == formatted.len()
        && original.iter().zip(&formatted).all(|(a, b)| same(a, b));
    let same_strings = pairs(&original).eq(pairs(&formatted));
    if !same_tokens || !same_strings {
        return Err(FormatError::TokensChanged);
    }
    if shape(before, dialect) != shape(after, dialect) {
        return Err(FormatError::StatementsChanged);
    }
    Ok(())
}

fn same(original: &Atom, formatted: &Atom) -> bool {
    if original.kind != formatted.kind {
        return false;
    }
    match original.kind {
        TokenKind::Word => original.text.eq_ignore_ascii_case(formatted.text),
        _ => original.text == formatted.text,
    }
}

/// Postgres joins two string literals only across a line break.
fn pairs<'a>(atoms: &'a [Atom]) -> impl Iterator<Item = bool> + 'a {
    atoms
        .windows(2)
        .filter(|pair| pair.iter().all(|atom| atom.kind == TokenKind::String))
        .map(|pair| pair[1].newline_before)
}

/// How many tokens each statement holds, and whether a terminator ends it.
fn shape(source: &str, dialect: Dialect) -> Vec<(usize, bool)> {
    split_statements(source, dialect)
        .iter()
        .map(|statement| {
            let held = atoms(statement.text(source), dialect)
                .iter()
                .filter(|atom| !atom.is_comment())
                .count();
            (held, statement.terminator.is_some())
        })
        .collect()
}
