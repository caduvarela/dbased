//! Sources: <https://sqlite.org/lang_transaction.html>, <https://sqlite.org/lang_vacuum.html>
//! and <https://sqlite.org/pragma.html>. What the pages leave out was tried on the bundled
//! SQLite: `ATTACH` and `DETACH` run inside a transaction.

use super::TransactionEffect::{
    self, CannotRunInside, ControlsTransaction, MayWrite, NothingToSave,
};
use super::unquoted;

/// Pragmas refused or silently ignored inside a transaction when they set a value.
const FIXED_INSIDE: [&str; 4] = ["foreign_keys", "journal_mode", "synchronous", "temp_store"];

/// Pragmas that only change how this connection behaves.
const CONNECTION_SETTINGS: [&str; 12] = [
    "busy_timeout",
    "cache_size",
    "cache_spill",
    "case_sensitive_like",
    "ignore_check_constraints",
    "locking_mode",
    "mmap_size",
    "query_only",
    "read_uncommitted",
    "recursive_triggers",
    "reverse_unordered_selects",
    "secure_delete",
];

/// Pragmas that only report when they have no value.
const REPORTS: [&str; 17] = [
    "application_id",
    "auto_vacuum",
    "collation_list",
    "compile_options",
    "data_version",
    "database_list",
    "defer_foreign_keys",
    "encoding",
    "freelist_count",
    "function_list",
    "module_list",
    "page_count",
    "page_size",
    "pragma_list",
    "schema_version",
    "table_list",
    "user_version",
];

/// Pragmas whose argument says what to report about.
const REPORTS_ABOUT: [&str; 10] = [
    "foreign_key_check",
    "foreign_key_list",
    "index_info",
    "index_list",
    "index_xinfo",
    "integrity_check",
    "quick_check",
    "table_info",
    "table_list",
    "table_xinfo",
];

/// What the words say by themselves; `None` leaves it to the read-only check.
pub(super) fn known_effect(words: &[&str]) -> Option<TransactionEffect> {
    match words {
        [
            "begin" | "commit" | "end" | "rollback" | "savepoint" | "release",
            ..,
        ] => Some(ControlsTransaction),
        ["vacuum", ..] => Some(CannotRunInside),
        ["attach" | "detach", ..] => Some(NothingToSave),
        ["pragma", _, ".", name, rest @ ..] | ["pragma", name, rest @ ..] => {
            Some(pragma_effect(unquoted(name), rest))
        }
        _ => None,
    }
}

fn pragma_effect(name: &str, rest: &[&str]) -> TransactionEffect {
    // @NOTE: refused after a write, with or without a mode.
    if name == "wal_checkpoint" {
        return CannotRunInside;
    }
    let has_value = matches!(rest.first(), Some(&"=" | &"("));
    let fixed = FIXED_INSIDE.contains(&name);
    let setting = CONNECTION_SETTINGS.contains(&name);
    let reads = if has_value {
        setting || REPORTS_ABOUT.contains(&name)
    } else {
        fixed || setting || REPORTS.contains(&name) || REPORTS_ABOUT.contains(&name)
    };
    match (fixed && has_value, reads) {
        (true, _) => CannotRunInside,
        (false, true) => NothingToSave,
        (false, false) => MayWrite,
    }
}
