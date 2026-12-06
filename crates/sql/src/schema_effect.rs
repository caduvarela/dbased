//! Whether a statement may have changed what a schema browser shows (docs/PROJECT.md 4.2).

use crate::scanner::tokenize;
use crate::split::split_statements;
use crate::token::{Dialect, Token, TokenKind};

/// What running one statement may have done to the schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaEffect {
    /// A read, plain data change or session setting.
    Unchanged,
    /// DDL, anything that can hide DDL, and everything not recognised.
    MayChange,
    /// Commits the open transaction, which shows its schema changes to other sessions.
    Commit,
    /// SQLite `RELEASE`: commits only when it releases the outermost savepoint.
    MayCommit,
    /// Discards the whole open transaction.
    Rollback,
}

/// First words of statements that cannot create, alter or drop an object.
const HARMLESS_STARTS: [&str; 26] = [
    "insert",
    "update",
    "delete",
    "replace",
    "merge",
    "set",
    "reset",
    "begin",
    "savepoint",
    "use",
    "pragma",
    "analyze",
    "vacuum",
    "reindex",
    "checkpoint",
    "prepare",
    "deallocate",
    "declare",
    "fetch",
    "close",
    "move",
    "listen",
    "unlisten",
    "notify",
    "lock",
    "unlock",
];
const READING_STARTS: [&str; 5] = ["select", "with", "values", "table", "show"];
const EXPLAINING_STARTS: [&str; 3] = ["explain", "describe", "desc"];
/// What an `EXPLAIN ANALYZE`, which runs its statement, must not contain.
const RUNNABLE_CHANGES: [&str; 5] = ["create", "alter", "drop", "execute", "call"];

/// Classifies one statement, as produced by the splitter.
///
/// @NOTE: this reads text, not the schema: a `SELECT` calling a function that runs DDL, or a
/// data change firing a trigger that does, counts as `Unchanged`.
// @TODO: use `sqlparser` to name the affected object, so invalidation can be scoped.
pub fn schema_effect(statement: &str, dialect: Dialect) -> SchemaEffect {
    let tokens = tokenize(statement, dialect);
    // @NOTE: the server runs the body of an executable comment, which may hide DDL.
    let has_executable_comment = tokens
        .iter()
        .any(|token| token.kind == TokenKind::ExecutableComment);
    // @NOTE: a text sent whole under a custom `DELIMITER` may carry several statements.
    if has_executable_comment || split_statements(statement, dialect).len() > 1 {
        return SchemaEffect::MayChange;
    }
    let significant: Vec<&Token> = tokens
        .iter()
        .filter(|token| !token.kind.is_trivia())
        .collect();
    let mut leading = significant
        .iter()
        .skip_while(|token| matches!(token.text(statement), "(" | ";"));
    let Some(first) = leading.next() else {
        return SchemaEffect::Unchanged;
    };
    if first.kind != TokenKind::Word {
        return SchemaEffect::MayChange;
    }
    let first = first.text(statement).to_ascii_lowercase();
    let words: Vec<String> = significant
        .iter()
        .map(|token| match token.kind {
            TokenKind::Word => token.text(statement).to_ascii_lowercase(),
            _ => String::new(),
        })
        .collect();
    let has = |word: &str| words.iter().any(|known| known == word);
    let second = leading.next().map(|token| token.text(statement));
    let second_is = |word: &str| second.is_some_and(|text| text.eq_ignore_ascii_case(word));
    let creates_by_select = dialect == Dialect::Postgres && selects_into_a_table(&words);
    let unchanged_unless = |changes: bool| {
        if changes {
            SchemaEffect::MayChange
        } else {
            SchemaEffect::Unchanged
        }
    };

    let first = first.as_str();
    if READING_STARTS.contains(&first) {
        return unchanged_unless(creates_by_select);
    }
    if EXPLAINING_STARTS.contains(&first) {
        let runs = has("analyze") || has("analyse");
        let changes = RUNNABLE_CHANGES.iter().any(|word| has(word)) || creates_by_select;
        return unchanged_unless(runs && changes);
    }
    if HARMLESS_STARTS.contains(&first) {
        return SchemaEffect::Unchanged;
    }
    match first {
        "start" => unchanged_unless(!second_is("transaction")),
        // @NOTE: a prepared transaction may come from anywhere, so its commit counts as a change.
        "commit" if second_is("prepared") => SchemaEffect::MayChange,
        "commit" => SchemaEffect::Commit,
        "end" if dialect != Dialect::MySql => SchemaEffect::Commit,
        "rollback" if has("to") => SchemaEffect::Unchanged,
        "rollback" => SchemaEffect::Rollback,
        "abort" if dialect == Dialect::Postgres => SchemaEffect::Rollback,
        "release" if dialect == Dialect::Sqlite => SchemaEffect::MayCommit,
        "release" => SchemaEffect::Unchanged,
        _ => SchemaEffect::MayChange,
    }
}

/// Postgres `SELECT ... INTO name` creates a table. `words` holds one entry per significant
/// token, empty for the ones that are not words.
fn selects_into_a_table(words: &[String]) -> bool {
    words.iter().enumerate().any(|(index, word)| {
        let previous = index.checked_sub(1).and_then(|before| words.get(before));
        word == "into" && !previous.is_some_and(|before| before == "insert" || before == "merge")
    })
}

/// Follows the statements of one session and tells which of them may have changed the schema
/// other sessions see.
#[derive(Debug, Default)]
pub struct SchemaChangeTracker {
    // @NOTE: a change may sit in an open transaction. The text cannot tell, so it is assumed
    // until a commit or rollback; the price is at most one extra reload.
    uncommitted: bool,
}

impl SchemaChangeTracker {
    /// Call for every statement sent to the server, whatever came of it: a failed or
    /// cancelled one may have applied partially. `succeeded` is whether it ran to its end.
    /// Returns whether loaded metadata may now be stale.
    pub fn observe(&mut self, statement: &str, dialect: Dialect, succeeded: bool) -> bool {
        match schema_effect(statement, dialect) {
            SchemaEffect::Unchanged => false,
            SchemaEffect::MayChange => {
                self.uncommitted = true;
                true
            }
            SchemaEffect::Commit => {
                let publishes = self.uncommitted;
                self.uncommitted &= !succeeded;
                publishes
            }
            SchemaEffect::MayCommit => self.uncommitted,
            SchemaEffect::Rollback => {
                self.uncommitted &= !succeeded;
                false
            }
        }
    }

    /// The session closed, taking any open transaction with it.
    pub fn session_ended(&mut self) {
        self.uncommitted = false;
    }
}
