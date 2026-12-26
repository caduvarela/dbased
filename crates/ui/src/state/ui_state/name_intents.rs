use std::sync::Arc;

use dbased_commands::{Command, ConnectionId, ConnectionState, RequestId};

use super::UiState;
use crate::state::name_index::NameIndex;

/// Loading the names the search box and the suggestions read (docs/PROJECT.md 14.3).
impl UiState {
    /// The load to send for `connection`, if it is connected and has no fresh index nor one
    /// on the way. A failed load is sent again, so call this on a user's action, not on every
    /// change of state.
    pub fn load_object_names(&mut self, connection: ConnectionId) -> Option<Command> {
        let connected =
            self.connections.state_of(Some(connection)) == Some(ConnectionState::Connected);
        if !connected || !self.names.is_due(connection) {
            return None;
        }
        let request = self.ids.request();
        self.names.start(connection, request);
        Some(Command::LoadObjectNames {
            request,
            connection,
        })
    }

    /// The index built from the answer to `request`; false when it is no longer wanted.
    pub fn install_name_index(
        &mut self,
        connection: ConnectionId,
        request: RequestId,
        index: Arc<NameIndex>,
    ) -> bool {
        let installed = self.names.install(connection, request, index);
        if installed {
            self.suggestion_data_changed();
        }
        installed
    }
}
