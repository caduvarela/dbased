//! Bringing back the tabs of an earlier run and closed ones (docs/PROJECT.md 18.4).

use std::path::PathBuf;

use dbased_commands::{
    BrowseId, Command, ConnectionState, FileStamp, RequestId, SavedConnection, SavedEditor,
    SavedNode, SavedParameter, SavedTabId, TabId, TableName,
};

use super::UiState;
use crate::state::{
    browse::BrowseModel,
    connection_flow::{Pending, Resume},
    explorer::NodeKey,
    tabs::{NO_CONNECTION, TabModel, Unbound},
};

/// What a tab that just closed was, for the saved session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabClosing {
    pub saved: SavedTabId,
    pub number: u64,
    pub name: Option<String>,
    pub file: Option<PathBuf>,
    pub file_stamp: Option<FileStamp>,
    pub connection: Option<SavedConnection>,
    pub parameters: Vec<SavedParameter>,
    pub asks_parameters: bool,
}

impl UiState {
    /// Adds a tab of the last session without telling the Core; `bind_restored` does that.
    pub fn restore_editor(&mut self, editor: &SavedEditor) -> TabId {
        let tab = self.ids.tab();
        self.ids.reserve_saved_tab(editor.id);
        let unbound = Unbound {
            saved: editor.connection.clone(),
        };
        self.tabs.restore(tab, editor.number, editor.id, unbound);
        if let Some(model) = self.tabs.get_mut(tab) {
            let asks = editor.asks_parameters;
            model.parameters.restore(&editor.parameters, asks);
            model.name = editor.name.clone();
            model.file = editor.file.clone();
            model.file_stamp = editor.file_stamp;
            model.retitle();
        }
        self.first_tab_opened = true;
        tab
    }

    pub fn restore_browse(&mut self, saved: SavedConnection, table: TableName) -> BrowseId {
        let id = self.ids.browse();
        self.browses
            .insert(BrowseModel::restored(id, NO_CONNECTION, saved, table));
        self.first_tab_opened = true;
        id
    }

    /// Ids of closed tabs keep their files, so new tabs must not take them.
    pub fn reserve_saved_tab(&mut self, used: SavedTabId) {
        self.ids.reserve_saved_tab(used);
    }

    pub fn restore_expanded(&mut self, nodes: Vec<SavedNode>) {
        self.unmatched_nodes = nodes;
    }

    /// Binds what was restored to the connections of the list, matched by id and name. A tab
    /// that finds none keeps what it was on. Nothing connects.
    pub fn bind_restored(&mut self) -> Vec<Command> {
        self.connections_listed = true;
        let connections = &self.connections;
        let is_listed = |saved: &SavedConnection| {
            connections
                .get(saved.id)
                .is_some_and(|listed| listed.settings.name == saved.name)
        };
        let commands = self
            .tabs
            .bind(is_listed)
            .into_iter()
            .map(|(tab, connection)| Command::OpenTab { tab, connection })
            .collect();
        for id in self.browses.iter().map(|b| b.id).collect::<Vec<_>>() {
            let Some(browse) = self.browses.get_mut(id) else {
                continue;
            };
            if let Some(saved) = browse.not_loaded.as_ref().filter(|saved| is_listed(saved)) {
                browse.connection = saved.id;
            }
        }
        let (matched, unmatched): (Vec<SavedNode>, Vec<SavedNode>) =
            std::mem::take(&mut self.unmatched_nodes)
                .into_iter()
                .partition(|saved| is_listed(&saved.connection));
        for saved in matched {
            self.explorer
                .remember(NodeKey::from_node(saved.connection.id, &saved.node));
        }
        self.unmatched_nodes = unmatched;
        commands
    }

    /// Opens a closed tab again, bound if its connection is still there.
    pub fn reopen_tab(&mut self, editor: &SavedEditor) -> (TabId, Vec<Command>) {
        let listed = self.connections_listed;
        let tab = self.restore_editor(editor);
        self.browses.clear_active();
        let commands = if listed {
            self.bind_restored()
        } else {
            Vec::new()
        };
        (tab, commands)
    }

    /// A new tab for SQL of the query history, with the cursor at `cursor`.
    pub fn history_tab(
        &mut self,
        connection: SavedConnection,
        cursor: usize,
        parameters: Vec<SavedParameter>,
    ) -> SavedEditor {
        SavedEditor {
            parameters,
            asks_parameters: true,
            id: self.ids.saved_tab(),
            connection: Some(connection),
            // @NOTE: no number of its own, so it takes the next one.
            number: 0,
            name: None,
            file: None,
            file_stamp: None,
            anchor: cursor,
            cursor,
            scroll: (0.0, 0.0),
        }
    }

    /// Loads a restored browse tab, connecting first when needed.
    pub fn load_restored_browse(&mut self, id: BrowseId) -> Vec<Command> {
        let Some(browse) = self.browses.get(id) else {
            return Vec::new();
        };
        let connection = browse.connection;
        if browse.not_loaded.is_none() || self.connections.get(connection).is_none() {
            return Vec::new();
        }
        if self.connections.state_of(Some(connection)) == Some(ConnectionState::Connected) {
            return self.reopen(id);
        }
        let mut commands = self.connect(connection);
        if let Some(Command::Connect { request, .. }) = commands.first_mut() {
            let resume = Some(Resume::LoadBrowse(id));
            self.flow
                .track(*request, Pending::Connect { connection, resume });
        }
        commands
    }

    /// What the tab is on, as the session saves it.
    pub fn saved_connection_of(&self, tab: &TabModel) -> Option<SavedConnection> {
        if let Some(unbound) = &tab.unbound {
            return unbound.saved.clone();
        }
        let connection = self.connections.get(tab.connection)?;
        Some(SavedConnection {
            id: connection.id,
            name: connection.settings.name.clone(),
        })
    }

    /// The name to show for a tab's connection.
    pub fn tab_connection_name(&self, tab: &TabModel) -> String {
        let Some(unbound) = &tab.unbound else {
            return self.connections.name(tab.connection);
        };
        match &unbound.saved {
            Some(saved) if !self.connections_listed => saved.name.clone(),
            _ => tr!("session.unknown_connection"),
        }
    }

    pub fn new_request(&mut self) -> RequestId {
        self.ids.request()
    }

    pub fn saved_connection_of_browse(&self, browse: &BrowseModel) -> Option<SavedConnection> {
        // @NOTE: the list first, so that a tab still not loaded follows a rename.
        let Some(connection) = self.connections.get(browse.connection) else {
            return browse.not_loaded.clone();
        };
        Some(SavedConnection {
            id: connection.id,
            name: connection.settings.name.clone(),
        })
    }

    pub fn browse_connection_name(&self, browse: &BrowseModel) -> String {
        match &browse.not_loaded {
            Some(saved) if !self.connections_listed => saved.name.clone(),
            Some(_) if browse.connection == NO_CONNECTION => tr!("session.unknown_connection"),
            _ => self.connections.name(browse.connection),
        }
    }

    /// The explorer nodes to save.
    pub fn expanded_to_save(&self) -> Vec<SavedNode> {
        let open = self.explorer.nodes_to_save().into_iter().filter_map(|key| {
            let connection = self.connections.get(key.connection())?;
            Some(SavedNode {
                connection: SavedConnection {
                    id: connection.id,
                    name: connection.settings.name.clone(),
                },
                node: key.metadata_node(),
            })
        });
        open.chain(self.unmatched_nodes.iter().cloned()).collect()
    }

    pub(super) fn remember_closing(&mut self, tab: &TabModel) {
        let closing = TabClosing {
            saved: tab.saved,
            number: tab.number,
            name: tab.name.clone(),
            file: tab.file.clone(),
            file_stamp: tab.file_stamp,
            connection: self.saved_connection_of(tab),
            parameters: tab.parameters.saved(),
            asks_parameters: tab.parameters.asks,
        };
        self.closing.push(closing);
    }

    pub fn take_closing(&mut self, saved: SavedTabId) -> Option<TabClosing> {
        let position = self.closing.iter().position(|tab| tab.saved == saved)?;
        Some(self.closing.remove(position))
    }
}
