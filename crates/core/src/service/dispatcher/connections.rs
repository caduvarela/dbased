//! Saving and deleting stored connections (docs/PROJECT.md 11.1), and the checks a save needs.

use dbased_commands::CoreSentence;
use dbased_commands::{
    ConnectionId, ConnectionSettings, Endpoint, Environment, Event, FileEndpoint, FolderId,
    PasswordUpdate, RequestId, SavedConnection, SshLogin, SshTunnel,
};

use super::opening::ssh_login;
use super::{ConnectionEntry, Dispatcher, blocking};
use crate::CoreError;
use crate::service::SecretStore;
use crate::service::error_info::error_info;
use crate::service::history_task::HistoryJob;
use crate::service::store::{ConnectionChange, Snapshot};

impl Dispatcher {
    pub(super) async fn save_connection(
        &mut self,
        request: RequestId,
        id: Option<ConnectionId>,
        settings: ConnectionSettings,
        (password, ssh_secret): (PasswordUpdate, PasswordUpdate),
        folder: Option<FolderId>,
    ) {
        match self
            .try_save(id, settings, (password, ssh_secret), folder)
            .await
        {
            Ok(id) => self.emit(Event::ConnectionSaved { request, id }).await,
            Err(error) => self.fail(request, &error).await,
        }
    }

    async fn try_save(
        &mut self,
        id: Option<ConnectionId>,
        mut settings: ConnectionSettings,
        (password, ssh_secret): (PasswordUpdate, PasswordUpdate),
        folder: Option<FolderId>,
    ) -> Result<ConnectionId, CoreError> {
        validate_settings(&settings)?;
        let existing = match id {
            Some(id) => Some(
                self.connections
                    .get(&id)
                    .ok_or(CoreError::UnknownConnection)?,
            ),
            None => None,
        };
        // @NOTE: a name typed into the file by hand must not block saving anything else.
        if existing.is_none_or(|entry| entry.settings.environment != settings.environment) {
            settings.environment = settings
                .environment
                .map(Environment::checked)
                .transpose()
                .map_err(|problem| CoreError::Configuration(problem.to_owned()))?;
        }
        let previously_saved = existing.is_some_and(|entry| entry.password_saved);
        let password = effective_password_update(&settings, password, previously_saved)?;
        let password_saved = match &password {
            PasswordUpdate::Keep => previously_saved,
            PasswordUpdate::Save(_) => true,
            PasswordUpdate::Forget => false,
        };
        let ssh_previously_saved = existing.is_some_and(|entry| entry.ssh_secret_saved);
        let same_login =
            existing.is_some_and(|entry| ssh_login(&entry.settings) == ssh_login(&settings));
        let ssh_secret =
            effective_ssh_update(&settings, ssh_secret, ssh_previously_saved, same_login)?;
        let ssh_secret_saved = match &ssh_secret {
            PasswordUpdate::Keep => ssh_previously_saved,
            PasswordUpdate::Save(_) => true,
            PasswordUpdate::Forget => false,
        };
        let secrets_changed = !matches!(password, PasswordUpdate::Keep)
            || !matches!(ssh_secret, PasswordUpdate::Keep);
        let change = ConnectionChange {
            id,
            settings: settings.clone(),
            password_saved,
            ssh_secret_saved,
            folder,
            highest_known_id: self.connections.keys().next_back().map_or(0, |id| id.0),
        };
        let updates = SecretUpdates {
            password,
            ssh: ssh_secret,
        };
        let (id, snapshot) = self.write_connection(change, updates).await?;

        let saved = SavedState {
            settings,
            password_saved,
            ssh_secret_saved,
            secrets_changed,
        };
        self.take_saved(id, saved).await;
        self.adopt(&snapshot);
        self.emit_connections_changed().await;
        Ok(id)
    }

    /// Brings what is in memory and open in line with a connection the file now holds.
    /// The caller then adopts the order and folders of the file.
    pub(super) async fn take_saved(&mut self, id: ConnectionId, saved: SavedState) {
        let SavedState {
            settings,
            password_saved,
            ssh_secret_saved,
            secrets_changed,
        } = saved;
        let renamed = self
            .connections
            .get(&id)
            .filter(|entry| entry.settings.name != settings.name)
            .map(|entry| entry.settings.name.clone());
        if let Some(old) = renamed {
            self.rename_in_history(id, old, settings.name.clone());
        }
        // @NOTE: an open table also says whether it can be edited.
        let repointed = self.connections.get(&id).is_some_and(|entry| {
            !entry.settings.same_target(&settings) || entry.settings.read_only != settings.read_only
        });
        let reopen = self
            .connections
            .get(&id)
            .is_some_and(|entry| !entry.settings.same_connection(&settings));
        match self.connections.get_mut(&id) {
            Some(entry) => {
                // @NOTE: what was kept for a reconnect may no longer be what the user wants.
                if reopen || secrets_changed {
                    entry.kept = None;
                }
                entry.settings = settings;
                entry.password_saved = password_saved;
                entry.ssh_secret_saved = ssh_secret_saved;
            }
            None => {
                let mut entry = ConnectionEntry::new(settings, password_saved);
                entry.ssh_secret_saved = ssh_secret_saved;
                self.connections.insert(id, entry);
            }
        }
        // @NOTE: the open driver still leads to the old target, or in the old way, such as in
        // plaintext; nothing may keep reading or writing through it.
        if reopen {
            self.close_connection(id, None).await;
        }
        if repointed {
            self.invalidate_browses_of(id).await;
        }
    }

    fn rename_in_history(&self, id: ConnectionId, old: String, new: String) {
        let renamed = SavedConnection { id, name: old };
        if let Some(history) = &self.history {
            history.send(HistoryJob::Rename { renamed, new });
        }
    }

    // @NOTE: the secret is written before the file, so a failure there leaves the file untouched.
    async fn write_connection(
        &self,
        change: ConnectionChange,
        updates: SecretUpdates,
    ) -> Result<(ConnectionId, Snapshot), CoreError> {
        let is_new = change.id.is_none();
        let saves_secret = matches!(updates.password, PasswordUpdate::Save(_))
            || matches!(updates.ssh, PasswordUpdate::Save(_));
        let store = self.store.clone();
        let secrets = self.secrets.clone();
        let (saved, allocated) = blocking(move || {
            let mut allocated = None;
            let saved = store.save_connection(&change, |id| {
                allocated = Some(id);
                apply_secret_updates(secrets.as_ref(), id, &updates)
            });
            Ok((saved, allocated))
        })
        .await?;
        if saved.is_err()
            && is_new
            && saves_secret
            && let Some(id) = allocated
        {
            self.delete_secrets(id, true, true).await.ok();
        }
        saved
    }

    async fn delete_secrets(
        &self,
        id: ConnectionId,
        password: bool,
        ssh: bool,
    ) -> Result<(), CoreError> {
        let secrets = self.secrets.clone();
        blocking(move || {
            // @NOTE: a failure on one must not leave the other behind.
            let password = if password { secrets.delete(id) } else { Ok(()) };
            let ssh = if ssh { secrets.delete_ssh(id) } else { Ok(()) };
            password.and(ssh)
        })
        .await
    }

    pub(super) async fn delete_connection(&mut self, request: RequestId, id: ConnectionId) {
        let Some(entry) = self.connections.remove(&id) else {
            self.fail(request, &CoreError::UnknownConnection).await;
            return;
        };
        let store = self.store.clone();
        match blocking(move || store.delete_connection(id)).await {
            Ok(snapshot) => self.adopt(&snapshot),
            Err(error) => {
                self.connections.insert(id, entry);
                self.fail(request, &error).await;
                return;
            }
        }
        let has_secret_slot = entry.settings.needs_password();
        let has_ssh_secret = entry.ssh_secret_saved;
        let ConnectionEntry {
            driver,
            waiting_executes: waiting,
            joined_connects: joined,
            waiting_children: children,
            waiting_commands: commands,
            attempt,
            abandoning,
            ..
        } = entry;
        attempt.cancel();
        for request in abandoning {
            self.emit(Event::RequestCompleted { request }).await;
        }
        for pending in waiting {
            self.fail(pending.request, &CoreError::UnknownConnection)
                .await;
        }
        self.fail_commands(commands, &CoreError::UnknownConnection)
            .await;
        for request in joined {
            self.fail(request, &CoreError::UnknownConnection).await;
        }
        self.fail_children(children, &error_info(&CoreError::UnknownConnection))
            .await;
        let mut closing_tabs = self.cancel_exports_of(id);
        closing_tabs.extend(self.close_tabs_of(id));
        closing_tabs.extend(self.apply_waiters_of(id));
        self.close_browses_of(id).await;
        let secret_result = self
            .delete_secrets(id, has_secret_slot, has_ssh_secret)
            .await;
        self.emit_connections_changed().await;

        let close_reply = secret_result.is_ok().then_some(request);
        if driver.is_some() || !closing_tabs.is_empty() {
            self.spawn_close(driver, close_reply, closing_tabs);
        } else if secret_result.is_ok() {
            self.emit(Event::RequestCompleted { request }).await;
        }
        if let Err(error) = secret_result {
            self.fail(request, &error).await;
        }
    }
}

/// A connection as the file holds it after a change.
pub(super) struct SavedState {
    pub(super) settings: ConnectionSettings,
    pub(super) password_saved: bool,
    pub(super) ssh_secret_saved: bool,
    pub(super) secrets_changed: bool,
}

struct SecretUpdates {
    password: PasswordUpdate,
    ssh: PasswordUpdate,
}

fn apply_secret_updates(
    secrets: &dyn SecretStore,
    id: ConnectionId,
    updates: &SecretUpdates,
) -> Result<(), CoreError> {
    match &updates.password {
        PasswordUpdate::Keep => {}
        PasswordUpdate::Save(password) => secrets.set(id, password)?,
        PasswordUpdate::Forget => secrets.delete(id)?,
    }
    match &updates.ssh {
        PasswordUpdate::Keep => Ok(()),
        PasswordUpdate::Save(secret) => secrets.set_ssh(id, secret),
        PasswordUpdate::Forget => secrets.delete_ssh(id),
    }
}

/// A saved SSH secret belongs to one login: another one, or no tunnel, forgets it. Only what
/// was saved is deleted, so a locked keychain does not stop saving other connections.
fn effective_ssh_update(
    settings: &ConnectionSettings,
    requested: PasswordUpdate,
    previously_saved: bool,
    same_login: bool,
) -> Result<PasswordUpdate, CoreError> {
    let tunnelled = ssh_login(settings).is_some();
    let update = match requested {
        PasswordUpdate::Save(_) if !tunnelled => {
            return Err(CoreError::Configuration(
                CoreSentence::NoSshSecretToSave.english().into(),
            ));
        }
        PasswordUpdate::Save(secret) => PasswordUpdate::Save(secret),
        PasswordUpdate::Keep if tunnelled && same_login => PasswordUpdate::Keep,
        _ if previously_saved => PasswordUpdate::Forget,
        _ => PasswordUpdate::Keep,
    };
    Ok(update)
}

fn validate_settings(settings: &ConnectionSettings) -> Result<(), CoreError> {
    if settings.name.trim().is_empty() {
        return Err(CoreError::Configuration(
            CoreSentence::NeedsName.english().into(),
        ));
    }
    match &settings.endpoint {
        Endpoint::Server(server) if server.host.trim().is_empty() => Err(CoreError::Configuration(
            CoreSentence::NeedsHost.english().into(),
        )),
        Endpoint::Server(server) => server.ssh.as_ref().map_or(Ok(()), validate_tunnel),
        Endpoint::File(file) => check_file(file),
    }
}

// @NOTE: the file could not be loaded again with any of these (28.8).
fn validate_tunnel(tunnel: &SshTunnel) -> Result<(), CoreError> {
    let missing = |what: &str| Err(CoreError::Configuration(format!("SSH needs {what}")));
    if tunnel.host.trim().is_empty() {
        return missing("a server");
    }
    if tunnel.port == Some(0) {
        return missing("a port from 1 to 65535");
    }
    match &tunnel.login {
        SshLogin::KeyFile(file) if file.as_os_str().is_empty() => missing("a key file"),
        _ => Ok(()),
    }
}

pub(super) fn check_file(file: &FileEndpoint) -> Result<(), CoreError> {
    file.check_path()
        .map_err(|problem| CoreError::Configuration(problem.message().into()))
}

/// A file has no password: asking to save one can only be a UI bug, and the secret store is
/// touched only to drop what a former server endpoint left behind.
fn effective_password_update(
    settings: &ConnectionSettings,
    requested: PasswordUpdate,
    previously_saved: bool,
) -> Result<PasswordUpdate, CoreError> {
    if settings.needs_password() {
        return Ok(requested);
    }
    if matches!(requested, PasswordUpdate::Save(_)) {
        return Err(CoreError::Configuration(
            CoreSentence::NoFilePassword.english().into(),
        ));
    }
    if previously_saved {
        Ok(PasswordUpdate::Forget)
    } else {
        Ok(PasswordUpdate::Keep)
    }
}
