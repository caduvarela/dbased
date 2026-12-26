//! Saving and deleting stored connections (docs/PROJECT.md 11.1), and the checks a save needs.

use dbased_commands::{
    ConnectionId, ConnectionSettings, Endpoint, Event, FileEndpoint, PasswordUpdate, RequestId,
};

use super::{ConnectionEntry, Dispatcher, blocking};
use crate::CoreError;
use crate::service::error_info::error_info;
use crate::service::store::StoredConnection;

impl Dispatcher {
    pub(super) fn stored_connections(&self) -> Vec<StoredConnection> {
        self.connections
            .iter()
            .map(|(id, entry)| StoredConnection {
                id: *id,
                settings: entry.settings.clone(),
                password_saved: entry.password_saved,
            })
            .collect()
    }

    pub(super) async fn persist(
        &self,
        connections: Vec<StoredConnection>,
    ) -> Result<(), CoreError> {
        if let Some(reason) = &self.storage_blocked {
            return Err(CoreError::Storage(format!(
                "the config file could not be read at startup: {reason}"
            )));
        }
        let store = self.store.clone();
        blocking(move || store.save(&connections)).await
    }

    pub(super) async fn save_connection(
        &mut self,
        request: RequestId,
        id: Option<ConnectionId>,
        settings: ConnectionSettings,
        password: PasswordUpdate,
    ) {
        match self.try_save(id, settings, password).await {
            Ok(id) => self.emit(Event::ConnectionSaved { request, id }).await,
            Err(error) => self.fail(request, &error).await,
        }
    }

    async fn try_save(
        &mut self,
        id: Option<ConnectionId>,
        settings: ConnectionSettings,
        password: PasswordUpdate,
    ) -> Result<ConnectionId, CoreError> {
        validate_settings(&settings)?;
        let (id, is_new) = match id {
            Some(id) if self.connections.contains_key(&id) => (id, false),
            Some(_) => return Err(CoreError::UnknownConnection),
            None => (self.next_id(), true),
        };
        let previously_saved = self
            .connections
            .get(&id)
            .is_some_and(|entry| entry.password_saved);
        let password = effective_password_update(&settings, password, previously_saved)?;
        let password_saved = match &password {
            PasswordUpdate::Keep => previously_saved,
            PasswordUpdate::Save(_) => true,
            PasswordUpdate::Forget => false,
        };

        // @NOTE: the secret is written first so a failure here leaves the file untouched.
        self.apply_password_update(id, &password).await?;

        let mut stored = self.stored_connections();
        let record = StoredConnection {
            id,
            settings: settings.clone(),
            password_saved,
        };
        match stored.iter_mut().find(|existing| existing.id == id) {
            Some(existing) => *existing = record,
            None => stored.push(record),
        }
        if let Err(error) = self.persist(stored).await {
            if is_new && matches!(password, PasswordUpdate::Save(_)) {
                self.delete_secret(id).await.ok();
            }
            return Err(error);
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
            }
            None => {
                self.connections
                    .insert(id, ConnectionEntry::new(settings, password_saved));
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
        self.emit_connections_changed().await;
        Ok(id)
    }

    fn next_id(&self) -> ConnectionId {
        let highest = self.connections.keys().next_back().map_or(0, |id| id.0);
        ConnectionId(highest + 1)
    }

    async fn apply_password_update(
        &self,
        id: ConnectionId,
        update: &PasswordUpdate,
    ) -> Result<(), CoreError> {
        match update {
            PasswordUpdate::Keep => Ok(()),
            PasswordUpdate::Save(password) => {
                let secrets = self.secrets.clone();
                let password = password.clone();
                blocking(move || secrets.set(id, &password)).await
            }
            PasswordUpdate::Forget => self.delete_secret(id).await,
        }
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
        if let Err(error) = self.persist(self.stored_connections()).await {
            self.connections.insert(id, entry);
            self.fail(request, &error).await;
            return;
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
