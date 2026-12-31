//! The language of the interface (docs/PROJECT.md 6.6). Texts live in `locales/`, one file
//! per language; SQL, object names, server messages and logs are never translated.

use std::borrow::Cow;

use dbased_commands::{
    ConnectionsFileProblem, CoreSentence, ErrorInfo, ErrorKind, HistoryProblem, NetworkCause,
    ParameterRefusal, StorageProblem, UpdateProblem,
};

pub const ENGLISH: &str = "en";
pub const PORTUGUESE: &str = "pt-BR";

/// Looks a key up in the current language, with `%{name}` placeholders.
macro_rules! tr {
    ($key:expr) => {
        $crate::i18n::text($key).to_string()
    };
    ($key:expr, $($name:ident = $value:expr),+ $(,)?) => {
        rust_i18n::t!($key, locale = $crate::i18n::current(), $($name = $value),+).into_owned()
    };
}

/// The same for a text that depends on a number: the key has a `one` and an `other` form,
/// and `%{count}` is the number with its thousands separators.
macro_rules! tr_count {
    ($key:literal, $count:expr $(, $name:ident = $value:expr)* $(,)?) => {{
        let number = $count as u64;
        // @NOTE: English and Portuguese only tell one from the rest.
        let key = if number == 1 {
            concat!($key, ".one")
        } else {
            concat!($key, ".other")
        };
        let shown = $crate::state::format_count(number);
        tr!(key, count = shown $(, $name = $value)*)
    }};
}

/// The text of a key that takes no placeholders. A key with no translation shows itself.
pub fn text(key: &'static str) -> &'static str {
    text_in(current(), key)
}

pub fn text_in(locale: &str, key: &'static str) -> &'static str {
    match rust_i18n::t!(key, locale = locale) {
        Cow::Borrowed(found) => found,
        Cow::Owned(_) => key,
    }
}

// @NOTE: tests run side by side in one process, so there each thread has its own language.
#[cfg(test)]
thread_local! {
    static TEST_LOCALE: std::cell::Cell<&'static str> = const { std::cell::Cell::new(ENGLISH) };
}

pub fn current() -> &'static str {
    #[cfg(test)]
    return TEST_LOCALE.get();
    #[cfg(not(test))]
    known(&rust_i18n::locale())
}

/// Switches this crate's texts and the component library's own.
pub fn set_locale(locale: &str) {
    let locale = known(locale);
    #[cfg(test)]
    TEST_LOCALE.set(locale);
    gpui_component::set_locale(locale);
}

/// The supported language closest to a locale name such as `pt_BR.UTF-8`.
pub fn known(locale: &str) -> &'static str {
    if locale.to_ascii_lowercase().starts_with("pt") {
        PORTUGUESE
    } else {
        ENGLISH
    }
}

/// What the operating system is set to.
pub fn system_locale() -> &'static str {
    // @NOTE: tests must not depend on the machine they run on.
    if cfg!(test) {
        return ENGLISH;
    }
    sys_locale::get_locale().map_or(ENGLISH, |locale| known(&locale))
}

/// Puts an error of the contract into words. The core's own part is translated from the
/// kind; whatever detail follows it, and every database message, is shown as sent.
pub fn error_message(error: &ErrorInfo) -> String {
    if let Some(message) = crate::certificate_texts::certificate(error, None) {
        return message;
    }
    if let Some(message) = crate::ssh_texts::error_message(error) {
        return message;
    }
    let (key, prefix) = match error.kind {
        ErrorKind::Connection => ("error.connection", "could not connect: "),
        ErrorKind::Authentication => ("error.authentication", "authentication failed: "),
        ErrorKind::LoginRefused => ("error.login_refused", "the server refused the login: "),
        ErrorKind::Tls => ("error.tls", "TLS failure: "),
        ErrorKind::Timeout => ("error.timeout", "timed out: "),
        ErrorKind::Configuration => ("error.configuration", "invalid configuration: "),
        ErrorKind::Protocol => ("error.protocol", "protocol error: "),
        ErrorKind::SessionClosed => ("error.session_closed", "the session is closed "),
        ErrorKind::CancelFailed => ("error.cancel_failed", "cancel failed: "),
        ErrorKind::NotImplemented => ("error.not_implemented", "not implemented yet: "),
        ErrorKind::Unsupported => (
            "error.unsupported",
            "operation not supported by this driver: ",
        ),
        ErrorKind::InvalidChange => ("error.invalid_change", "invalid change set: "),
        ErrorKind::InvalidSelection => ("error.invalid_selection", "invalid selection: "),
        ErrorKind::Storage => ("error.storage", "storage failure: "),
        ErrorKind::SessionStorage(problem) => return storage_problem(problem),
        ErrorKind::HistoryStorage(problem) => return history_problem(problem),
        ErrorKind::SecretStore => ("error.secret_store", "secret store failure: "),
        ErrorKind::Internal => ("error.internal", "internal error: "),
        ErrorKind::TlsUnsupported => return tr!("error.tls_unsupported"),
        // @NOTE: told above, from what the certificate says.
        ErrorKind::TlsUnknownAuthority
        | ErrorKind::TlsWrongName
        | ErrorKind::TlsExpired
        | ErrorKind::TlsSelfSigned => return error.message.clone(),
        // @NOTE: told above, keeping what the Core named.
        ErrorKind::SshUnreachable { .. }
        | ErrorKind::SshHostKeyUnknown
        | ErrorKind::SshHostKeyChanged
        | ErrorKind::SshHostKeyRevoked
        | ErrorKind::SshSecretRequired(_)
        | ErrorKind::SshLoginRefused(_)
        | ErrorKind::SshForwardingRefused
        | ErrorKind::SshTargetUnreachable { .. }
        | ErrorKind::SshUnsupported(_)
        | ErrorKind::SshLost(_) => return error.message.clone(),
        ErrorKind::ConnectTimeout { seconds } => {
            return tr!("error.connect_timeout", seconds = seconds);
        }
        ErrorKind::PasswordRequired => return fixed(error, "error.password_required"),
        ErrorKind::UnknownConnection => return fixed(error, "error.unknown_connection"),
        ErrorKind::UnknownTab => return fixed(error, "error.unknown_tab"),
        ErrorKind::UnknownResult => return fixed(error, "error.unknown_result"),
        ErrorKind::TabBusy => return fixed(error, "error.tab_busy"),
        ErrorKind::EmptyScript => return fixed(error, "error.empty_script"),
        ErrorKind::UnknownBrowse => return fixed(error, "error.unknown_browse"),
        ErrorKind::BrowseBusy => return fixed(error, "error.browse_busy"),
        ErrorKind::StaleBrowse => return fixed(error, "error.stale_browse"),
        ErrorKind::BrowseCancelled => return fixed(error, "error.browse_cancelled"),
        ErrorKind::InvalidFilter => return fixed(error, "error.invalid_filter"),
        ErrorKind::ConnectionsFile(problem) => return connections_file_problem(problem),
        ErrorKind::Update(problem) => return update_problem(problem),
        ErrorKind::WriteNotConfirmed => return fixed(error, "error.write_not_confirmed"),
        ErrorKind::ImplicitCommit { statements } => {
            return tr_count!("error.implicit_commit", statements);
        }
        ErrorKind::ParametersMissing { ref names } => {
            return tr!("error.parameters_missing", names = names.join(", "));
        }
        ErrorKind::ParametersNotAllowed { reason, .. } => {
            let key = match reason {
                ParameterRefusal::Statement => "error.parameters_not_allowed",
                ParameterRefusal::ReadsStatementBefore => "error.parameters_unseen_statement",
            };
            return fixed(error, key);
        }
        ErrorKind::ParameterInvalid { ref name } => {
            return tr!("error.parameter_invalid", name = name);
        }
        ErrorKind::NoTransaction => return fixed(error, "error.no_transaction"),
        ErrorKind::TransactionAborted => return fixed(error, "error.transaction_aborted"),
        ErrorKind::TransactionLost => return fixed(error, "error.transaction_lost"),
        ErrorKind::CommitUnknown => return fixed(error, "error.commit_unknown"),
        ErrorKind::LostWhileRunning => return fixed(error, "error.lost_while_running"),
        ErrorKind::SessionSettingsLost => return fixed(error, "error.session_settings_lost"),
        ErrorKind::CommitRolledBack => (
            "error.commit_rolled_back",
            "the commit failed and the database undid the changes: ",
        ),
        ErrorKind::CommitCancelled => return fixed(error, "error.commit_cancelled"),
        // @NOTE: a driver refuses a statement in this shape too, with no SQLSTATE.
        ErrorKind::Database => return with_refusing_setting(error),
    };
    match error.message.strip_prefix(prefix) {
        Some(detail) if error.kind == ErrorKind::Connection => {
            let detail = system_detail(&core_detail(detail));
            tr!(key, detail = detail)
        }
        Some(detail) => {
            let detail = core_detail(detail);
            tr!(key, detail = detail)
        }
        None => error.message.clone(),
    }
}

fn connections_file_problem(problem: ConnectionsFileProblem) -> String {
    match problem {
        ConnectionsFileProblem::Unreadable => tr!("share.unreadable"),
        ConnectionsFileProblem::Newer { format } => tr!("share.newer", format = format),
        ConnectionsFileProblem::TooLarge => tr!("share.too_large"),
        ConnectionsFileProblem::TooMany => tr!("share.too_many"),
        ConnectionsFileProblem::AnswersMismatch => tr!("share.answers_mismatch"),
    }
}

fn update_problem(problem: UpdateProblem) -> String {
    match problem {
        UpdateProblem::Unreachable => tr!("update.unreachable"),
        UpdateProblem::RateLimited { seconds } => {
            tr!("update.rate_limited", minutes = seconds.div_ceil(60))
        }
        UpdateProblem::BadAnswer => tr!("update.bad_answer"),
        UpdateProblem::NotVerified => tr!("update.not_verified"),
        UpdateProblem::TooLarge => tr!("update.too_large"),
        UpdateProblem::NoFile => tr!("update.no_file"),
        UpdateProblem::NoKey => tr!("update.no_key"),
        UpdateProblem::Storage => tr!("update.storage"),
        UpdateProblem::Cancelled => tr!("update.cancelled"),
        UpdateProblem::NothingToInstall => tr!("update.nothing_to_install"),
    }
}

/// A database's error, followed by the setting of ours that made it refuse.
fn with_refusing_setting(error: &ErrorInfo) -> String {
    let message = core_detail(&error.message);
    let hint = error
        .database
        .as_ref()
        .and_then(|database| database.hint.as_deref())
        .filter(|hint| *hint == CoreSentence::ReadOnlySetting.english());
    match hint {
        Some(hint) => format!("{message}: {}", hint_text(hint)),
        None => message,
    }
}

/// A hint of the Core's in the user's language; a server's is shown as sent.
pub fn hint_text(hint: &str) -> String {
    core_detail(hint)
}

/// The Core's own sentence in the user's language; anything else is shown as sent.
fn core_detail(detail: &str) -> String {
    // @NOTE: in English the Core's words are the text.
    if current() == ENGLISH {
        return detail.to_string();
    }
    match CoreSentence::find(detail) {
        Some((sentence, rest)) => format!("{}{rest}", text(sentence.text_key())),
        None => detail.to_string(),
    }
}

/// What a driver passes on from the system, with its common causes in the user's language.
/// Anything else is shown as sent, as is the text of another system, which Windows has already
/// translated.
fn system_detail(detail: &str) -> String {
    let lower = detail.to_ascii_lowercase();
    let said = |phrases: &[&str]| phrases.iter().any(|phrase| lower.contains(phrase));
    let cause = if said(&["connection refused"]) {
        NetworkCause::Refused
    } else if said(&["timed out"]) {
        NetworkCause::TimedOut
    } else if said(&["failed to lookup address"]) {
        NetworkCause::NameNotFound
    } else if said(&["network is unreachable", "no route to host"]) {
        NetworkCause::Unreachable
    } else {
        return detail.to_string();
    };
    crate::ssh_texts::network_cause(&cause)
}

/// Why the query history cannot be read or written.
pub fn history_problem(problem: HistoryProblem) -> String {
    match problem {
        HistoryProblem::Storage(StorageProblem::PermissionDenied) => {
            tr!("history.problem.permission_denied")
        }
        HistoryProblem::Storage(StorageProblem::NoDirectory) => {
            tr!("history.problem.no_directory")
        }
        // @NOTE: the other reasons read the same as the session's.
        HistoryProblem::Storage(problem) => storage_problem(problem),
        HistoryProblem::Busy => tr!("history.problem.busy"),
        HistoryProblem::NewerVersion => tr!("history.problem.newer_version"),
        HistoryProblem::Damaged => tr!("history.problem.damaged"),
    }
}

/// Why the saved session cannot be written, without the Core's English.
pub fn storage_problem(problem: StorageProblem) -> String {
    match problem {
        StorageProblem::DiskFull => tr!("session.problem.disk_full"),
        StorageProblem::PermissionDenied => tr!("session.problem.permission_denied"),
        StorageProblem::ReadOnly => tr!("session.problem.read_only"),
        StorageProblem::NoDirectory => tr!("session.problem.no_directory"),
        StorageProblem::Other { code: Some(code) } => {
            tr!("session.problem.system", code = code)
        }
        StorageProblem::Other { code: None } => tr!("session.problem.unknown"),
    }
}

/// A kind whose whole message is the core's fixed English sentence.
fn fixed(error: &ErrorInfo, key: &'static str) -> String {
    // @NOTE: in English the message stays as sent, so nothing is lost if the core says more.
    if current() == ENGLISH {
        return error.message.clone();
    }
    text(key).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_common_system_cause_is_said_in_portuguese() {
        set_locale(PORTUGUESE);
        let error = ErrorInfo {
            kind: ErrorKind::Connection,
            message: "could not connect: error communicating with database: Connection refused \
                      (os error 111)"
                .to_string(),
            database: None,
            identity: None,
        };

        let shown = error_message(&error);
        set_locale(ENGLISH);

        assert!(shown.contains("a conexão foi recusada"), "{shown}");
    }

    #[test]
    fn a_connect_timeout_is_said_whole_in_portuguese() {
        set_locale(PORTUGUESE);
        let error = ErrorInfo {
            kind: ErrorKind::ConnectTimeout { seconds: 15 },
            message: "timed out: the server did not answer".to_string(),
            database: None,
            identity: None,
        };

        let shown = error_message(&error);
        set_locale(ENGLISH);

        assert!(shown.contains("15 s"), "{shown}");
        assert!(!shown.contains("server"), "{shown}");
    }

    fn failed(kind: ErrorKind, message: &str) -> ErrorInfo {
        ErrorInfo {
            kind,
            message: message.to_string(),
            database: None,
            identity: None,
        }
    }

    #[test]
    fn every_sentence_of_the_core_has_its_text_in_both_languages() {
        for sentence in CoreSentence::ALL {
            set_locale(ENGLISH);
            assert_eq!(text(sentence.text_key()), sentence.english());
            set_locale(PORTUGUESE);
            let said = text(sentence.text_key());
            assert_ne!(said, sentence.english(), "{sentence:?}");
            assert_ne!(said, sentence.text_key(), "{sentence:?}");
            set_locale(ENGLISH);
        }
    }

    #[test]
    fn a_sentence_of_the_core_is_said_in_portuguese_with_what_follows_it() {
        set_locale(PORTUGUESE);
        let timeout = failed(ErrorKind::Timeout, "timed out: sending the cancel");
        let storage = failed(
            ErrorKind::Storage,
            "storage failure: cannot read config: denied",
        );

        let timeout = error_message(&timeout);
        let storage = error_message(&storage);
        set_locale(ENGLISH);

        assert!(timeout.ends_with("ao enviar o cancelamento"), "{timeout}");
        assert!(
            storage.ends_with("não foi possível ler a configuração: denied"),
            "{storage}"
        );
    }
}
