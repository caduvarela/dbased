use std::{collections::HashMap, time::Instant};

use dbased_commands::{
    Command, ConnectionId, ConnectionState, ErrorInfo, LimitKey, MetadataItem, MetadataItemKind,
    MetadataNode, RequestId, TabId, TableColumns,
};

use super::UiState;
use crate::state::suggest::{ColumnStore, Cursor, Sources, Suggestions, SystemTable, suggest};

/// What autocomplete keeps beside the name index (docs/PROJECT.md 15.3).
#[derive(Debug, Default)]
pub struct SuggestData {
    columns: HashMap<ConnectionId, ColumnStore>,
    /// Where each tab's session finds unqualified names, when it is not the default.
    search_paths: HashMap<TabId, Vec<String>>,
    /// Counts the changes to what suggestions are computed from, so that an open popup can
    /// tell when to compute them again.
    revision: u64,
}

/// Loading what the suggestions read, and computing them.
impl UiState {
    pub fn suggestion_revision(&self) -> u64 {
        self.suggest.revision
    }

    pub(super) fn suggestion_data_changed(&mut self) {
        self.suggest.revision += 1;
    }

    /// The load of names an editor tab needs. A failed one is sent again only when the user
    /// asks.
    pub fn load_names_for(&mut self, tab: TabId, asked: bool) -> Option<Command> {
        let connection = self.tabs.get(tab)?.connection;
        if !asked && self.names.error(connection).is_some() {
            return None;
        }
        self.load_object_names(connection)
    }

    /// The same, but not to reload a stale index: that waits for an edit.
    pub fn load_missing_names_for(&mut self, tab: TabId) -> Option<Command> {
        let connection = self.tabs.get(tab)?.connection;
        if self.names.index(connection).is_some() {
            return None;
        }
        self.load_names_for(tab, false)
    }

    pub fn suggestions(
        &self,
        tab: TabId,
        cursor: Cursor<'_>,
        statement_start: &mut Option<usize>,
    ) -> Option<Suggestions> {
        let connection = self.tabs.get(tab)?.connection;
        let dialect = self.tab_dialect(tab)?;
        let none = ColumnStore::default();
        let index = self.names.index(connection).map(|index| index.as_ref());
        let default_path = index.map(|index| index.search_path.as_slice());
        let search_path = self
            .suggest
            .search_paths
            .get(&tab)
            .map(Vec::as_slice)
            .or(default_path)
            .unwrap_or_default();
        let sources = Sources {
            dialect,
            connection: &self.connections.name(connection),
            connected: self.connections.state_of(Some(connection))
                == Some(ConnectionState::Connected),
            index,
            names_loading: self.names.is_loading(connection),
            names_error: self.names.error(connection),
            columns: self.suggest.columns.get(&connection).unwrap_or(&none),
            search_path,
            row_limit: self.limits.count(LimitKey::Suggestions),
            object_limit: self.limits.count(LimitKey::IndexedObjects),
        };
        Some(suggest(cursor, statement_start, &sources))
    }

    /// Asks for the columns and system tables that `found` turned out to need.
    pub fn fetch_for_suggestions(
        &mut self,
        tab: TabId,
        found: &Suggestions,
        asked: bool,
    ) -> Vec<Command> {
        let Some(connection) = self.tabs.get(tab).map(|tab| tab.connection) else {
            return Vec::new();
        };
        if found.wanted.is_empty() && found.wanted_system_schema.is_none() {
            return Vec::new();
        }
        let store = self.suggest.columns.entry(connection).or_default();
        store.want(&found.wanted, found.statement, asked, Instant::now());
        let mut commands: Vec<Command> = Vec::new();
        if let Some(schema) = &found.wanted_system_schema
            && store.system_due(schema, asked)
        {
            let request = self.ids.request();
            store.start_system(schema.clone(), request);
            commands.push(Command::LoadChildren {
                request,
                connection,
                node: MetadataNode::Schema {
                    schema: schema.clone(),
                },
            });
        }
        commands.extend(self.next_column_batch(connection));
        commands
    }

    fn next_column_batch(&mut self, connection: ConnectionId) -> Option<Command> {
        let ids = &mut self.ids;
        let store = self.suggest.columns.get_mut(&connection)?;
        let (request, tables) = store.next_batch(|| ids.request())?;
        Some(Command::LoadColumns {
            request,
            connection,
            tables,
        })
    }

    pub(super) fn columns_loaded(
        &mut self,
        request: RequestId,
        connection: ConnectionId,
        tables: Vec<TableColumns>,
    ) -> Vec<Command> {
        let store = self.suggest.columns.get_mut(&connection);
        if !store.is_some_and(|store| store.loaded(request, tables)) {
            return Vec::new();
        }
        self.suggestion_data_changed();
        self.next_column_batch(connection).into_iter().collect()
    }

    /// True when `request` was one of the suggestions'; its reason shows in the popup.
    pub(super) fn suggestion_request_failed(
        &mut self,
        request: RequestId,
        error: &ErrorInfo,
    ) -> bool {
        let now = Instant::now();
        let ours = self
            .suggest
            .columns
            .values_mut()
            .any(|store| store.failed(request, error, now));
        if ours {
            self.suggestion_data_changed();
        }
        ours
    }

    /// True when the children were a system schema's, which the explorer did not ask for.
    pub(super) fn system_tables_loaded(
        &mut self,
        request: RequestId,
        connection: ConnectionId,
        items: &[MetadataItem],
    ) -> bool {
        let Some(store) = self.suggest.columns.get_mut(&connection) else {
            return false;
        };
        let tables: Vec<SystemTable> = items
            .iter()
            .filter_map(|item| match item.kind {
                MetadataItemKind::Table => Some((item.name.clone(), false)),
                MetadataItemKind::View => Some((item.name.clone(), true)),
                _ => None,
            })
            .collect();
        let ours = store.system_loaded(request, tables);
        if ours {
            self.suggestion_data_changed();
        }
        ours
    }

    pub(super) fn mark_columns_stale(&mut self, connection: ConnectionId) {
        if let Some(store) = self.suggest.columns.get_mut(&connection) {
            store.mark_stale();
        }
    }

    pub(super) fn forget_columns(&mut self, connection: ConnectionId) {
        self.suggest.columns.remove(&connection);
    }

    pub(super) fn retain_columns(&mut self) {
        let connections = &self.connections;
        self.suggest
            .columns
            .retain(|connection, _| connections.get(*connection).is_some());
    }

    pub(super) fn set_search_path(&mut self, tab: TabId, schemas: Vec<String>) {
        if self.tabs.get(tab).is_some() {
            self.suggest.search_paths.insert(tab, schemas);
            self.suggestion_data_changed();
        }
    }

    /// A closed or reset session is back on the default path.
    pub(super) fn forget_search_path(&mut self, tab: TabId) {
        self.suggest.search_paths.remove(&tab);
    }
}
