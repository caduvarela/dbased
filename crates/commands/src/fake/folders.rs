//! Fake explorer folders (docs/PROJECT.md Part 17). The order of the lists is the order kept.

use super::{FakeCore, failed};
use crate::{
    ConnectionId, ErrorKind, Event, FolderId, FolderSummary, RequestId, check_folder_name,
};

type Outcome = Result<(), &'static str>;

impl FakeCore {
    /// Two folders, the second one empty: the first two connections are in the first, and the
    /// third stays in the root.
    pub fn with_folders() -> Self {
        let mut core = Self::new();
        for (id, name) in [(1, "Client A"), (2, "Client B")] {
            core.folders.push(FolderSummary {
                id: FolderId(id),
                name: name.to_owned(),
            });
        }
        for connection in core.connections.iter_mut().take(2) {
            connection.folder = Some(FolderId(1));
        }
        core
    }

    /// Both lists in display order.
    pub(super) fn connections_changed(&self) -> Event {
        let mut connections = self.connections.clone();
        connections.sort_by_key(|connection| {
            let position = connection.folder.and_then(|id| self.folder_position(id));
            position.unwrap_or(usize::MAX)
        });
        Event::ConnectionsChanged {
            folders: self.folders.clone(),
            connections,
        }
    }

    pub(super) fn has_folder_or_root(&self, folder: Option<FolderId>) -> bool {
        folder.is_none_or(|id| self.folder_position(id).is_some())
    }

    fn folder_position(&self, id: FolderId) -> Option<usize> {
        self.folders.iter().position(|folder| folder.id == id)
    }

    fn reply(&self, request: RequestId, outcome: Outcome) -> Vec<Event> {
        match outcome {
            Ok(()) => vec![
                self.connections_changed(),
                Event::RequestCompleted { request },
            ],
            Err(message) => vec![failed(request, ErrorKind::Configuration, message)],
        }
    }

    pub(super) fn save_folder(
        &mut self,
        request: RequestId,
        id: Option<FolderId>,
        name: &str,
    ) -> Vec<Event> {
        let outcome = self.try_save_folder(id, name);
        self.reply(request, outcome)
    }

    fn try_save_folder(&mut self, id: Option<FolderId>, name: &str) -> Outcome {
        let others = self.folders.iter().filter(|folder| Some(folder.id) != id);
        let name = check_folder_name(name, others.map(|folder| folder.name.as_str()))?.to_owned();
        let Some(id) = id else {
            let highest = self.folders.iter().map(|folder| folder.id.0).max();
            self.folders.push(FolderSummary {
                id: FolderId(highest.unwrap_or(0) + 1),
                name,
            });
            return Ok(());
        };
        let position = self.folder_position(id).ok_or("unknown folder")?;
        self.folders[position].name = name;
        Ok(())
    }

    pub(super) fn delete_folder(&mut self, request: RequestId, id: FolderId) -> Vec<Event> {
        let outcome = self.try_delete_folder(id);
        self.reply(request, outcome)
    }

    fn try_delete_folder(&mut self, id: FolderId) -> Outcome {
        let position = self.folder_position(id).ok_or("unknown folder")?;
        self.folders.remove(position);
        let (mut moved, mut kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.connections)
            .into_iter()
            .partition(|connection| connection.folder == Some(id));
        for connection in &mut moved {
            connection.folder = None;
        }
        kept.append(&mut moved);
        self.connections = kept;
        Ok(())
    }

    pub(super) fn move_folder(
        &mut self,
        request: RequestId,
        id: FolderId,
        before: Option<FolderId>,
    ) -> Vec<Event> {
        let outcome = self.try_move_folder(id, before);
        self.reply(request, outcome)
    }

    fn try_move_folder(&mut self, id: FolderId, before: Option<FolderId>) -> Outcome {
        let from = self.folder_position(id).ok_or("unknown folder")?;
        if let Some(before) = before
            && (before == id || self.folder_position(before).is_none())
        {
            return Err("unknown folder to move before");
        }
        let folder = self.folders.remove(from);
        let to = before.and_then(|before| self.folder_position(before));
        self.folders
            .insert(to.unwrap_or(self.folders.len()), folder);
        Ok(())
    }

    pub(super) fn move_connection(
        &mut self,
        request: RequestId,
        id: ConnectionId,
        folder: Option<FolderId>,
        before: Option<ConnectionId>,
    ) -> Vec<Event> {
        let outcome = self.try_move_connection(id, folder, before);
        self.reply(request, outcome)
    }

    fn try_move_connection(
        &mut self,
        id: ConnectionId,
        folder: Option<FolderId>,
        before: Option<ConnectionId>,
    ) -> Outcome {
        if !self.has_folder_or_root(folder) {
            return Err("unknown folder");
        }
        if let Some(before) = before {
            let is_sibling = self
                .connections
                .iter()
                .any(|known| known.id == before && known.folder == folder);
            if !is_sibling || before == id {
                return Err("the connection to move before is not in that folder");
            }
        }
        let from = self.connections.iter().position(|known| known.id == id);
        let mut moved = self.connections.remove(from.ok_or("unknown connection")?);
        moved.folder = folder;
        let to =
            before.and_then(|before| self.connections.iter().position(|known| known.id == before));
        self.connections
            .insert(to.unwrap_or(self.connections.len()), moved);
        Ok(())
    }
}
