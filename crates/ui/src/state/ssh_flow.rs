//! What connecting may have to ask before it can carry on (docs/PROJECT.md 28.4, 28.8): a
//! secret, or whether an SSH server's key is to be trusted. Free of GPUI.

use dbased_commands::{
    ConnectionId, ErrorInfo, ErrorKind, HostKey, IdentityProblem, KnownKey, SshLoginProblem,
    SshSecret,
};
use secrecy::{ExposeSecret as _, SecretString};

use super::connection_flow::Resume;

/// What a question is asked for, and so what carries on after the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Connect {
        connection: ConnectionId,
        resume: Option<Resume>,
    },
    /// "Test connection" of the open dialog.
    Test(Tested),
}

/// What a test was of, for the question to name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tested {
    pub name: String,
    /// The SSH login is a password, not a key with a passphrase.
    pub password_login: bool,
}

/// What the user typed for one connect, kept through the questions that follow it.
#[derive(Debug, Clone, Default)]
pub struct Typed {
    pub password: Option<SecretString>,
    pub ssh: Option<SecretString>,
}

impl PartialEq for Typed {
    fn eq(&self, other: &Self) -> bool {
        fn exposed(secret: &Option<SecretString>) -> Option<&str> {
            secret.as_ref().map(|secret| secret.expose_secret())
        }
        exposed(&self.password) == exposed(&other.password)
            && exposed(&self.ssh) == exposed(&other.ssh)
    }
}

impl Eq for Typed {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secret {
    Database,
    /// The password or the passphrase, as the connection's login says.
    Ssh,
}

/// The secret prompt (docs/PROJECT.md 5.1, 28.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordPrompt {
    pub target: Target,
    pub secret: Secret,
    pub typed: Typed,
    /// Shown under the explanation: the key file the passphrase is for, or what the server
    /// said of the password it refused.
    pub detail: Option<String>,
    /// The secret just used was not accepted.
    pub wrong: bool,
}

/// An SSH server's key that was not accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKeyQuestion {
    pub target: Target,
    pub typed: Typed,
    pub kind: ErrorKind,
    pub presented: HostKey,
    pub known: Option<KnownKey>,
    pub may_trust: bool,
}

/// What the dialog's test has to do after a question about it was answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Retest {
    Again,
    WithSecret { typed: Typed, save: bool },
}

/// The secrets a connection has saved, which a connect without a typed one sends.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Saved {
    pub password: bool,
    pub ssh: bool,
}

/// The secret `error` can be answered with. A refused one is asked for again only if one was
/// sent, so a connection that uses none is told the error and nothing more.
fn secret_to_ask(
    error: &ErrorInfo,
    target: &Target,
    typed: &Typed,
    saved: Saved,
) -> Option<Secret> {
    // @NOTE: a test has the dialog's own fields, and drops what it was given.
    let connecting = matches!(target, Target::Connect { .. });
    let sent_password = saved.password || typed.password.is_some();
    let sent_ssh = saved.ssh || typed.ssh.is_some();
    match &error.kind {
        ErrorKind::PasswordRequired => Some(Secret::Database),
        ErrorKind::SshSecretRequired(_) => Some(Secret::Ssh),
        ErrorKind::Authentication if connecting && sent_password => Some(Secret::Database),
        ErrorKind::SshLoginRefused(SshLoginProblem::PasswordRejected) if connecting => {
            sent_ssh.then_some(Secret::Ssh)
        }
        // @NOTE: a passphrase that opens nothing was sent by definition.
        ErrorKind::SshLoginRefused(SshLoginProblem::WrongPassphrase(_)) if connecting => {
            Some(Secret::Ssh)
        }
        _ => None,
    }
}

fn detail(error: &ErrorInfo) -> Option<String> {
    match &error.kind {
        ErrorKind::SshSecretRequired(SshSecret::Passphrase(file))
        | ErrorKind::SshLoginRefused(SshLoginProblem::WrongPassphrase(file)) => {
            Some(file.display().to_string())
        }
        // @NOTE: a server may refuse for another reason than the password, and says which.
        ErrorKind::Authentication => {
            let prefix = "authentication failed: ";
            let said = error.message.strip_prefix(prefix).unwrap_or(&error.message);
            Some(said.to_string())
        }
        _ => None,
    }
}

fn host_key_problem(error: &ErrorInfo) -> Option<(&HostKey, &Option<KnownKey>, bool)> {
    match error.identity.as_deref() {
        Some(IdentityProblem::HostKey {
            presented,
            known,
            may_trust,
        }) => Some((presented, known, *may_trust)),
        _ => None,
    }
}

/// The questions waiting to be shown; the view takes each one when it opens its dialog.
#[derive(Debug, Default)]
pub struct Questions {
    pub password_prompt: Option<PasswordPrompt>,
    pub host_key: Option<HostKeyQuestion>,
    pub retest: Option<Retest>,
}

impl Questions {
    /// Asks what `error` needs; false when it needs nothing from the user.
    pub fn ask(&mut self, error: &ErrorInfo, target: Target, typed: Typed, saved: Saved) -> bool {
        if let Some(secret) = secret_to_ask(error, &target, &typed, saved) {
            let wrong = matches!(
                error.kind,
                ErrorKind::Authentication | ErrorKind::SshLoginRefused(_)
            );
            self.password_prompt = Some(PasswordPrompt {
                target,
                secret,
                typed,
                detail: detail(error),
                wrong,
            });
            return true;
        }
        let Some((presented, known, may_trust)) = host_key_problem(error) else {
            return false;
        };
        self.host_key = Some(HostKeyQuestion {
            target,
            typed,
            kind: error.kind.clone(),
            presented: presented.clone(),
            known: known.clone(),
            may_trust,
        });
        true
    }

    /// Whether a question waits to be shown.
    pub fn is_asking(&self) -> bool {
        self.password_prompt.is_some() || self.host_key.is_some()
    }

    /// Drops what was asked for a connection dialog that is gone.
    pub fn forget_test(&mut self) {
        self.retest = None;
        let for_test = |target: &Target| matches!(target, Target::Test(_));
        if self
            .password_prompt
            .as_ref()
            .is_some_and(|prompt| for_test(&prompt.target))
        {
            self.password_prompt = None;
        }
        if self
            .host_key
            .as_ref()
            .is_some_and(|question| for_test(&question.target))
        {
            self.host_key = None;
        }
    }
}
