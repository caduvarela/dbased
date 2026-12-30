use std::collections::HashSet;

use dbased_commands::{
    ConnectionId, ConnectionState, ConnectionSummary, DatabaseKind, FolderId, FolderSummary,
};

/// The connection list as the Core last reported it.
#[derive(Debug, Default)]
pub struct ConnectionsModel {
    items: Vec<ConnectionSummary>,
    folders: Vec<FolderSummary>,
    /// The user asked to disconnect these, or is about to see it.
    leaving: HashSet<ConnectionId>,
    /// Lost without the user asking: the Core connects again for what they do next.
    dropped: HashSet<ConnectionId>,
}

impl ConnectionsModel {
    pub fn replace(&mut self, items: Vec<ConnectionSummary>) {
        self.items = items;
    }

    pub fn set_folders(&mut self, folders: Vec<FolderSummary>) {
        self.folders = folders;
    }

    /// The explorer's folders, in the user's order.
    pub fn folders(&self) -> &[FolderSummary] {
        &self.folders
    }

    /// The folder `id` is shown in; a folder that does not exist is no folder.
    pub fn folder_of(&self, id: ConnectionId) -> Option<FolderId> {
        let folder = self.get(id)?.folder?;
        self.folders
            .iter()
            .any(|known| known.id == folder)
            .then_some(folder)
    }

    pub fn folder_name(&self, id: ConnectionId) -> Option<&str> {
        let folder = self.folder_of(id)?;
        let known = self.folders.iter().find(|known| known.id == folder)?;
        Some(&known.name)
    }

    /// The connections of `folder` (`None`: those in no folder), in their order.
    pub fn ids_in(&self, folder: Option<FolderId>) -> impl Iterator<Item = ConnectionId> {
        let inside = move |item: &&ConnectionSummary| self.folder_of(item.id) == folder;
        self.items.iter().filter(inside).map(|item| item.id)
    }

    /// The next disconnect of `id` is what the user asked for.
    pub fn leave(&mut self, id: ConnectionId) {
        self.dropped.remove(&id);
        if self.state_of(Some(id)) == Some(ConnectionState::Connected) {
            self.leaving.insert(id);
        }
    }

    /// Whether a click on `id` can be served: it is connected, or only dropped (docs/PROJECT.md
    /// Part 31).
    pub fn answers_clicks(&self, id: Option<ConnectionId>) -> bool {
        self.state_of(id) == Some(ConnectionState::Connected)
            || id.is_some_and(|id| self.dropped.contains(&id))
    }

    pub fn set_state(&mut self, id: ConnectionId, state: ConnectionState) {
        let was_connected = self.state_of(Some(id)) == Some(ConnectionState::Connected);
        let asked = self.leaving.remove(&id);
        self.dropped.remove(&id);
        if state == ConnectionState::Disconnected && was_connected && !asked {
            self.dropped.insert(id);
        }
        if let Some(connection) = self.items.iter_mut().find(|item| item.id == id) {
            connection.state = state;
        }
    }

    pub fn get(&self, id: ConnectionId) -> Option<&ConnectionSummary> {
        self.items.iter().find(|item| item.id == id)
    }

    pub fn state_of(&self, id: Option<ConnectionId>) -> Option<ConnectionState> {
        self.get(id?).map(|connection| connection.state)
    }

    pub fn items(&self) -> &[ConnectionSummary] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn first_id(&self) -> Option<ConnectionId> {
        self.items.first().map(|item| item.id)
    }

    /// Name to show for `id`, also when the connection no longer exists.
    pub fn name(&self, id: ConnectionId) -> String {
        match self.get(id) {
            Some(connection) => connection.settings.name.clone(),
            None => tr!("connection.unnamed", id = id.0),
        }
    }
}

pub fn state_label(state: ConnectionState) -> &'static str {
    match state {
        ConnectionState::Disconnected => crate::i18n::text("connection.state_disconnected"),
        ConnectionState::Connecting => crate::i18n::text("connection.state_connecting"),
        ConnectionState::Connected => crate::i18n::text("connection.state_connected"),
    }
}

pub fn kind_label(kind: DatabaseKind) -> &'static str {
    match kind {
        DatabaseKind::Postgres => "PostgreSQL",
        DatabaseKind::MySql => "MySQL",
        DatabaseKind::Sqlite => "SQLite",
    }
}
