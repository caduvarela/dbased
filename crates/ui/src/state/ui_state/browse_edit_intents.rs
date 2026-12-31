use dbased_commands::{ApplyOutcome, BrowseId, Command, EditValue, RequestId};

use super::UiState;
use crate::state::{
    browse::{BrowseModel, BrowseRequest},
    staging::RowRef,
};

/// Staging, preview and apply of the edits of a browse (docs/PROJECT.md 13.4 to 13.6).
impl UiState {
    /// Whether the grid may take an edit now: the table and connection allow it and no
    /// request of the browse is in flight (so nothing changes while an apply runs).
    pub fn browse_can_edit(&self, id: BrowseId) -> bool {
        self.browse_connected(id)
            && self
                .browses
                .get(id)
                .is_some_and(|browse| browse.can_edit() && !browse.is_busy())
    }

    fn editable_browse(&mut self, id: BrowseId) -> Option<&mut BrowseModel> {
        if !self.browse_connected(id) {
            return None;
        }
        self.stageable_browse(id)
    }

    // @NOTE: cell text may be staged without a connection, so a field open when it drops
    // keeps what was typed; staging is local and Apply still needs the connection.
    fn stageable_browse(&mut self, id: BrowseId) -> Option<&mut BrowseModel> {
        let browse = self.browses.get_mut(id)?;
        if !browse.can_edit() || browse.is_busy() {
            return None;
        }
        browse.applied = None;
        Some(browse)
    }

    /// Stages the new text of a cell of a loaded row. `originals` are the row's loaded
    /// values, so putting a value back removes the edit.
    pub fn stage_loaded_cell(
        &mut self,
        id: BrowseId,
        row: u64,
        originals: &[Option<EditValue>],
        column: u32,
        value: EditValue,
    ) {
        let Some(browse) = self.stageable_browse(id) else {
            return;
        };
        if browse.column_read_only_reason(column).is_some() {
            return;
        }
        browse.staging.edit_loaded(row, originals, column, value);
    }

    pub fn stage_new_cell(&mut self, id: BrowseId, row: usize, column: u32, value: EditValue) {
        let Some(browse) = self.stageable_browse(id) else {
            return;
        };
        if browse.column_read_only_reason(column).is_some() {
            return;
        }
        browse.staging.edit_new(row, column, value);
    }

    /// Adds a row of defaults and returns its position among the new rows.
    pub fn add_browse_row(&mut self, id: BrowseId) -> Option<usize> {
        Some(self.editable_browse(id)?.staging.add_row())
    }

    pub fn delete_browse_row(&mut self, id: BrowseId, row: RowRef) {
        if let Some(browse) = self.editable_browse(id) {
            browse.staging.delete(row);
        }
    }

    pub fn revert_browse_row(&mut self, id: BrowseId, row: RowRef) {
        if let Some(browse) = self.editable_browse(id) {
            browse.staging.revert(row);
        }
    }

    /// Drops every staged change. Not while a request of the browse is in flight.
    pub fn discard_browse_changes(&mut self, id: BrowseId) {
        let Some(browse) = self.browses.get_mut(id) else {
            return;
        };
        if browse.is_busy() {
            return;
        }
        browse.staging.discard_all();
    }

    /// The user accepted editing a keyless table by matching every column.
    pub fn enable_all_columns_key(&mut self, id: BrowseId) {
        let Some(browse) = self.browses.get_mut(id) else {
            return;
        };
        if browse.offers_all_columns_key() {
            browse.all_columns_key = true;
        }
    }

    pub fn dismiss_preview(&mut self, id: BrowseId) {
        if let Some(browse) = self.browses.get_mut(id) {
            browse.preview = None;
        }
    }

    pub fn staged_change_count(&self, id: BrowseId) -> usize {
        self.browses
            .get(id)
            .map_or(0, |browse| browse.staging.counts().total())
    }

    /// Asks the Core for the SQL the staged changes would run.
    pub fn preview_browse_changes(&mut self, id: BrowseId) -> Vec<Command> {
        self.send_change_set(id, false, false)
    }

    /// Sends the staged changes to be committed as one transaction.
    pub fn apply_browse_changes(&mut self, id: BrowseId) -> Vec<Command> {
        self.send_change_set(id, true, false)
    }

    /// The same, after the user agreed to the SQL shown.
    pub fn apply_confirmed_browse_changes(&mut self, id: BrowseId) -> Vec<Command> {
        self.send_change_set(id, true, true)
    }

    fn send_change_set(&mut self, id: BrowseId, apply: bool, confirmed: bool) -> Vec<Command> {
        if !self.browse_can_edit(id) {
            return Vec::new();
        }
        let request = self.ids.request();
        let Some(browse) = self.browses.get_mut(id) else {
            return Vec::new();
        };
        if browse.staging.is_empty() {
            return Vec::new();
        }
        browse.staging.clear_marks();
        browse.failure = None;
        let changes = browse.take_change_set(request, apply);
        let command = if apply {
            Command::ApplyChanges {
                request,
                browse: id,
                changes,
                confirmed,
            }
        } else {
            Command::PreviewChanges {
                request,
                browse: id,
                changes,
            }
        };
        vec![command]
    }

    pub(super) fn changes_previewed(&mut self, request: RequestId, id: BrowseId, sql: String) {
        let Some(browse) = self.browses.get_mut(id) else {
            return;
        };
        if browse.request != Some(BrowseRequest::Previewing(request)) {
            return;
        }
        browse.previewed(sql);
    }

    pub(super) fn changes_applied(
        &mut self,
        request: RequestId,
        id: BrowseId,
        outcome: ApplyOutcome,
    ) -> Vec<Command> {
        self.dismiss_notice_after(request);
        let Some(browse) = self.browses.get_mut(id) else {
            return Vec::new();
        };
        if browse.request != Some(BrowseRequest::Applying(request)) {
            return Vec::new();
        }
        let rows_kept = matches!(outcome, ApplyOutcome::RolledBack { .. });
        browse.applied(outcome);
        if rows_kept {
            return Vec::new();
        }
        self.drop_table_count(id)
    }
}
