//! Finds the word that says what kind of statement a text is.

use crate::scanner::tokenize;
use crate::token::{Dialect, Token, TokenKind};

/// The first keyword of a statement, lowercased, looking past comments, opening parentheses and
/// stray terminators. Empty when the statement does not start with a word.
pub fn first_keyword(source: &str, dialect: Dialect) -> String {
    let tokens = tokenize(source, dialect);
    leading_word(source, &tokens)
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

/// The tokens that carry meaning, starting at the first one that may name the statement.
pub(crate) fn statement_tokens<'a>(
    source: &'a str,
    tokens: &'a [Token],
) -> impl Iterator<Item = &'a Token> {
    tokens
        .iter()
        .filter(|token| !token.kind.is_trivia())
        .skip_while(|token| matches!(token.text(source), "(" | ";"))
}

pub(crate) fn leading_word<'a>(source: &'a str, tokens: &'a [Token]) -> Option<&'a str> {
    let first = statement_tokens(source, tokens).next()?;
    (first.kind == TokenKind::Word).then(|| first.text(source))
}
