//! Saving and deleting stored connections (docs/PROJECT.md 11.1), and the checks a save needs.

use dbased_commands::{
    ConnectionId, ConnectionSettings, Endpoint, Environment, Event, FileEndpoint, FolderId,
    PasswordUpdate, RequestId, SavedConnection, SshLogin,
};

use super::{ConnectionEntry, Dispatcher, blocking};
use crate::CoreError;
use crate::error::SSH_NOT_YET;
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
        // @NOTE: refused rather than dropped, so nobody believes it is in the keychain.
        if matches!(ssh_secret, PasswordUpdate::Save(_)) {
            return Err(CoreError::SshUnsupported(SSH_NOT_YET));
        }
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
        let ssh_secret_saved = existing.is_some_and(|entry| {
            entry.ssh_secret_saved
                && ssh_login(&entry.settings) == ssh_login(&settings)
                && !matches!(ssh_secret, PasswordUpdate::Forget)
        });
        let change = ConnectionChange {
            id,
            settings: settings.clone(),
            password_saved,
            ssh_secret_saved,
            folder,
            highest_known_id: self.connections.keys().next_back().map_or(0, |id| id.0),
        };
        let (id, snapshot) = self.write_connection(change, password).await?;

        let renamed = self
            .connections
            .get(&id)
            .filter(|entry| entry.settings.name != settings.name)
            .map(|entry| entry.settings.name.clone());
        if let Some(old) = renamed {
            self.rename_in_history(id, old, settings.name.clone());
        }
        let repointed = self
            .connections
            .get(&id)
            .is_some_and(|entry| !entry.settings.same_target(&settings));
        let reopen = self
            .connections
            .get(&id)
            .is_some_and(|entry| !entry.settings.same_connection(&settings));
        match self.connections.get_mut(&id) {
            Some(entry) => {
                entry.settings = settings;
                entry.password_saved = password_saved;
                entry.ssh_secret_saved = ssh_secret_saved;
            }
            None => {
                self.connections
                    .insert(id, ConnectionEntry::new(settings, password_saved));
            }
        }
        self.adopt(&snapshot);
        // @NOTE: the open driver still leads to the old target, or in the old way, such as in
        // plaintext; nothing may keep reading or writing through it.
        if reopen {
            self.close_connection(id, None).await;
        }
        if repointed {
            self.invalidate_browses_of(id).await;
        }
        self.emit_connections_changed().await;
        Ok(id)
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
        password: PasswordUpdate,
    ) -> Result<(ConnectionId, Snapshot), CoreError> {
        let is_new = change.id.is_none();
        let saves_secret = matches!(password, PasswordUpdate::Save(_));
        let store = self.store.clone();
        let secrets = self.secrets.clone();
        let (saved, allocated) = blocking(move || {
            let mut allocated = None;
            let saved = store.save_connection(&change, |id| {
                allocated = Some(id);
                apply_password_update(secrets.as_ref(), id, &password)
            });
            Ok((saved, allocated))
        })
        .await?;
        if saved.is_err()
            && is_new
            && saves_secret
            && let Some(id) = allocated
        {
            self.delete_secret(id).await.ok();
        }
        saved
    }

    pub(super) async fn delete_secret(&self, id: ConnectionId) -> Result<(), CoreError> {
        let secrets = self.secrets.clone();
        blocking(move || secrets.delete(id)).await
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
        let ConnectionEntry {
            driver,
            waiting_executes: waiting,
            joined_connects: joined,
            waiting_children: children,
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
        for request in joined {
            self.fail(request, &CoreError::UnknownConnection).await;
        }
        self.fail_children(children, &error_info(&CoreError::UnknownConnection))
            .await;
        let mut closing_tabs = self.cancel_exports_of(id);
        closing_tabs.extend(self.close_tabs_of(id));
        closing_tabs.extend(self.apply_waiters_of(id));
        self.close_browses_of(id).await;
        let secret_result = if has_secret_slot {
            self.delete_secret(id).await
        } else {
            Ok(())
        };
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

fn apply_password_update(
    secrets: &dyn SecretStore,
    id: ConnectionId,
    update: &PasswordUpdate,
) -> Result<(), CoreError> {
    match update {
        PasswordUpdate::Keep => Ok(()),
        PasswordUpdate::Save(password) => secrets.set(id, password),
        PasswordUpdate::Forget => secrets.delete(id),
    }
}

// @NOTE: a secret belongs to one login; without a tunnel there is none.
fn ssh_login(settings: &ConnectionSettings) -> Option<&SshLogin> {
    match &settings.endpoint {
        Endpoint::Server(server) => server.ssh.as_ref().map(|ssh| &ssh.login),
        Endpoint::File(_) => None,
    }
}

fn validate_settings(settings: &ConnectionSettings) -> Result<(), CoreError> {
    if settings.name.trim().is_empty() {
        return Err(CoreError::Configuration(
            "the connection needs a name".into(),
        ));
    }
    match &settings.endpoint {
        Endpoint::Server(server) if server.host.trim().is_empty() => Err(CoreError::Configuration(
            "the connection needs a host".into(),
        )),
        Endpoint::Server(_) => Ok(()),
        Endpoint::File(file) => check_file(file),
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
            "a database file has no password to save".into(),
        ));
    }
    if previously_saved {
        Ok(PasswordUpdate::Forget)
    } else {
        Ok(PasswordUpdate::Keep)
    }
}
