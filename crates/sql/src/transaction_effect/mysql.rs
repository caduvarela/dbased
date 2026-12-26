//! Sources: MySQL 8.4 "Statements That Cause an Implicit Commit",
//! <https://dev.mysql.com/doc/refman/8.4/en/implicit-commit.html>, and the
//! `CF_AUTO_COMMIT_TRANS` flags of `sql/sql_parse.cc` in the 8.4 server.

use super::TransactionEffect::{self, CommitsFirst, ControlsTransaction, MayWrite, ReadOnly};
use super::unquoted;

/// What the words say by themselves; `None` leaves it to the read-only check.
pub(super) fn known_effect(words: &[&str]) -> Option<TransactionEffect> {
    match words {
        // @NOTE: anything else after `begin` is a MariaDB compound statement, which writes.
        ["begin"] | ["begin", "work" | ";", ..] => Some(ControlsTransaction),
        ["commit" | "rollback" | "savepoint" | "xa", ..]
        | ["release", "savepoint", ..]
        | ["start", "transaction", ..] => Some(ControlsTransaction),
        ["set", rest @ ..] => Some(setting_effect(rest)),
        ["use" | "show", ..] => Some(ReadOnly),
        _ => commits_first(words).then_some(CommitsFirst),
    }
}

fn setting_effect(words: &[&str]) -> TransactionEffect {
    let has = |word: &str| words.contains(&word);
    if words.iter().any(|word| unquoted(word) == "autocommit") {
        return ControlsTransaction;
    }
    match words {
        ["transaction", ..] | ["global" | "session" | "local", "transaction", ..] => {
            ControlsTransaction
        }
        ["password", ..] | ["default", "role", ..] => CommitsFirst,
        // @NOTE: these change the server, not only this session.
        _ if has("global") || has("persist") || has("persist_only") => MayWrite,
        _ => ReadOnly,
    }
}

fn commits_first(words: &[&str]) -> bool {
    let has = |word: &str| words.contains(&word);
    match words {
        // @NOTE: temporary tables come and go inside a transaction, and `DROP PREPARE` only
        // forgets a prepared statement.
        ["create" | "drop", "temporary", "table" | "tables", ..] | ["drop", "prepare", ..] => false,
        [
            "create" | "alter" | "drop" | "rename" | "truncate" | "grant" | "revoke" | "analyze"
            | "optimize" | "check" | "repair" | "flush" | "install" | "uninstall" | "clone"
            | "restart" | "change",
            ..,
        ]
        | ["cache", "index", ..]
        | ["load", "index", ..]
        | ["import", "table", ..]
        | ["lock" | "unlock", "table" | "tables", ..]
        | ["start" | "stop", "replica" | "slave", ..]
        | ["stop", "group_replication", ..] => true,
        ["reset", rest @ ..] => rest.first() != Some(&"persist"),
        ["load", "data", ..] => has("algorithm") && has("bulk"),
        _ => false,
    }
}
