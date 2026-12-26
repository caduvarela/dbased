//! Whether a statement may have changed where a session finds unqualified names
//! (docs/PROJECT.md 15.3).

use crate::keyword::statement_tokens;
use crate::scanner::tokenize;
use crate::token::{Dialect, Token, TokenKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchPathChange {
    /// MySQL `USE`: the text says it all.
    Use(String),
    /// Postgres: only the session knows the path now.
    Reread,
}

/// Follows the statements of one session.
#[derive(Debug, Default)]
pub struct SearchPathTracker {
    // @NOTE: a `SET` may sit in an open transaction, whose end can undo it; the text cannot
    // tell, so every end up to the next one is read again.
    set_since_transaction_end: bool,
}

impl SearchPathTracker {
    /// Call for every statement sent to the server; `succeeded` is whether it ran to its end.
    pub fn observe(
        &mut self,
        statement: &str,
        dialect: Dialect,
        succeeded: bool,
    ) -> Option<SearchPathChange> {
        let tokens = tokenize(statement, dialect);
        match dialect {
            Dialect::Postgres => self.observe_postgres(statement, &tokens),
            Dialect::MySql if succeeded => used_database(statement, &tokens),
            Dialect::MySql | Dialect::Sqlite => None,
        }
    }

    /// The session closed, taking its settings with it.
    pub fn session_ended(&mut self) {
        self.set_since_transaction_end = false;
    }

    fn observe_postgres(&mut self, statement: &str, tokens: &[Token]) -> Option<SearchPathChange> {
        let words: Vec<String> = statement_tokens(statement, tokens)
            .take(4)
            .map(|token| token.text(statement).to_ascii_lowercase())
            .collect();
        let word = |index: usize| words.get(index).map_or("", String::as_str);
        let ends_transaction = matches!(word(0), "commit" | "end" | "rollback" | "abort")
            || (word(0) == "prepare" && word(1) == "transaction");
        if ends_transaction {
            if !self.set_since_transaction_end {
                return None;
            }
            // @NOTE: `ROLLBACK TO` leaves the transaction open.
            if !words.iter().any(|known| known == "to") {
                self.set_since_transaction_end = false;
            }
            return Some(SearchPathChange::Reread);
        }
        if word(0) == "show" || !(sets_path(&words) || names_search_path(statement, tokens)) {
            return None;
        }
        self.set_since_transaction_end = true;
        Some(SearchPathChange::Reread)
    }
}

/// `SET SCHEMA`, `SET ROLE` and the like, which move the path without naming it.
fn sets_path(words: &[String]) -> bool {
    let word = |index: usize| words.get(index).map_or("", String::as_str);
    let scoped = matches!(word(1), "session" | "local");
    let subject = if scoped { word(2) } else { word(1) };
    match word(0) {
        "set" => {
            matches!(subject, "schema" | "role" | "authorization")
                || (word(1) == "session" && word(2) == "authorization")
        }
        "reset" => matches!(word(1), "all" | "role" | "session"),
        "discard" => word(1) == "all",
        _ => false,
    }
}

// @NOTE: strings and dollar quotes count, for `set_config()` and `DO` blocks.
fn names_search_path(statement: &str, tokens: &[Token]) -> bool {
    tokens
        .iter()
        .filter(|token| !token.kind.is_trivia())
        .any(|token| {
            token
                .text(statement)
                .to_ascii_lowercase()
                .contains("search_path")
        })
}

fn used_database(statement: &str, tokens: &[Token]) -> Option<SearchPathChange> {
    let mut leading = statement_tokens(statement, tokens);
    let is_use = leading
        .next()
        .is_some_and(|token| token.text(statement).eq_ignore_ascii_case("use"));
    if !is_use {
        return None;
    }
    let name = leading.next()?;
    let text = name.text(statement);
    let database = match name.kind {
        TokenKind::Word => text.to_owned(),
        TokenKind::QuotedIdentifier => text
            .strip_prefix('`')?
            .strip_suffix('`')?
            .replace("``", "`"),
        _ => return None,
    };
    Some(SearchPathChange::Use(database))
}
