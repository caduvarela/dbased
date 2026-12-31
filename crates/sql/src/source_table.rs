//! Whether a statement reads a table from one place only (docs/PROJECT.md 22.5). The server
//! says which table a result column came from, but not from which mention of it.

use crate::scanner::tokenize;
use crate::token::{Dialect, TokenKind};

/// True when `statement` combines no queries and names `table` exactly once, not counting the
/// name before a column, as in `orders.id`. Doubt is false.
pub fn names_table_once(statement: &str, table: &str, dialect: Dialect) -> bool {
    let mut tokens = tokenize(statement, dialect);
    // @NOTE: the body of a MySQL `/*! */` comment runs, and it is not read here.
    if tokens
        .iter()
        .any(|token| token.kind == TokenKind::ExecutableComment)
    {
        return false;
    }
    tokens.retain(|token| !token.kind.is_trivia());
    let words = tokens.iter().map(|token| token.text(statement));
    if dialect == Dialect::Sqlite && reads_several_sources(words) {
        return false;
    }
    let table = table.to_lowercase();
    let mut mentions = 0;
    for (index, token) in tokens.iter().enumerate() {
        let text = token.text(statement);
        if token.kind == TokenKind::Word && combines_queries(text) {
            return false;
        }
        // @NOTE: case is ignored, which can only count more and so only adds doubt.
        if name_of(token.kind, text, dialect).is_none_or(|name| name.to_lowercase() != table) {
            continue;
        }
        let before_a_column = tokens
            .get(index + 1)
            .is_some_and(|next| next.text(statement) == ".");
        if !before_a_column {
            mentions += 1;
        }
    }
    mentions == 1
}

/// True when `statement` may put the rows of several queries in one result, where the server
/// reports the table of the first only. Doubt is true.
pub fn combines_result_sets(statement: &str, dialect: Dialect) -> bool {
    tokenize(statement, dialect)
        .iter()
        .any(|token| match token.kind {
            TokenKind::ExecutableComment => true,
            TokenKind::Word => combines_queries(token.text(statement)),
            _ => false,
        })
}

/// SQLite reports the table behind a view, so with a second source in the statement the table
/// it names may be that other source.
fn reads_several_sources<'a>(words: impl Iterator<Item = &'a str>) -> bool {
    const AFTER_SOURCES: [&str; 6] = ["where", "group", "having", "window", "order", "limit"];
    let mut queries = 0;
    let mut in_sources = false;
    for word in words {
        let is = |expected: &str| word.eq_ignore_ascii_case(expected);
        queries += usize::from(is("select"));
        if queries > 1 || is("join") || (in_sources && word == ",") {
            return true;
        }
        in_sources = is("from") || (in_sources && !AFTER_SOURCES.iter().any(|end| is(end)));
    }
    false
}

fn combines_queries(word: &str) -> bool {
    ["union", "intersect", "except"]
        .iter()
        .any(|keyword| word.eq_ignore_ascii_case(keyword))
}

/// The name a token may stand for, without its quotes.
fn name_of(kind: TokenKind, text: &str, dialect: Dialect) -> Option<String> {
    match kind {
        TokenKind::Word => Some(text.to_owned()),
        TokenKind::QuotedIdentifier => unquoted(text),
        // @NOTE: SQLite also reads `'name'` as a table name.
        TokenKind::String if dialect == Dialect::Sqlite => unquoted(text),
        _ => None,
    }
}

fn unquoted(text: &str) -> Option<String> {
    let mut characters = text.chars();
    let opening = characters.next()?;
    let closing = if opening == '[' { ']' } else { opening };
    let inner = characters.as_str().strip_suffix(closing)?;
    Some(inner.replace(&format!("{closing}{closing}"), &closing.to_string()))
}
