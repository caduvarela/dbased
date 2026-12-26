//! Cell editing of a browse tab (docs/PROJECT.md 13.3, 13.9): the text field over one
//! cell, and the intents that stage what the user did.

use dbased_commands::{BrowseId, Command, EditValue, Value};
use gpui::{App, AppContext as _, Context, Entity, Subscription, Window};
use gpui_component::input::{InputEvent, TextareaState};

use super::BrowsePanel;
use crate::{
    client,
    state::{RowRef, UiState, original_row},
};

/// The text field in a cell, until Enter, Escape or leaving it.
pub(super) struct CellEditor {
    row: RowRef,
    column: u32,
    input: Entity<TextareaState>,
    /// What the field held when it opened.
    initial: String,
    /// The loaded values of the row, when it is a loaded row.
    originals: Option<Vec<Option<EditValue>>>,
    /// The user typed in the field (which makes even an empty text a real value).
    touched: bool,
    _subscriptions: Vec<Subscription>,
}

/// The cell an edit starts from.
struct EditTarget {
    row: RowRef,
    column: u32,
    initial: String,
    /// The loaded values of the row, when it is a loaded row.
    originals: Option<Vec<Option<EditValue>>>,
}

/// What to do with a row once its full values arrive.
#[derive(Debug, Clone, PartialEq, Eq)]
enum EditAction {
    /// Open the field, starting from `seed` instead of the cell text when given.
    Edit {
        seed: Option<String>,
    },
    SetNull,
}

pub(super) struct PendingEdit {
    row: u64,
    column: u32,
    action: EditAction,
}

fn edit_text(value: &EditValue) -> String {
    match value {
        EditValue::Text(text) => text.clone(),
        EditValue::Null | EditValue::Default => String::new(),
    }
}

impl BrowsePanel {
    /// The grid is being replaced: whatever was in progress is over.
    pub(super) fn cancel_pending_edit(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.editor = None;
        self.pending_fetch = None;
    }

    pub fn is_editing(&self) -> bool {
        self.editor.is_some() || self.pending_fetch.is_some()
    }

    /// Tells the grid to hold or resume loading more rows.
    fn sync_load_hold(&self, cx: &mut Context<Self>) {
        let editing = self.is_editing();
        if let Some((_, table)) = &self.table {
            table.update(cx, |table, cx| {
                table.update_delegate(cx, |delegate, _| delegate.set_editing(editing));
            });
        }
    }

    fn notice(&self, message: &str, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.notice = Some(message.to_string());
            cx.notify();
        });
    }

    /// The cell the grid has selected, as a row of the browse and a column.
    fn selected_target(&self, cx: &Context<Self>) -> Option<(RowRef, u32)> {
        let (_, table) = self.table.as_ref()?;
        let table = table.read(cx);
        let (grid_row, column) = match table.selected_cell(cx) {
            Some(cell) => cell,
            None => (table.selected_row(cx)?, 0),
        };
        let row = table.delegate(cx).row_ref(grid_row, cx);
        Some((row, column as u32))
    }

    /// Enter, F2 or a double click: edit the selected cell.
    pub fn start_edit(
        &mut self,
        seed: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start(EditAction::Edit { seed }, window, cx);
    }

    pub fn set_cell_null(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start(EditAction::SetNull, window, cx);
    }

    fn start(&mut self, action: EditAction, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_editing() {
            return;
        }
        let browse = self.browse;
        if !self.state.read(cx).browse_can_edit(browse) {
            return;
        }
        let Some((row, column)) = self.selected_target(cx) else {
            return;
        };
        let Some(model) = self.state.read(cx).browse(browse).cloned() else {
            return;
        };
        if let Some(reason) = model.column_read_only_reason(column) {
            self.notice(reason, cx);
            return;
        }
        if action == EditAction::SetNull && model.column_nullable(column) == Some(false) {
            self.notice(crate::i18n::text("browse.does_not_accept_null"), cx);
            return;
        }
        match row {
            RowRef::New(_) => {
                let initial = model
                    .staging
                    .value(row, column)
                    .map(edit_text)
                    .unwrap_or_default();
                let target = EditTarget {
                    row,
                    column,
                    initial,
                    originals: None,
                };
                self.run_action(action, target, window, cx);
            }
            RowRef::Loaded(index) => {
                if model.staging.is_deleted(index) {
                    return;
                }
                let Some(originals) = model.staging.originals(index) else {
                    self.fetch_row(index, column, action, cx);
                    return;
                };
                let originals = originals.to_vec();
                self.begin_loaded(action, index, column, originals, window, cx);
            }
        }
    }

    /// Loads the whole row: the grid only holds shortened text (docs/PROJECT.md 13.3).
    fn fetch_row(&mut self, row: u64, column: u32, action: EditAction, cx: &mut Context<Self>) {
        let Some((result, _)) = &self.table else {
            return;
        };
        let command = Command::FetchRows {
            result: *result,
            start: row,
            count: 1,
            whole: true,
        };
        self.pending_fetch = Some(PendingEdit {
            row,
            column,
            action,
        });
        self.sync_load_hold(cx);
        client::dispatch(&self.sink, &self.state, vec![command], cx);
    }

    /// Takes the window of a `FetchRows` if it is the row an edit waits for.
    pub(super) fn take_fetched_row(
        &mut self,
        start: u64,
        rows: &[Vec<Value>],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let waiting = self
            .pending_fetch
            .as_ref()
            .is_some_and(|pending| pending.row == start);
        let [values] = rows else {
            return false;
        };
        if !waiting {
            return false;
        }
        let Some(pending) = self.pending_fetch.take() else {
            return false;
        };
        let originals = original_row(values);
        self.begin_loaded(
            pending.action,
            pending.row,
            pending.column,
            originals,
            window,
            cx,
        );
        self.sync_load_hold(cx);
        true
    }

    fn begin_loaded(
        &mut self,
        action: EditAction,
        row: u64,
        column: u32,
        originals: Vec<Option<EditValue>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Some(original)) = originals.get(column as usize).cloned() else {
            self.notice(crate::i18n::text("browse.binary_edit"), cx);
            return;
        };
        let row_ref = RowRef::Loaded(row);
        let current = self
            .state
            .read(cx)
            .browse(self.browse)
            .and_then(|model| model.staging.value(row_ref, column).cloned())
            .unwrap_or(original);
        let target = EditTarget {
            row: row_ref,
            column,
            initial: edit_text(&current),
            originals: Some(originals),
        };
        self.run_action(action, target, window, cx);
    }

    fn run_action(
        &mut self,
        action: EditAction,
        target: EditTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            EditAction::Edit { seed } => self.open_editor(target, seed, window, cx),
            EditAction::SetNull => {
                let EditTarget {
                    row,
                    column,
                    originals,
                    ..
                } = target;
                self.stage(row, column, EditValue::Null, originals.as_deref(), cx);
            }
        }
    }

    fn open_editor(
        &mut self,
        target: EditTarget,
        seed: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, table)) = self.table.clone() else {
            return;
        };
        let EditTarget {
            row,
            column,
            initial,
            originals,
        } = target;
        let shown = seed.clone().unwrap_or_else(|| initial.clone());
        let input = cx.new(|cx| TextareaState::new(window, cx).submit_on_enter(true).rows(1));
        let end = shown.len();
        input.update(cx, |input, cx| {
            input.set_value(shown, window, cx);
            input.set_selected_range(end..end, cx);
        });
        let events = cx.subscribe_in(
            &input,
            window,
            |panel, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => panel.commit_edit(window, cx),
                InputEvent::Blur => {
                    panel.stage_open_edit(cx);
                }
                InputEvent::Change => {
                    if let Some(editor) = panel.editor.as_mut() {
                        editor.touched = true;
                    }
                }
                _ => {}
            },
        );
        let touched = seed.is_some();
        let grid_row = table.read(cx).delegate(cx).grid_row(row, cx);
        let editor = (grid_row, column as usize, input.clone());
        table.update(cx, |table, cx| {
            table.update_delegate(cx, |delegate, _| delegate.set_editor(Some(editor)));
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        self.editor = Some(CellEditor {
            row,
            column,
            input,
            initial,
            originals,
            touched,
            _subscriptions: vec![events],
        });
        self.sync_load_hold(cx);
        cx.notify();
    }

    fn close_editor(&mut self, cx: &mut Context<Self>) -> Option<CellEditor> {
        let editor = self.editor.take()?;
        if let Some((_, table)) = &self.table {
            table.update(cx, |table, cx| {
                table.update_delegate(cx, |delegate, _| delegate.set_editor(None));
            });
        }
        self.sync_load_hold(cx);
        Some(editor)
    }

    /// Enter, or an action on the grid: stages the open field and gives the grid the
    /// keyboard.
    pub fn commit_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stage_open_edit(cx) {
            self.focus(window, cx);
        }
    }

    /// The text of the open field becomes a staged change, unless nothing was typed. Says
    /// whether a field was open.
    ///
    /// @NOTE: it leaves the keyboard alone, because whatever took it from the field, such as
    /// the search box, is about to be typed in.
    fn stage_open_edit(&mut self, cx: &mut Context<Self>) -> bool {
        self.drop_pending_fetch(cx);
        let Some(editor) = self.close_editor(cx) else {
            return false;
        };
        let text = editor.input.read(cx).value().to_string();
        if editor.touched || text != editor.initial {
            let value = EditValue::Text(text);
            self.stage(
                editor.row,
                editor.column,
                value,
                editor.originals.as_deref(),
                cx,
            );
        }
        true
    }

    /// Escape: the field goes away and the cell is as it was.
    pub fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_pending_fetch(cx);
        if self.close_editor(cx).is_some() {
            self.focus(window, cx);
        }
    }

    fn drop_pending_fetch(&mut self, cx: &mut Context<Self>) {
        if self.pending_fetch.take().is_some() {
            self.sync_load_hold(cx);
        }
    }

    fn stage(
        &mut self,
        row: RowRef,
        column: u32,
        value: EditValue,
        originals: Option<&[Option<EditValue>]>,
        cx: &mut Context<Self>,
    ) {
        let browse = self.browse;
        self.state.update(cx, |state, cx| {
            match (row, originals) {
                (RowRef::New(index), _) => state.stage_new_cell(browse, index, column, value),
                (RowRef::Loaded(index), Some(originals)) => {
                    state.stage_loaded_cell(browse, index, originals, column, value);
                }
                (RowRef::Loaded(_), None) => {}
            }
            cx.notify();
        });
    }

    /// Puts a cell of a new row back to its database default.
    pub fn set_cell_default(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(window, cx);
        let Some((row, column)) = self.selected_target(cx) else {
            return;
        };
        if !matches!(row, RowRef::New(_)) {
            self.notice(crate::i18n::text("browse.default_new_rows"), cx);
            return;
        }
        self.stage(row, column, EditValue::Default, None, cx);
    }

    pub fn add_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(window, cx);
        let browse = self.browse;
        let added = self.state.update(cx, |state, cx| {
            cx.notify();
            state.add_browse_row(browse)
        });
        let Some(index) = added else {
            return;
        };
        let first_column = self.first_editable_column(cx).unwrap_or(0);
        let Some((_, table)) = &self.table else {
            return;
        };
        table.update(cx, |table, cx| {
            table.set_selected_cell(index, first_column, cx);
            table.scroll_to_row(index, cx);
        });
        self.focus(window, cx);
    }

    fn first_editable_column(&self, cx: &Context<Self>) -> Option<usize> {
        let model = self.state.read(cx).browse(self.browse)?;
        let count = model.info.as_ref()?.columns.len();
        (0..count).find(|column| model.column_read_only_reason(*column as u32).is_none())
    }

    pub fn delete_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(window, cx);
        self.remove_selected_row(cx, |state, browse, row| {
            state.delete_browse_row(browse, row)
        });
    }

    pub fn revert_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(window, cx);
        self.remove_selected_row(cx, |state, browse, row| {
            state.revert_browse_row(browse, row)
        });
    }

    /// Runs `intent` on the selected row. A new row is gone afterwards, so the selection
    /// goes too: it would otherwise land on the row that moved into its place.
    fn remove_selected_row(
        &mut self,
        cx: &mut Context<Self>,
        intent: impl FnOnce(&mut UiState, BrowseId, RowRef),
    ) {
        let Some((row, _)) = self.selected_target(cx) else {
            return;
        };
        let browse = self.browse;
        let new_row_removed = self.state.update(cx, |state, cx| {
            let before = state.staged_change_count(browse);
            intent(state, browse, row);
            cx.notify();
            matches!(row, RowRef::New(_)) && state.staged_change_count(browse) < before
        });
        if let Some((_, table)) = &self.table
            && new_row_removed
        {
            table.update(cx, |table, cx| table.clear_selection(cx));
        }
    }

    pub fn discard_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_edit(window, cx);
        let browse = self.browse;
        self.state.update(cx, |state, cx| {
            state.discard_browse_changes(browse);
            cx.notify();
        });
    }

    /// Ctrl+S: the staged changes go to the Core as one transaction (docs/PROJECT.md 13.9). Where the connection confirms writes, the SQL preview
    /// is the question, so this opens it (docs/PROJECT.md 16.3).
    pub fn apply_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirms_writes(cx) {
            self.preview_changes(window, cx);
            return;
        }
        self.commit_edit(window, cx);
        self.send_changes(false, cx);
    }

    /// The preview's own button, which is the agreement to write.
    pub(super) fn apply_previewed(&mut self, cx: &mut Context<Self>) {
        self.send_changes(true, cx);
    }

    pub(super) fn confirms_writes(&self, cx: &App) -> bool {
        let state = self.state.read(cx);
        state
            .browse(self.browse)
            .and_then(|model| state.connections.get(model.connection))
            .is_some_and(|connection| connection.settings.confirm_writes)
    }

    fn send_changes(&mut self, confirmed: bool, cx: &mut Context<Self>) {
        let browse = self.browse;
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            if confirmed {
                state.apply_confirmed_browse_changes(browse)
            } else {
                state.apply_browse_changes(browse)
            }
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    pub fn preview_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(window, cx);
        let browse = self.browse;
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.preview_browse_changes(browse)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }
}
