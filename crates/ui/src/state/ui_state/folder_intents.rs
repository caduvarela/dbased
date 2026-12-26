//! Explorer folders (docs/PROJECT.md Part 17): creating them, and putting folders and
//! connections in the user's order. The Core keeps the order; nothing moves before it answers.

use std::collections::HashSet;

use dbased_commands::{
    Command, ConnectionId, ErrorInfo, FOLDER_NAME_LIMIT, FolderId, RequestId, check_folder_name,
};

use super::UiState;

/// A row of the explorer whose place the user chooses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplorerItem {
    Folder(FolderId),
    Connection(ConnectionId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
}

/// How the name being saved stands; the folder dialog follows it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum FolderSaveStatus {
    #[default]
    Idle,
    Saving,
    Saved,
    Failed(String),
}

#[derive(Debug)]
struct PendingSave {
    request: RequestId,
    name: String,
    /// The connection that goes into the folder once it exists.
    moving: Option<ConnectionId>,
}

#[derive(Debug, Default)]
pub struct FolderRequests {
    saving: Option<PendingSave>,
    pub status: FolderSaveStatus,
    /// Deletes and moves, whose failures are only told.
    others: HashSet<RequestId>,
}

impl UiState {
    /// Forgets how the last save ended, for a dialog that opens.
    pub fn reset_folder_dialog(&mut self) {
        self.folder_requests.saving = None;
        self.folder_requests.status = FolderSaveStatus::Idle;
    }

    /// Creates a folder, or renames `id`; `moving` goes into a new one. `Err` says why the
    /// name cannot be.
    pub fn save_folder(
        &mut self,
        id: Option<FolderId>,
        name: &str,
        moving: Option<ConnectionId>,
    ) -> Result<Vec<Command>, String> {
        if self.folder_requests.status == FolderSaveStatus::Saving {
            return Ok(Vec::new());
        }
        let name = self.checked_folder_name(id, name)?;
        let request = self.ids.request();
        self.folder_requests.status = FolderSaveStatus::Saving;
        self.folder_requests.saving = Some(PendingSave {
            request,
            name: name.clone(),
            moving,
        });
        Ok(vec![Command::SaveFolder { request, id, name }])
    }

    fn checked_folder_name(&self, id: Option<FolderId>, name: &str) -> Result<String, String> {
        let others = self.connections.folders().iter();
        let others = others.filter(|folder| Some(folder.id) != id);
        match check_folder_name(name, others.map(|folder| folder.name.as_str())) {
            Ok(name) => Ok(name.to_string()),
            Err(_) => {
                let length = name.trim().chars().count();
                let key = match length {
                    0 => "folder.name_required",
                    length if length > FOLDER_NAME_LIMIT => "folder.name_too_long",
                    _ => "folder.name_taken",
                };
                Err(crate::i18n::text(key).to_string())
            }
        }
    }

    pub fn delete_folder(&mut self, id: FolderId) -> Vec<Command> {
        let request = self.folder_request();
        vec![Command::DeleteFolder { request, id }]
    }

    /// `before: None` puts it last.
    pub fn move_folder(&mut self, id: FolderId, before: Option<FolderId>) -> Vec<Command> {
        if before == Some(id) {
            return Vec::new();
        }
        let request = self.folder_request();
        vec![Command::MoveFolder {
            request,
            id,
            before,
        }]
    }

    /// Puts a connection in `folder` (`None`: no folder), before `before` or last.
    pub fn move_connection(
        &mut self,
        id: ConnectionId,
        folder: Option<FolderId>,
        before: Option<ConnectionId>,
    ) -> Vec<Command> {
        if before == Some(id) || self.connections.get(id).is_none() {
            return Vec::new();
        }
        let request = self.folder_request();
        vec![Command::MoveConnection {
            request,
            id,
            folder,
            before,
        }]
    }

    fn folder_request(&mut self) -> RequestId {
        let request = self.ids.request();
        self.folder_requests.others.insert(request);
        request
    }

    /// One place up or down among its siblings.
    pub fn move_item(&mut self, item: ExplorerItem, direction: Direction) -> Vec<Command> {
        match item {
            ExplorerItem::Folder(id) => match self.folder_step(id, direction) {
                Some(before) => self.move_folder(id, before),
                None => Vec::new(),
            },
            ExplorerItem::Connection(id) => match self.connection_step(id, direction) {
                Some((folder, before)) => self.move_connection(id, folder, before),
                None => Vec::new(),
            },
        }
    }

    pub fn can_move_item(&self, item: ExplorerItem, direction: Direction) -> bool {
        match item {
            ExplorerItem::Folder(id) => self.folder_step(id, direction).is_some(),
            ExplorerItem::Connection(id) => self.connection_step(id, direction).is_some(),
        }
    }

    /// What to move `id` before; `None` when it is already at that end.
    fn folder_step(&self, id: FolderId, direction: Direction) -> Option<Option<FolderId>> {
        let folders: Vec<FolderId> = self.connections.folders().iter().map(|f| f.id).collect();
        step(&folders, id, direction)
    }

    fn connection_step(
        &self,
        id: ConnectionId,
        direction: Direction,
    ) -> Option<(Option<FolderId>, Option<ConnectionId>)> {
        let folder = self.connections.folder_of(id);
        let siblings: Vec<ConnectionId> = self.connections.ids_in(folder).collect();
        step(&siblings, id, direction).map(|before| (folder, before))
    }

    /// Returns what follows a save that succeeded; `None` for another kind of request.
    pub(super) fn folder_request_completed(&mut self, request: RequestId) -> Option<Vec<Command>> {
        if self.folder_requests.others.remove(&request) {
            return Some(Vec::new());
        }
        let save = self
            .folder_requests
            .saving
            .take_if(|save| save.request == request)?;
        self.folder_requests.status = FolderSaveStatus::Saved;
        let Some(connection) = save.moving else {
            return Some(Vec::new());
        };
        // @NOTE: the Core gives the id, and the name is unique.
        let wanted = save.name.to_lowercase();
        let folders = self.connections.folders().iter();
        let created = folders
            .filter(|folder| folder.name.to_lowercase() == wanted)
            .map(|folder| folder.id)
            .next();
        Some(match created {
            Some(folder) => self.move_connection(connection, Some(folder), None),
            None => Vec::new(),
        })
    }

    pub(super) fn folder_request_failed(&mut self, request: RequestId, error: &ErrorInfo) -> bool {
        let message = crate::i18n::error_message(error);
        if self.folder_requests.others.remove(&request) {
            self.show_notice(message);
            return true;
        }
        let save = self
            .folder_requests
            .saving
            .take_if(|save| save.request == request);
        if save.is_some() {
            self.folder_requests.status = FolderSaveStatus::Failed(message);
        }
        save.is_some()
    }
}

/// The sibling to move before, `Some(None)` being the end.
fn step<Id: Copy + PartialEq>(siblings: &[Id], id: Id, direction: Direction) -> Option<Option<Id>> {
    let index = siblings.iter().position(|sibling| *sibling == id)?;
    match direction {
        Direction::Up => index.checked_sub(1).map(|above| Some(siblings[above])),
        Direction::Down => (index + 1 < siblings.len()).then(|| siblings.get(index + 2).copied()),
    }
}
