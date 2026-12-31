//! What the export and import dialogs choose among, and the Core's answer to them
//! (docs/PROJECT.md 33.3). Free of GPUI.

use std::collections::HashSet;
use std::ops::Range;

use dbased_commands::{
    ConnectionId, DatabaseKind, ErrorInfo, FolderId, ImportAction, ImportCounts, ImportFound,
    ImportPlan, ImportPlanId, RequestId,
};

use super::connections::ConnectionsModel;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareReply {
    Exported,
    Plan(Box<ImportPlan>),
    Imported(ImportCounts),
    Failed(ErrorInfo),
}

/// The one request a share dialog waits for.
#[derive(Debug, Default)]
pub struct ShareModel {
    awaited: Option<RequestId>,
    reply: Option<ShareReply>,
}

impl ShareModel {
    pub fn expect(&mut self, request: RequestId) {
        self.awaited = Some(request);
        self.reply = None;
    }

    /// False when no dialog waits for `request`, so that someone else tells the user.
    pub fn answer(&mut self, request: RequestId, reply: ShareReply) -> bool {
        if self.awaited != Some(request) {
            return false;
        }
        self.awaited = None;
        self.reply = Some(reply);
        true
    }

    pub fn has_reply(&self) -> bool {
        self.reply.is_some()
    }

    pub fn take(&mut self) -> Option<ShareReply> {
        self.reply.take()
    }

    pub fn awaited(&self) -> Option<RequestId> {
        self.awaited
    }

    /// For a dialog that closes before its answer.
    pub fn forget(&mut self, request: RequestId) {
        if self.awaited == Some(request) {
            self.awaited = None;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    None,
    Some,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportRow {
    Folder(usize),
    Connection(usize),
}

#[derive(Debug)]
pub struct FolderPick {
    pub id: FolderId,
    pub name: String,
    members: Range<usize>,
    marked_members: usize,
    /// The mark of a folder without connections.
    marked_empty: bool,
}

impl FolderPick {
    pub fn mark(&self) -> Mark {
        let members = self.members.len();
        match self.marked_members {
            _ if members == 0 && self.marked_empty => Mark::All,
            0 => Mark::None,
            marked if marked == members => Mark::All,
            _ => Mark::Some,
        }
    }
}

#[derive(Debug)]
pub struct ConnectionPick {
    pub id: ConnectionId,
    pub name: String,
    pub kind: DatabaseKind,
    pub folder: Option<usize>,
    pub marked: bool,
}

/// Folders and connections in the order of the explorer, all marked at first.
#[derive(Debug, Default)]
pub struct ExportSelection {
    pub folders: Vec<FolderPick>,
    pub connections: Vec<ConnectionPick>,
    pub rows: Vec<ExportRow>,
    marked: usize,
}

impl ExportSelection {
    pub fn new(saved: &ConnectionsModel) -> Self {
        let mut selection = Self::default();
        for folder in saved.folders() {
            let index = selection.folders.len();
            selection.rows.push(ExportRow::Folder(index));
            let start = selection.connections.len();
            selection.push_connections(saved, Some(folder.id), Some(index));
            let members = start..selection.connections.len();
            selection.folders.push(FolderPick {
                id: folder.id,
                name: folder.name.clone(),
                marked_members: members.len(),
                members,
                marked_empty: true,
            });
        }
        selection.push_connections(saved, None, None);
        selection.marked = selection.connections.len();
        selection
    }

    fn push_connections(
        &mut self,
        saved: &ConnectionsModel,
        folder: Option<FolderId>,
        index: Option<usize>,
    ) {
        for id in saved.ids_in(folder) {
            let Some(connection) = saved.get(id) else {
                continue;
            };
            self.rows
                .push(ExportRow::Connection(self.connections.len()));
            self.connections.push(ConnectionPick {
                id,
                name: connection.settings.name.clone(),
                kind: connection.settings.kind(),
                folder: index,
                marked: true,
            });
        }
    }

    pub fn marked_connections(&self) -> usize {
        self.marked
    }

    pub fn total_connections(&self) -> usize {
        self.connections.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Whether the file would hold anything.
    pub fn can_export(&self) -> bool {
        self.marked > 0 || self.folders.iter().any(|one| one.mark() == Mark::All)
    }

    pub fn toggle(&mut self, row: usize) {
        match self.rows.get(row) {
            Some(ExportRow::Folder(folder)) => self.toggle_folder(*folder),
            Some(ExportRow::Connection(connection)) => self.toggle_connection(*connection),
            None => {}
        }
    }

    fn toggle_folder(&mut self, index: usize) {
        let Some(folder) = self.folders.get_mut(index) else {
            return;
        };
        let marked = folder.mark() != Mark::All;
        folder.marked_empty = marked;
        let members = folder.members.clone();
        for connection in members {
            self.set_connection(connection, marked);
        }
    }

    fn toggle_connection(&mut self, index: usize) {
        if let Some(connection) = self.connections.get(index) {
            self.set_connection(index, !connection.marked);
        }
    }

    fn set_connection(&mut self, index: usize, marked: bool) {
        let Some(connection) = self.connections.get_mut(index) else {
            return;
        };
        if connection.marked == marked {
            return;
        }
        connection.marked = marked;
        let folder = connection
            .folder
            .and_then(|folder| self.folders.get_mut(folder));
        if marked {
            self.marked += 1;
            if let Some(folder) = folder {
                folder.marked_members += 1;
            }
        } else {
            self.marked -= 1;
            if let Some(folder) = folder {
                folder.marked_members -= 1;
            }
        }
    }

    /// What the command takes. A folder marked in part goes along with its connections,
    /// which the Core sees to.
    pub fn chosen(&self) -> (Vec<FolderId>, Vec<ConnectionId>) {
        let folders = self.folders.iter();
        let folders = folders.filter(|folder| folder.mark() == Mark::All);
        let connections = self.connections.iter();
        let connections = connections.filter(|connection| connection.marked);
        (
            folders.map(|folder| folder.id).collect(),
            connections.map(|connection| connection.id).collect(),
        )
    }
}

/// What can be done with a connection of this finding, the default first.
pub fn allowed_actions(found: &ImportFound) -> &'static [ImportAction] {
    match found {
        ImportFound::New { .. } => &[ImportAction::Add, ImportAction::Skip],
        ImportFound::Same { .. } => &[ImportAction::Skip, ImportAction::Add],
        ImportFound::NameTaken { .. } => {
            &[ImportAction::Add, ImportAction::Skip, ImportAction::Replace]
        }
        ImportFound::Invalid(_) => &[],
    }
}

/// A plan and what the user chose for each of its connections.
#[derive(Debug)]
pub struct ImportChoices {
    plan: ImportPlan,
    actions: Vec<ImportAction>,
    counts: ImportCounts,
    invalid: usize,
    new_folders: Vec<String>,
}

impl ImportChoices {
    pub fn new(plan: ImportPlan) -> Self {
        let actions: Vec<ImportAction> = plan
            .connections
            .iter()
            .map(|connection| {
                let allowed = allowed_actions(&connection.found);
                allowed.first().copied().unwrap_or(ImportAction::Skip)
            })
            .collect();
        let invalid = plan
            .connections
            .iter()
            .filter(|connection| matches!(connection.found, ImportFound::Invalid(_)))
            .count();
        let mut choices = Self {
            plan,
            actions,
            counts: ImportCounts::default(),
            invalid,
            new_folders: Vec::new(),
        };
        choices.count();
        choices
    }

    pub fn plan(&self) -> &ImportPlan {
        &self.plan
    }

    pub fn id(&self) -> ImportPlanId {
        self.plan.id
    }

    pub fn actions(&self) -> &[ImportAction] {
        &self.actions
    }

    pub fn action(&self, index: usize) -> ImportAction {
        self.actions
            .get(index)
            .copied()
            .unwrap_or(ImportAction::Skip)
    }

    pub fn counts(&self) -> ImportCounts {
        self.counts
    }

    pub fn invalid(&self) -> usize {
        self.invalid
    }

    pub fn new_folders(&self) -> &[String] {
        &self.new_folders
    }

    pub fn changes_something(&self) -> bool {
        self.counts.added > 0 || self.counts.replaced > 0 || !self.new_folders.is_empty()
    }

    pub fn choose(&mut self, index: usize, action: ImportAction) {
        let Some(connection) = self.plan.connections.get(index) else {
            return;
        };
        if !allowed_actions(&connection.found).contains(&action) {
            return;
        }
        if let Some(chosen) = self.actions.get_mut(index) {
            *chosen = action;
            self.count();
        }
    }

    /// Moves to the choice beside the current one, around the ends.
    pub fn step(&mut self, index: usize, forward: bool) {
        let Some(connection) = self.plan.connections.get(index) else {
            return;
        };
        let allowed = allowed_actions(&connection.found);
        let current = self.action(index);
        let Some(position) = allowed.iter().position(|one| *one == current) else {
            return;
        };
        let step = if forward { 1 } else { allowed.len() - 1 };
        let next = allowed[(position + step) % allowed.len()];
        self.choose(index, next);
    }

    // @NOTE: on each change, never per frame: a file holds thousands of connections.
    fn count(&mut self) {
        let mut counts = ImportCounts::default();
        let mut used = HashSet::new();
        let mut receiving = HashSet::new();
        for (connection, action) in self.plan.connections.iter().zip(&self.actions) {
            let folder = connection.folder.as_ref().map(|name| name.to_lowercase());
            match action {
                ImportAction::Add => {
                    counts.added += 1;
                    receiving.extend(folder.clone());
                }
                ImportAction::Replace => counts.replaced += 1,
                ImportAction::Skip => counts.skipped += 1,
            }
            used.extend(folder);
        }
        self.counts = counts;
        // @NOTE: the folders the Core creates: those that receive one, and those the file
        // has empty.
        self.new_folders = self
            .plan
            .folders
            .iter()
            .filter(|folder| !folder.exists)
            .filter(|folder| {
                let key = folder.name.to_lowercase();
                receiving.contains(&key) || !used.contains(&key)
            })
            .map(|folder| folder.name.clone())
            .collect();
    }
}
