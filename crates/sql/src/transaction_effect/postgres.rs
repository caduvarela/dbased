//! Sources: the command pages of the PostgreSQL 14 to 18 reference,
//! <https://www.postgresql.org/docs/18/sql-commands.html>.

use super::TransactionEffect::{
    self, CannotRunInside, ControlsTransaction, MayWrite, NothingToSave,
};
use super::unquoted;

/// What the words say by themselves; `None` leaves it to the read-only check.
pub(super) fn known_effect(words: &[&str]) -> Option<TransactionEffect> {
    match words {
        [
            "begin" | "commit" | "end" | "rollback" | "abort" | "savepoint" | "release",
            ..,
        ]
        | ["start" | "prepare", "transaction", ..] => Some(ControlsTransaction),
        ["set", rest @ ..] => Some(setting_effect(rest)),
        ["reset" | "show", ..] => Some(NothingToSave),
        _ => cannot_run_inside(words).then_some(CannotRunInside),
    }
}

fn setting_effect(words: &[&str]) -> TransactionEffect {
    let (scope, rest) = match words {
        ["session", "characteristics", ..] => return ControlsTransaction,
        [scope @ ("session" | "local"), rest @ ..] => (Some(*scope), rest),
        _ => (None, words),
    };
    let controls = rest.first().is_some_and(|name| {
        matches!(
            unquoted(name),
            "transaction"
                | "transaction_isolation"
                | "transaction_read_only"
                | "transaction_deferrable"
                | "autocommit"
        )
    });
    if controls {
        return ControlsTransaction;
    }
    // @NOTE: these last only until the transaction ends, so they need one.
    if scope == Some("local") || rest.first() == Some(&"constraints") {
        return MayWrite;
    }
    NothingToSave
}

fn cannot_run_inside(words: &[&str]) -> bool {
    let has = |word: &str| words.contains(&word);
    match words {
        // @NOTE: none of the three changes data. `REINDEX` and `CLUSTER` are refused only in
        // some forms (partitioned tables), which the text cannot tell apart.
        ["vacuum" | "reindex" | "cluster", ..]
        | ["alter", "system", ..]
        | ["create" | "drop", "database" | "tablespace", ..]
        | ["create" | "alter" | "drop", "subscription", ..]
        | ["discard", "all", ..] => true,
        ["create", "index", ..] | ["create", "unique", "index", ..] | ["drop", "index", ..] => {
            has("concurrently")
        }
        ["alter", "table", ..] => has("detach") && has("concurrently"),
        ["alter", "database", ..] => words.windows(2).any(|pair| pair == ["set", "tablespace"]),
        _ => false,
    }
}
