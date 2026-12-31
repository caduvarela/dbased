//! Exporting and importing connections (docs/PROJECT.md 33.3).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use dbased_commands::{ConnectionId, Event, FolderId, ImportAction, ImportPlanId, RequestId};

use super::connections::SavedState;
use super::{Completion, Dispatcher, TaskRole, blocking, terminal_event};
use crate::CoreError;
use crate::service::SecretStore;
use crate::service::error_info::error_info;
use crate::service::store::{Import, ImportOrder, SecretsToForget, StoredConnection, Written};

impl Dispatcher {
    pub(super) fn export_connections(
        &mut self,
        request: RequestId,
        path: PathBuf,
        folders: Vec<FolderId>,
        connections: Vec<ConnectionId>,
    ) {
        let store = Arc::clone(&self.store);
        let events = self.events.clone();
        let task = async move {
            let outcome =
                blocking(move || store.export_connections(&path, &folders, &connections)).await;
            events.send(terminal_event(request, outcome)).await.ok();
            Completion::Done
        };
        self.spawn_task(TaskRole::Request(request), task);
    }

    pub(super) fn read_connections_file(&mut self, request: RequestId, path: PathBuf) {
        let store = Arc::clone(&self.store);
        let events = self.events.clone();
        let task = async move {
            let event = match blocking(move || store.plan_import(&path)).await {
                Ok(plan) => Event::ConnectionsFileRead {
                    request,
                    plan: Box::new(plan),
                },
                Err(error) => Event::RequestFailed {
                    request,
                    error: error_info(&error),
                },
            };
            events.send(event).await.ok();
            Completion::Done
        };
        self.spawn_task(TaskRole::Request(request), task);
    }

    pub(super) async fn import_connections(
        &mut self,
        request: RequestId,
        path: PathBuf,
        plan: ImportPlanId,
        actions: Vec<ImportAction>,
    ) {
        let store = Arc::clone(&self.store);
        let secrets = Arc::clone(&self.secrets);
        let highest_known_id = self.connections.keys().next_back().map_or(0, |id| id.0);
        let imported = blocking(move || {
            let order = ImportOrder {
                path: &path,
                plan,
                actions: &actions,
                highest_known_id,
            };
            store.import_connections(&order, |forgotten| forget(secrets.as_ref(), forgotten))
        })
        .await;
        match imported {
            Ok(Import::Stale(plan)) => {
                self.emit(Event::ConnectionsFileRead { request, plan })
                    .await;
            }
            Ok(Import::Written(written)) => {
                let counts = written.counts;
                self.take_imported(written).await;
                self.emit_connections_changed().await;
                self.emit(Event::ConnectionsImported { request, counts })
                    .await;
            }
            Err(error) => self.fail(request, &error).await,
        }
    }

    async fn take_imported(&mut self, written: Written) {
        let saved: HashMap<ConnectionId, &StoredConnection> = written
            .snapshot
            .connections
            .iter()
            .map(|connection| (connection.id, connection))
            .collect();
        for id in written.added.iter().chain(&written.replaced) {
            let Some(connection) = saved.get(id) else {
                continue;
            };
            let saved = SavedState {
                settings: connection.settings.clone(),
                password_saved: connection.password_saved,
                ssh_secret_saved: connection.ssh_secret_saved,
                secrets_changed: written.forgotten.contains(id),
            };
            self.take_saved(*id, saved).await;
        }
        self.adopt(&written.snapshot);
    }
}

/// Tries every one, so that a failure leaves as few behind as it can, and reports the first.
fn forget(secrets: &dyn SecretStore, forgotten: &[SecretsToForget]) -> Result<(), CoreError> {
    let mut outcome = Ok(());
    for connection in forgotten {
        if connection.password {
            outcome = outcome.and(secrets.delete(connection.id));
        }
        if connection.ssh {
            outcome = outcome.and(secrets.delete_ssh(connection.id));
        }
    }
    outcome
}
