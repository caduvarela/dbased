//! The dispatcher's side of SSH tunnels (docs/PROJECT.md 28.4 and 28.6): the user's answer
//! about a server's key, and what happens when a tunnel drops.

use dbased_commands::{ConnectionId, Event, HostKey, RequestId};

use super::{Completion, Dispatcher, TaskRole, blocking};
use crate::service::error_info::error_info;
use crate::{CoreError, Driver, ssh};

impl Dispatcher {
    pub(super) async fn trust_host_key(&mut self, request: RequestId, key: HostKey) {
        let file = self.store.known_hosts_path();
        let key = saved_form(key);
        let written = blocking(move || Ok(ssh::trust_host_key(&file, &key)?)).await;
        self.answer_host_key(request, written).await;
    }

    pub(super) async fn forget_host_key(&mut self, request: RequestId, key: HostKey) {
        let file = self.store.known_hosts_path();
        let key = saved_form(key);
        let written = blocking(move || Ok(ssh::forget_host_key(&file, &key)?)).await;
        self.answer_host_key(request, written).await;
    }

    async fn answer_host_key(&self, request: RequestId, outcome: Result<(), CoreError>) {
        match outcome {
            Ok(()) => self.emit(Event::RequestCompleted { request }).await,
            Err(error) => self.fail(request, &error).await,
        }
    }

    /// Waits for the driver's tunnel to end, so that the loss is said when it is noticed.
    pub(super) fn watch_loss(&mut self, id: ConnectionId, driver: &dyn Driver) {
        let Some(loss) = driver.loss() else {
            return;
        };
        let stopping = self.stopping.clone();
        self.spawn_task(TaskRole::Service, async move {
            tokio::select! {
                () = loss => Completion::Lost { id },
                () = stopping.cancelled() => Completion::Done,
            }
        });
    }

    /// Before each command, so that none is served by a driver that leads nowhere.
    pub(super) async fn drop_lost_connections(&mut self) {
        let lost: Vec<ConnectionId> = self
            .connections
            .iter()
            .filter(|(_, entry)| entry.driver.as_ref().and_then(|d| d.lost()).is_some())
            .map(|(id, _)| *id)
            .collect();
        for id in lost {
            self.drop_lost_connection(id).await;
        }
    }

    /// Closes a connection whose tunnel is gone and says so once. Nothing is cancelled: what
    /// was running fails by itself, as with any lost connection (Part 27). A driver that was
    /// closed or replaced since is left alone.
    pub(super) async fn drop_lost_connection(&mut self, id: ConnectionId) {
        let entry = self.connections.get(&id);
        let driver = entry.and_then(|entry| entry.driver.as_ref());
        let Some(error) = driver.and_then(|driver| driver.lost()) else {
            return;
        };
        self.release_lost_connection(id).await;
        let error = error_info(&error);
        self.emit(Event::Error { error }).await;
    }
}

fn saved_form(key: HostKey) -> ssh::HostKey {
    ssh::HostKey {
        host: key.host,
        port: key.port,
        openssh: key.openssh,
        fingerprint: key.fingerprint,
    }
}
