//! Answering what a connect asked: a secret, or an SSH server's key (docs/PROJECT.md 28.3,
//! 28.4). Every answer carries on with what the user wanted.

use dbased_commands::{Command, ConnectionId, HostKey, PasswordSource, PasswordUpdate, RequestId};
use secrecy::SecretString;

use super::UiState;
use crate::state::{
    connection_flow::{Pending, Resume},
    ssh_flow::{HostKeyQuestion, PasswordPrompt, Retest, Secret, Target, Typed},
};

impl UiState {
    /// Connects with what was typed; `save` also stores it. For a test, hands it to the
    /// dialog instead, which saves it with the connection.
    pub fn submit_secret(
        &mut self,
        prompt: PasswordPrompt,
        secret: SecretString,
        save: bool,
    ) -> Vec<Command> {
        let mut typed = prompt.typed;
        match prompt.secret {
            Secret::Database => typed.password = Some(secret.clone()),
            Secret::Ssh => typed.ssh = Some(secret.clone()),
        }
        let (connection, resume) = match prompt.target {
            Target::Connect { connection, resume } => (connection, resume),
            Target::Test(_) => {
                self.flow.questions.retest = Some(Retest::WithSecret { typed, save });
                return Vec::new();
            }
        };
        let Some(settings) = self
            .connections
            .get(connection)
            .map(|summary| summary.settings.clone())
        else {
            return Vec::new();
        };
        let mut commands = self.reconnect(connection, resume, typed);
        if save {
            let (password, ssh_secret) = match prompt.secret {
                Secret::Database => (PasswordUpdate::Save(secret), PasswordUpdate::Keep),
                Secret::Ssh => (PasswordUpdate::Keep, PasswordUpdate::Save(secret)),
            };
            let request = self.ids.request();
            self.flow.track(request, Pending::SilentSave);
            commands.push(Command::SaveConnection {
                request,
                id: Some(connection),
                settings,
                password,
                ssh_secret,
                folder: None,
            });
        }
        commands
    }

    /// A connect with what was typed so far; the rest is read from the keychain.
    pub(super) fn reconnect(
        &mut self,
        connection: ConnectionId,
        resume: Option<Resume>,
        typed: Typed,
    ) -> Vec<Command> {
        if self.connections.get(connection).is_none() {
            return Vec::new();
        }
        let source = |secret: &Option<SecretString>| match secret {
            Some(secret) => PasswordSource::Typed(secret.clone()),
            None => PasswordSource::Saved,
        };
        let request = self.ids.request();
        let (password, ssh_secret) = (source(&typed.password), source(&typed.ssh));
        self.flow
            .track(request, Pending::Connect { connection, resume });
        self.flow.track_typed(request, typed);
        vec![Command::Connect {
            request,
            id: connection,
            password,
            ssh_secret,
        }]
    }

    /// The user gave up on a question, so what waited for it does not happen.
    pub fn cancel_question(&mut self) {
        self.explorer.end_reveal();
    }

    /// The user read the fingerprint and accepted it.
    pub fn trust_host_key(&mut self, question: HostKeyQuestion) -> Vec<Command> {
        // @NOTE: asked again here: a key that may not be trusted never is, whoever calls.
        if !question.may_trust {
            return Vec::new();
        }
        self.answer_host_key(question, |request, key| Command::TrustHostKey {
            request,
            key,
        })
    }

    /// Removes the old key, only where the Core says it can; the next try asks about the new
    /// one.
    pub fn forget_host_key(&mut self, question: HostKeyQuestion) -> Vec<Command> {
        let forgettable = question.known.as_ref().is_some_and(|key| key.forgettable);
        if !forgettable {
            return Vec::new();
        }
        self.answer_host_key(question, |request, key| Command::ForgetHostKey {
            request,
            key,
        })
    }

    // @NOTE: the command carries the key that was shown, never one read again.
    fn answer_host_key(
        &mut self,
        question: HostKeyQuestion,
        command: impl FnOnce(RequestId, HostKey) -> Command,
    ) -> Vec<Command> {
        let request = self.ids.request();
        let pending = Pending::HostKey {
            target: question.target,
            typed: question.typed,
        };
        self.flow.track(request, pending);
        vec![command(request, question.presented)]
    }
}

#[cfg(test)]
impl UiState {
    /// What the prompt on screen would send, for the tests that have no screen.
    pub fn submit_password(&mut self, password: SecretString, save: bool) -> Vec<Command> {
        let prompt = self.flow.questions.password_prompt.take();
        prompt.map_or_else(Vec::new, |prompt| {
            self.submit_secret(prompt, password, save)
        })
    }

    pub fn cancel_password(&mut self) {
        self.flow.questions.password_prompt = None;
        self.cancel_question();
    }
}
