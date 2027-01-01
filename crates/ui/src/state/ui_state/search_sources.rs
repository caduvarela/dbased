//! What the search box reads from the state (docs/PROJECT.md 14.2, 14.7).

use dbased_commands::{ConnectionId, ConnectionState, ConnectionSummary, LimitKey, TableName};

use super::UiState;
use crate::state::{
    connections::state_label,
    explorer::endpoint_detail,
    search::{
        CommandSource, ConnectionSource, IndexSource, RecentObject, SearchSources, TabKind,
        TabSource,
    },
};

const RECENTS_KEPT: usize = 20;

/// The one thing the box's status line says about the names (docs/PROJECT.md 14.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchStatus {
    Loading(String),
    Failed { connection: String, message: String },
    Outdated { connection: String, message: String },
    RoutinesFailed { connection: String, message: String },
    Truncated(String, u64),
    NotConnected(usize),
}

impl UiState {
    pub fn search_sources(&self, commands: &[CommandSource]) -> SearchSources {
        SearchSources {
            commands: commands.to_vec(),
            tabs: self.tab_sources(),
            connections: self
                .connections
                .items()
                .iter()
                .map(|connection| {
                    connection_source(connection, self.connections.folder_name(connection.id))
                })
                .collect(),
            indexes: self.index_sources(),
            active: self.active_connection(),
            recents: self.recents.clone(),
            result_limit: self.limits.count(LimitKey::SearchResults),
        }
    }

    fn tab_sources(&self) -> Vec<TabSource> {
        let editors = self.tabs.iter().map(|tab| TabSource {
            id: TabKind::Editor(tab.id),
            title: tab.title.clone(),
            connection: tab.connection,
            connection_name: self.tab_connection_name(tab),
        });
        let browses = self.browses.iter().map(|browse| TabSource {
            id: TabKind::Browse(browse.id, browse.table.clone()),
            title: browse.title(),
            connection: browse.connection,
            connection_name: self.browse_connection_name(browse),
        });
        let routines = self.browses.routines().map(|open| TabSource {
            id: TabKind::Browse(
                open.id,
                TableName {
                    schema: open.routine.schema().to_string(),
                    name: open.routine.name().to_string(),
                },
            ),
            title: open.routine.title(),
            connection: open.connection,
            connection_name: self.connections.name(open.connection),
        });
        editors.chain(browses).chain(routines).collect()
    }

    fn index_sources(&self) -> Vec<IndexSource> {
        self.connections
            .items()
            .iter()
            .filter_map(|connection| {
                Some(IndexSource {
                    connection: connection.id,
                    connection_name: connection.settings.name.clone(),
                    index: self.names.index(connection.id)?.clone(),
                })
            })
            .collect()
    }

    pub fn remember_recent(&mut self, object: RecentObject) {
        self.recents.retain(|known| *known != object);
        self.recents.insert(0, object);
        self.recents.truncate(RECENTS_KEPT);
    }

    /// The first line that applies, in the order of the table in docs/PROJECT.md 14.7.
    pub fn search_status(&self) -> Option<SearchStatus> {
        let connected: Vec<&ConnectionSummary> = self
            .connections
            .items()
            .iter()
            .filter(|connection| connection.state == ConnectionState::Connected)
            .collect();
        let first = |status: &dyn Fn(ConnectionId, String) -> Option<SearchStatus>| {
            connected
                .iter()
                .find_map(|connection| status(connection.id, connection.settings.name.clone()))
        };
        let names = &self.names;
        let message = |id| names.error(id).map(crate::i18n::error_message);
        first(&|id, connection| {
            let loading = names.is_loading(id) && names.index(id).is_none();
            loading.then_some(SearchStatus::Loading(connection))
        })
        .or_else(|| {
            first(&|id, connection| {
                let message = message(id)?;
                Some(match names.index(id) {
                    None => SearchStatus::Failed {
                        connection,
                        message,
                    },
                    Some(_) => SearchStatus::Outdated {
                        connection,
                        message,
                    },
                })
            })
        })
        .or_else(|| {
            first(&|id, connection| {
                let error = names.index(id)?.routines_error.as_ref()?;
                let message = crate::i18n::error_message(error);
                Some(SearchStatus::RoutinesFailed {
                    connection,
                    message,
                })
            })
        })
        .or_else(|| {
            first(&|id, connection| {
                let truncated = names.index(id)?.truncated;
                truncated.then_some(SearchStatus::Truncated(
                    connection,
                    self.limits.get(LimitKey::IndexedObjects),
                ))
            })
        })
        .or_else(|| {
            let others = self.connections.items().len() - connected.len();
            (others > 0).then_some(SearchStatus::NotConnected(others))
        })
    }
}

/// The folder is told in the detail, and only the name is searched.
fn connection_source(connection: &ConnectionSummary, folder: Option<&str>) -> ConnectionSource {
    let mut detail = endpoint_detail(&connection.settings.endpoint);
    if let Some(folder) = folder {
        detail = format!("{folder} · {detail}");
    }
    if connection.state != ConnectionState::Connected {
        detail = format!("{detail} · {}", state_label(connection.state));
    }
    ConnectionSource {
        state: connection.state,
        id: connection.id,
        name: connection.settings.name.clone(),
        detail,
        environment: connection.settings.environment.clone(),
    }
}
