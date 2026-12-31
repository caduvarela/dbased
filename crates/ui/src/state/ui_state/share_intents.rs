//! The requests of the export and import dialogs.

use std::path::PathBuf;

use dbased_commands::{Command, ConnectionId, FolderId, ImportAction, ImportPlanId};

use super::UiState;

impl UiState {
    pub fn export_connections(
        &mut self,
        path: PathBuf,
        folders: Vec<FolderId>,
        connections: Vec<ConnectionId>,
    ) -> Command {
        let request = self.new_request();
        self.share.expect(request);
        Command::ExportConnections {
            request,
            path,
            folders,
            connections,
        }
    }

    pub fn read_connections_file(&mut self, path: PathBuf) -> Command {
        let request = self.new_request();
        self.share.expect(request);
        Command::ReadConnectionsFile { request, path }
    }

    pub fn import_connections(
        &mut self,
        path: PathBuf,
        plan: ImportPlanId,
        actions: Vec<ImportAction>,
    ) -> Command {
        let request = self.new_request();
        self.share.expect(request);
        Command::ImportConnections {
            request,
            path,
            plan,
            actions,
        }
    }
}
