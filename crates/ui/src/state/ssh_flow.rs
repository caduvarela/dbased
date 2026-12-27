//! What connecting may have to ask before it can carry on (docs/PROJECT.md 28.4, 28.8): a
//! secret, or whether an SSH server's key is to be trusted. Free of GPUI.

use dbased_commands::{ConnectionId, ErrorInfo, ErrorKind, HostKey, IdentityProblem, KnownKey};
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
    /// What the Core said, which names the key file of a passphrase.
    pub detail: String,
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

/// Whether the error is answered by asking the user, rather than only told.
pub fn asks(error: &ErrorInfo) -> bool {
    matches!(
        error.kind,
        ErrorKind::PasswordRequired | ErrorKind::SshSecretRequired
    ) || host_key_problem(error).is_some()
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
    pub fn ask(&mut self, error: &ErrorInfo, target: Target, typed: Typed) -> bool {
        let secret = match error.kind {
            ErrorKind::PasswordRequired => Some(Secret::Database),
            ErrorKind::SshSecretRequired => Some(Secret::Ssh),
            _ => None,
        };
        if let Some(secret) = secret {
            self.password_prompt = Some(PasswordPrompt {
                target,
                secret,
                typed,
                detail: error.message.clone(),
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
