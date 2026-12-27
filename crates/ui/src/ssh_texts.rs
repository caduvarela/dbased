//! What went wrong on the way through an SSH server (docs/PROJECT.md 28.7): the server, the
//! login, the forwarding and the database are told apart, and whatever the Core named is kept
//! in both languages.

use dbased_commands::{ErrorInfo, ErrorKind};

const CORE_PREFIX: &str = "SSH: ";
const PASSPHRASE_OF: &str = "a secret is needed: the passphrase of ";

/// `None` when the error is not about SSH.
pub fn error_message(error: &ErrorInfo) -> Option<String> {
    let said = error
        .message
        .strip_prefix(CORE_PREFIX)
        .unwrap_or(&error.message);
    Some(match error.kind {
        ErrorKind::SshUnreachable => unreachable(said),
        ErrorKind::SshHostKeyUnknown => tr!("error.ssh_host_key_unknown"),
        ErrorKind::SshHostKeyChanged => tr!("error.ssh_host_key_changed"),
        ErrorKind::SshHostKeyRevoked => tr!("error.ssh_host_key_revoked"),
        ErrorKind::SshSecretRequired => tr!("error.ssh_secret_required"),
        ErrorKind::SshLoginRefused => login_refused(said),
        ErrorKind::SshForwardingRefused => tr!("error.ssh_forwarding_refused"),
        ErrorKind::SshTargetUnreachable => target_unreachable(said),
        ErrorKind::SshUnsupported => unsupported(said),
        ErrorKind::SshLost => lost(said),
        _ => return None,
    })
}

/// The key file a passphrase is asked for, as the Core named it.
pub fn passphrase_file(message: &str) -> Option<&str> {
    let said = message.strip_prefix(CORE_PREFIX).unwrap_or(message);
    said.strip_prefix(PASSPHRASE_OF)
}

fn unreachable(said: &str) -> String {
    let parts = said
        .strip_prefix("the SSH server ")
        .and_then(|rest| rest.split_once(" could not be reached: "));
    match parts {
        Some((server, detail)) => {
            tr!("error.ssh_unreachable_at", server = server, detail = detail)
        }
        None => tr!("error.ssh_unreachable"),
    }
}

fn login_refused(said: &str) -> String {
    let Some(problem) = said.strip_prefix("the SSH server did not accept the login: ") else {
        return tr!("error.ssh_login_refused");
    };
    let problem = match problem {
        "no SSH agent and no key file was found" => tr!("ssh.problem.no_keys"),
        "there is no key to try in the key files, and the agent holds none" => {
            tr!("ssh.problem.no_keys_with_agent")
        }
        "the keys were not accepted" => tr!("ssh.problem.keys_rejected"),
        "the password was not accepted" => tr!("ssh.problem.password_rejected"),
        "the server does not accept this way of logging in" => {
            tr!("ssh.problem.method_not_allowed")
        }
        "the passphrase does not open the key" => tr!("ssh.problem.wrong_passphrase"),
        other => other.to_string(),
    };
    tr!("error.ssh_login_refused_because", problem = problem)
}

fn target_unreachable(said: &str) -> String {
    match said.strip_prefix("the SSH server could not reach ") {
        Some(target) => tr!("error.ssh_target_unreachable_at", target = target),
        None => tr!("error.ssh_target_unreachable"),
    }
}

/// The name of what is not supported, out of the Core's sentence; the sentence itself when it
/// is not one of the known ones, so that nothing is lost.
fn unsupported(said: &str) -> String {
    let what = said.strip_prefix("not supported: ").unwrap_or(said);
    let option = what
        .strip_suffix(" in the SSH configuration")
        .and_then(|name| name.strip_prefix('`')?.strip_suffix('`'));
    if let Some(option) = option {
        return tr!("error.ssh_unsupported_option", option = option);
    }
    let path = what
        .strip_prefix("the path ")
        .and_then(|rest| rest.strip_suffix(" in the SSH configuration"));
    if let Some(path) = path {
        return tr!("error.ssh_unsupported_path", path = path);
    }
    if let Some(name) = what.strip_prefix("the server name ") {
        return tr!("error.ssh_unsupported_name", name = name);
    }
    if what == "a server that asks for more than a password, such as a second factor" {
        return tr!("error.ssh_unsupported_second_factor");
    }
    tr!("error.ssh_unsupported_because", detail = what)
}

fn lost(said: &str) -> String {
    match said.strip_prefix("the SSH connection was lost: ") {
        Some(detail) => tr!("error.ssh_lost_because", detail = detail),
        None => tr!("error.ssh_lost"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n;

    fn error(kind: ErrorKind, message: &str) -> ErrorInfo {
        ErrorInfo {
            kind,
            message: message.to_string(),
            database: None,
            identity: None,
        }
    }

    /// The Core's sentences, each with what must survive the translation.
    #[test]
    fn what_the_core_named_is_kept_in_both_languages() {
        let cases = [
            (
                ErrorKind::SshUnreachable,
                "SSH: the SSH server bastion:22 could not be reached: connection refused",
                ["bastion:22", "connection refused"],
            ),
            (
                ErrorKind::SshTargetUnreachable,
                "SSH: the SSH server could not reach db.internal:5432",
                ["SSH", "db.internal:5432"],
            ),
            (
                ErrorKind::SshUnsupported,
                "SSH: not supported: `ProxyJump` in the SSH configuration",
                ["SSH", "ProxyJump"],
            ),
            (
                ErrorKind::SshUnsupported,
                "`ProxyJump` in the SSH config is not supported",
                ["SSH", "ProxyJump"],
            ),
            (
                ErrorKind::SshUnsupported,
                "SSH: not supported: the server name \"a b\"",
                ["SSH", "a b"],
            ),
            (
                ErrorKind::SshUnsupported,
                "SSH: not supported: the path \"%h/key\" in the SSH configuration",
                ["SSH", "%h/key"],
            ),
            (
                ErrorKind::SshUnsupported,
                "SSH: Verified MySQL cannot go through SSH here",
                ["SSH", "Verified MySQL"],
            ),
            (
                ErrorKind::SshLost,
                "SSH: the SSH connection was lost: keepalive timeout",
                ["SSH", "keepalive timeout"],
            ),
        ];
        for locale in [i18n::ENGLISH, i18n::PORTUGUESE] {
            i18n::set_locale(locale);
            for (kind, message, kept) in cases.clone() {
                let shown = error_message(&error(kind, message)).expect("an SSH error");

                for detail in kept {
                    assert!(shown.contains(detail), "{locale}: {shown}");
                }
            }
        }
        i18n::set_locale(i18n::ENGLISH);
    }

    #[test]
    fn each_refused_login_is_translated() {
        i18n::set_locale(i18n::PORTUGUESE);
        let problems = [
            "no SSH agent and no key file was found",
            "there is no key to try in the key files, and the agent holds none",
            "the keys were not accepted",
            "the password was not accepted",
            "the server does not accept this way of logging in",
            "the passphrase does not open the key",
        ];
        for problem in problems {
            let message = format!("SSH: the SSH server did not accept the login: {problem}");

            let shown = error_message(&error(ErrorKind::SshLoginRefused, &message));

            let shown = shown.expect("an SSH error");
            assert!(!shown.contains(problem), "{shown}");
            assert!(shown.contains("SSH"), "{shown}");
        }
        i18n::set_locale(i18n::ENGLISH);
    }

    #[test]
    fn the_key_file_of_a_passphrase_is_read_from_the_message() {
        let message = "SSH: a secret is needed: the passphrase of /home/ana/.ssh/work";

        assert_eq!(passphrase_file(message), Some("/home/ana/.ssh/work"));
        assert_eq!(passphrase_file("the SSH password is required"), None);
    }
}
