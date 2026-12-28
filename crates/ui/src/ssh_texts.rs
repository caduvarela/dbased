//! What went wrong on the way through an SSH server (docs/PROJECT.md 28.7): the server, the
//! login, the forwarding and the database are told apart, and whatever the Core named is kept
//! in both languages.

use dbased_commands::{ErrorInfo, ErrorKind, NetworkCause, SshLoginProblem, SshRefusal};

const CORE_PREFIX: &str = "SSH: ";

/// `None` when the error is not about SSH.
pub fn error_message(error: &ErrorInfo) -> Option<String> {
    Some(match &error.kind {
        ErrorKind::SshUnreachable { server, cause } => {
            let detail = network_cause(cause);
            tr!("error.ssh_unreachable_at", server = server, detail = detail)
        }
        ErrorKind::SshHostKeyUnknown => tr!("error.ssh_host_key_unknown"),
        ErrorKind::SshHostKeyChanged => tr!("error.ssh_host_key_changed"),
        ErrorKind::SshHostKeyRevoked => tr!("error.ssh_host_key_revoked"),
        ErrorKind::SshSecretRequired(_) => tr!("error.ssh_secret_required"),
        ErrorKind::SshLoginRefused(problem) => {
            let problem = login_problem(problem);
            tr!("error.ssh_login_refused_because", problem = problem)
        }
        ErrorKind::SshForwardingRefused => tr!("error.ssh_forwarding_refused"),
        ErrorKind::SshTargetUnreachable { target } => {
            tr!("error.ssh_target_unreachable_at", target = target)
        }
        ErrorKind::SshUnsupported(what) => unsupported(what),
        ErrorKind::SshLost(cause) => {
            let detail = network_cause(cause);
            tr!("error.ssh_lost_because", detail = detail)
        }
        // @NOTE: what has no kind of its own, such as a failed protocol, is shown as sent.
        _ => return None,
    })
}

/// The common causes in the user's language; the system's own words for the others.
pub fn network_cause(cause: &NetworkCause) -> String {
    match cause {
        NetworkCause::TimedOut => tr!("cause.timed_out"),
        NetworkCause::Refused => tr!("cause.refused"),
        NetworkCause::NameNotFound => tr!("cause.name_not_found"),
        NetworkCause::Unreachable => tr!("cause.unreachable"),
        NetworkCause::Closed => tr!("cause.closed"),
        NetworkCause::Other(said) => said.strip_prefix(CORE_PREFIX).unwrap_or(said).to_string(),
    }
}

fn login_problem(problem: &SshLoginProblem) -> String {
    match problem {
        SshLoginProblem::NoKeys => tr!("ssh.problem.no_keys"),
        SshLoginProblem::NoKeysWithAgent => tr!("ssh.problem.no_keys_with_agent"),
        SshLoginProblem::KeysRejected => tr!("ssh.problem.keys_rejected"),
        SshLoginProblem::PasswordRejected => tr!("ssh.problem.password_rejected"),
        SshLoginProblem::MethodNotAllowed => tr!("ssh.problem.method_not_allowed"),
        SshLoginProblem::WrongPassphrase(_) => tr!("ssh.problem.wrong_passphrase"),
    }
}

fn unsupported(what: &SshRefusal) -> String {
    match what {
        SshRefusal::Option(option) => tr!("error.ssh_unsupported_option", option = option),
        SshRefusal::SecondFactor => tr!("error.ssh_unsupported_second_factor"),
        SshRefusal::ServerName(name) => {
            let name = format!("{name:?}");
            tr!("error.ssh_unsupported_name", name = name)
        }
        SshRefusal::ConfigPath(path) => tr!("error.ssh_unsupported_path", path = path),
        SshRefusal::VerifiedMySql => tr!("error.ssh_unsupported_verified_mysql"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n;

    fn error(kind: ErrorKind) -> ErrorInfo {
        ErrorInfo {
            kind,
            message: "SSH: what the Core said".to_string(),
            database: None,
            identity: None,
        }
    }

    #[test]
    fn what_the_core_named_is_kept_in_both_languages() {
        let cases = [
            (
                ErrorKind::SshUnreachable {
                    server: "bastion:22".to_string(),
                    cause: NetworkCause::Other("odd failure".to_string()),
                },
                ["bastion:22", "odd failure"],
            ),
            (
                ErrorKind::SshTargetUnreachable {
                    target: "db.internal:5432".to_string(),
                },
                ["SSH", "db.internal:5432"],
            ),
            (
                ErrorKind::SshUnsupported(SshRefusal::Option("ProxyJump".to_string())),
                ["SSH", "ProxyJump"],
            ),
            (
                ErrorKind::SshUnsupported(SshRefusal::ServerName("a b".to_string())),
                ["SSH", "a b"],
            ),
            (
                ErrorKind::SshUnsupported(SshRefusal::ConfigPath("%h/key".to_string())),
                ["SSH", "%h/key"],
            ),
            (
                ErrorKind::SshUnsupported(SshRefusal::VerifiedMySql),
                ["SSH", "MySQL"],
            ),
        ];
        for locale in [i18n::ENGLISH, i18n::PORTUGUESE] {
            i18n::set_locale(locale);
            for (kind, kept) in cases.clone() {
                let shown = error_message(&error(kind)).expect("an SSH error");

                for detail in kept {
                    assert!(shown.contains(detail), "{locale}: {shown}");
                }
            }
        }
        i18n::set_locale(i18n::ENGLISH);
    }

    #[test]
    fn the_common_network_causes_are_said_in_portuguese() {
        i18n::set_locale(i18n::PORTUGUESE);
        let causes = [
            NetworkCause::TimedOut,
            NetworkCause::Refused,
            NetworkCause::NameNotFound,
            NetworkCause::Unreachable,
            NetworkCause::Closed,
        ];
        for cause in causes {
            let english = cause.to_string();

            let shown = error_message(&error(ErrorKind::SshLost(cause))).expect("an SSH error");

            assert!(!shown.contains(&english), "{shown}");
            assert!(!shown.contains("cause."), "{shown}");
        }
        i18n::set_locale(i18n::ENGLISH);
    }
}
