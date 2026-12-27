//! Folders, the order of connections and settings: each is one change of the config file.

use std::sync::Arc;

use dbased_commands::{Event, RequestId, SettingValue, SettingsTable};

use super::{Dispatcher, blocking, terminal_event};
use crate::CoreError;
use crate::service::store::{ConnectionStore, Snapshot};

impl Dispatcher {
    /// Takes the folders and the order of the file. A connection another instance added shows
    /// at the next start; one it removed stays, last, until then.
    pub(super) fn adopt(&mut self, snapshot: &Snapshot) {
        self.folders.clone_from(&snapshot.folders);
        self.order = snapshot.connections.iter().map(|known| known.id).collect();
        for entry in self.connections.values_mut() {
            entry.folder = None;
        }
        for known in &snapshot.connections {
            if let Some(entry) = self.connections.get_mut(&known.id) {
                entry.folder = known.folder;
                entry.has_tunnel = known.has_tunnel;
            }
        }
    }

    /// Nothing changes in memory unless the file was written.
    pub(super) async fn arrange(
        &mut self,
        request: RequestId,
        change: impl FnOnce(&ConnectionStore) -> Result<Snapshot, CoreError> + Send + 'static,
    ) {
        let store = Arc::clone(&self.store);
        match blocking(move || change(&store)).await {
            Ok(snapshot) => {
                self.adopt(&snapshot);
                self.emit_connections_changed().await;
                self.emit(Event::RequestCompleted { request }).await;
            }
            Err(error) => self.fail(request, &error).await,
        }
    }

    pub(super) async fn save_setting(
        &mut self,
        request: RequestId,
        table: SettingsTable,
        key: String,
        value: SettingValue,
    ) {
        let store = Arc::clone(&self.store);
        let outcome = blocking(move || store.save_setting(table, &key, value)).await;
        self.emit(terminal_event(request, outcome)).await;
    }
}
