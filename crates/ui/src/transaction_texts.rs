//! What a transaction and its mode are called, the same wherever they are said.

use dbased_commands::{TransactionInfo, TransactionMode};

/// What a mode does, in the few words a menu has room for.
pub fn mode_summary(mode: TransactionMode) -> &'static str {
    crate::i18n::text(match mode {
        TransactionMode::Off => "transaction.short_off",
        TransactionMode::Smart => "transaction.short_smart",
        TransactionMode::Manual => "transaction.short_manual",
    })
}

pub fn mode_name(mode: TransactionMode) -> &'static str {
    crate::i18n::text(match mode {
        TransactionMode::Off => "transaction.mode_off",
        TransactionMode::Smart => "transaction.mode_smart",
        TransactionMode::Manual => "transaction.mode_manual",
    })
}

/// "Not saved: 3 statements, 4 min", or what stands in its place.
pub fn state_text(info: &TransactionInfo, minutes: u64) -> String {
    if info.aborted {
        return tr!("transaction.failed");
    }
    let age = match minutes {
        0 => tr!("transaction.just_now"),
        minutes => tr_count!("transaction.age", minutes),
    };
    match info.statements {
        0 => tr!("transaction.open", age = age),
        statements => tr_count!("transaction.waiting", statements, age = age),
    }
}
