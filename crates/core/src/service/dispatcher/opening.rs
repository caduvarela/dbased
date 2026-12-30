//! What a connect or a test needs before the connector is called: the two secrets, asked of
//! the keychain only when the connection says it saved them (docs/PROJECT.md 5.1 and 28.8).

use std::sync::Arc;
use std::time::Duration;

use async_channel::Sender;
use dbased_commands::{
    ConnectionId, ConnectionSettings, Endpoint, Event, LimitKey, PasswordSource, SshLogin,
};
use secrecy::SecretString;

use super::connections::check_file;
use super::{Dispatcher, blocking};

use crate::service::error_info::error_info;
use crate::service::{ConnectOptions, DriverConnector, SecretStore, ServerCare};
use crate::{CoreError, Driver};

/// The secrets a connection was opened with. Kept for a tunnelled one, to reconnect after a
/// drop without asking again.
#[derive(Clone, Default)]
pub(super) struct Secrets {
    pub(super) password: Option<SecretString>,
    pub(super) ssh: Option<SecretString>,
}

/// Where each secret is to come from.
pub(super) struct Sources {
    pub(super) password: PasswordSource,
    pub(super) ssh: PasswordSource,
}

impl Sources {
    /// The saved ones, as a run on a closed connection asks.
    pub(super) fn saved() -> Self {
        Self {
            password: PasswordSource::Saved,
            ssh: PasswordSource::Saved,
        }
    }

    /// What was kept stands in for "saved": it is what worked last.
    pub(super) fn or_kept(self, kept: Option<&Secrets>) -> Self {
        let Some(kept) = kept else {
            return self;
        };
        Self {
            password: or_kept(self.password, kept.password.as_ref()),
            ssh: or_kept(self.ssh, kept.ssh.as_ref()),
        }
    }
}

fn or_kept(source: PasswordSource, kept: Option<&SecretString>) -> PasswordSource {
    match (source, kept) {
        (PasswordSource::Saved, Some(kept)) => PasswordSource::Typed(kept.clone()),
        (source, _) => source,
    }
}

/// Which keychain entries may be read: a leftover one under the same id may belong to another
/// server.
#[derive(Clone, Copy, Default)]
pub(super) struct SavedSecrets {
    pub(super) password: Option<ConnectionId>,
    pub(super) ssh: Option<ConnectionId>,
}

/// One connect or test, ready to run off the dispatcher.
pub(super) struct Opening {
    secrets: Arc<dyn SecretStore>,
    connector: Arc<dyn DriverConnector>,
    events: Sender<Event>,
    options: ConnectOptions,
    saved: SavedSecrets,
    settings: ConnectionSettings,
}

impl Opening {
    pub(super) async fn open(
        self,
        sources: Sources,
    ) -> Result<(Arc<dyn Driver>, Secrets), CoreError> {
        if let Endpoint::File(file) = &self.settings.endpoint {
            check_file(file)?;
        }
        let mut used = Secrets::default();
        if self.settings.needs_password() {
            used.password = self.password(sources.password).await?;
        }
        if ssh_login(&self.settings).is_some() {
            used.ssh = self.ssh_secret(sources.ssh).await;
        }
        let mut options = self.options;
        options.ssh_secret = used.ssh.clone();
        let connector = self.connector;
        let driver = connector
            .connect(&self.settings, used.password.clone(), options)
            .await?;
        Ok((driver, used))
    }

    async fn password(&self, source: PasswordSource) -> Result<Option<SecretString>, CoreError> {
        match source {
            PasswordSource::Typed(password) => Ok(Some(password)),
            PasswordSource::None => Ok(None),
            PasswordSource::Saved => {
                let id = self.saved.password.ok_or(CoreError::PasswordRequired)?;
                let secrets = self.secrets.clone();
                let read = self.read(move || secrets.get(id)).await;
                read.map(Some).ok_or(CoreError::PasswordRequired)
            }
        }
    }

    // @NOTE: none is not an error here: most keys have no passphrase, and the tunnel says when
    // it needs one.
    async fn ssh_secret(&self, source: PasswordSource) -> Option<SecretString> {
        match source {
            PasswordSource::Typed(secret) => Some(secret),
            PasswordSource::None => None,
            PasswordSource::Saved => {
                let id = self.saved.ssh?;
                let secrets = self.secrets.clone();
                self.read(move || secrets.get_ssh(id)).await
            }
        }
    }

    // @NOTE: a locked or missing keychain must not stop the user from typing the secret; the
    // notice says why they are asked.
    async fn read(
        &self,
        work: impl FnOnce() -> Result<Option<SecretString>, CoreError> + Send + 'static,
    ) -> Option<SecretString> {
        let read = blocking(work).await;
        if let Err(error) = &read {
            let error = error_info(error);
            self.events.send(Event::Error { error }).await.ok();
        }
        read.ok().flatten()
    }
}

impl Dispatcher {
    pub(super) fn opening(&self, settings: ConnectionSettings, saved: SavedSecrets) -> Opening {
        let seconds = self.limits.get(LimitKey::SshKeepaliveSeconds);
        let keepalive = (seconds > 0).then(|| Duration::from_secs(seconds));
        let options = ConnectOptions {
            timeout: self.limits.connect_timeout(),
            ssh_secret: None,
            keepalive,
            known_hosts: self.store.known_hosts_path(),
            server: ServerCare {
                idle: self.limits.idle_time(),
                keepalive: self.limits.server_keepalive(),
            },
        };
        Opening {
            secrets: self.secrets.clone(),
            connector: self.connector.clone(),
            events: self.events.clone(),
            options,
            saved,
            settings,
        }
    }

    /// The saved entries a test or connect of `settings` may read for the connection `id`.
    pub(super) fn saved_secrets_of(
        &self,
        id: Option<ConnectionId>,
        settings: &ConnectionSettings,
    ) -> SavedSecrets {
        let Some((id, entry)) = id.and_then(|id| Some((id, self.connections.get(&id)?))) else {
            return SavedSecrets::default();
        };
        let same_login = ssh_login(&entry.settings) == ssh_login(settings);
        SavedSecrets {
            password: entry.password_saved.then_some(id),
            ssh: (entry.ssh_secret_saved && same_login).then_some(id),
        }
    }
}

// @NOTE: a secret belongs to one login; without a tunnel there is none.
pub(super) fn ssh_login(settings: &ConnectionSettings) -> Option<&SshLogin> {
    match &settings.endpoint {
        Endpoint::Server(server) => server.ssh.as_ref().map(|ssh| &ssh.login),
        Endpoint::File(_) => None,
    }
}
