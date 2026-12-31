//! Saving a query tab to its file and renaming it (docs/PROJECT.md 32.7). The Core writes.

use std::collections::HashMap;
use std::path::PathBuf;

use dbased_commands::{
    Command, FileConflict, FileStamp, QueryTarget, QueryText, RequestId, SavedTabId, TabId,
};

use super::UiState;

#[derive(Debug, Default)]
pub struct QueryWrites {
    /// The write of each request. A tab has at most one: two at once could cross.
    pending: HashMap<RequestId, Write>,
}

/// A file that was not written over, because it is not what the tab last wrote.
#[derive(Debug)]
pub struct Conflict {
    pub tab: SavedTabId,
    pub file: PathBuf,
    pub problem: FileConflict,
}

#[derive(Debug)]
pub struct RenameWatch {
    pub request: RequestId,
    /// `None` until the Core answers; then why it refused, if it did.
    pub outcome: Option<Result<(), String>>,
}

#[derive(Debug)]
struct Write {
    tab: SavedTabId,
    /// A save was asked for while this write ran.
    again: bool,
}

impl UiState {
    fn saved_tab_of(&self, tab: TabId) -> Option<SavedTabId> {
        self.tabs.get(tab).map(|model| model.saved)
    }

    pub fn tab_of_saved(&self, saved: SavedTabId) -> Option<TabId> {
        let tab = self.tabs.iter().find(|model| model.saved == saved)?;
        Some(tab.id)
    }

    fn track_write(&mut self, tab: SavedTabId) -> RequestId {
        let request = self.ids.request();
        let write = Write { tab, again: false };
        self.query_writes.pending.insert(request, write);
        request
    }

    /// Saves `text` as the tab's. While another write of the tab runs, the save is made
    /// after it.
    pub fn save_query(
        &mut self,
        tab: TabId,
        target: QueryTarget,
        text: QueryText,
    ) -> Option<Command> {
        let saved = self.saved_tab_of(tab)?;
        let mut pending = self.query_writes.pending.values_mut();
        if let Some(write) = pending.find(|write| write.tab == saved) {
            write.again = true;
            return None;
        }
        Some(Command::SaveQuery {
            request: self.track_write(saved),
            target,
            text,
        })
    }

    pub fn is_writing_query(&self, tab: TabId) -> bool {
        let saved = self.saved_tab_of(tab);
        let mut pending = self.query_writes.pending.values();
        pending.any(|write| Some(write.tab) == saved)
    }

    /// Renames the tab, and with it the file when it has one.
    pub fn rename_query(&mut self, tab: TabId, name: String) -> Option<Command> {
        if self.is_writing_query(tab) {
            return None;
        }
        let model = self.tabs.get_mut(tab)?;
        let Some(file) = model.file.clone() else {
            model.rename(name);
            return None;
        };
        let saved = model.saved;
        let request = self.track_write(saved);
        Some(Command::RenameQueryFile {
            request,
            file,
            name,
        })
    }

    pub(super) fn query_saved(
        &mut self,
        request: RequestId,
        file: PathBuf,
        stamp: Option<FileStamp>,
    ) {
        let Some(write) = self.query_writes.pending.remove(&request) else {
            return;
        };
        self.dismiss_notice_after(request);
        self.answer_rename(request, Ok(()));
        let Some(tab) = self.tab_of_saved(write.tab) else {
            return;
        };
        if let Some(model) = self.tabs.get_mut(tab) {
            model.saved_to(file, stamp);
        }
        if write.again {
            self.query_resave = Some(tab);
        }
    }

    /// Tells the dialog that waits for `request`; false when none does.
    pub(super) fn answer_rename(
        &mut self,
        request: RequestId,
        outcome: Result<(), String>,
    ) -> bool {
        let watch = self.rename_watch.as_mut();
        let Some(watch) = watch.filter(|watch| watch.request == request) else {
            return false;
        };
        watch.outcome = Some(outcome);
        true
    }

    pub(super) fn query_conflicted(
        &mut self,
        request: RequestId,
        file: PathBuf,
        problem: FileConflict,
    ) {
        let Some(write) = self.query_writes.pending.remove(&request) else {
            return;
        };
        self.query_conflict = Some(Conflict {
            tab: write.tab,
            file,
            problem,
        });
    }

    /// True when `request` was writing a query file. The text stays in the editor.
    pub(super) fn query_write_failed(&mut self, request: RequestId) -> bool {
        self.query_writes.pending.remove(&request).is_some()
    }
}
