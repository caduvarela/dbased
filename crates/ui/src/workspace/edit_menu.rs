//! What the clipboard and history entries of the Edit menu would act on: whatever had the
//! keyboard when the menu opened.

use gpui::{App, Entity, FocusHandle, Focusable as _, Window};
use gpui_component::{WindowExt as _, input::AnyInputState};

use super::Workspace;
use crate::{grid::Grid, grid_copy::copy_as_entries, menus::EntryState, registry::ActionId};

#[derive(Debug, Clone, Copy, Default)]
pub struct EditTargets {
    history: bool,
    cut: bool,
    copy: bool,
    paste: bool,
    select_all: bool,
    /// The SQL editor has the keyboard.
    find: bool,
    /// A grid with a selection has the keyboard.
    grid: bool,
    /// And that selection is of one column.
    one_column: bool,
}

impl EditTargets {
    /// Whether the entry applies, or `None` for an action that is not about editing text.
    pub fn allows(self, id: ActionId) -> Option<bool> {
        match id {
            ActionId::Undo | ActionId::Redo => Some(self.history),
            ActionId::Cut => Some(self.cut),
            ActionId::Copy => Some(self.copy),
            ActionId::Paste => Some(self.paste),
            ActionId::SelectAll => Some(self.select_all),
            ActionId::Find => Some(self.find),
            // @NOTE: otherwise these act on the grid on screen, as from the palette.
            ActionId::SelectRows
            | ActionId::SelectColumns
            | ActionId::CopyAs
            | ActionId::CopyWithHeaders
            | ActionId::CopyAsCsv
            | ActionId::CopyAsJson
            | ActionId::CopyAsMarkdown
            | ActionId::CopyAsInsert => self.grid.then_some(true),
            ActionId::CopyAsInList => self.grid.then_some(self.one_column),
            _ => None,
        }
    }
}

impl Workspace {
    pub(crate) fn edit_targets(&self, window: &mut Window, cx: &mut App) -> EditTargets {
        if let Some(input) = window.focused_input(cx) {
            return input_targets(&input, cx);
        }
        let focused = window.focused(cx);
        let Some(focused) = focused else {
            return EditTargets::default();
        };
        let table = self.focused_grid(&focused, cx);
        let columns = table
            .as_ref()
            .map_or(0, |table| selected_columns(table, cx));
        let mut lists = self.all_details(cx);
        let in_list = lists.any(|details| details.read(cx).has_cell(&focused, cx));
        EditTargets {
            copy: columns > 0 || in_list,
            // @NOTE: the library's table selects no more than one of anything.
            select_all: table.is_some() && !cfg!(feature = "table-grid"),
            grid: columns > 0,
            one_column: columns == 1,
            ..EditTargets::default()
        }
    }

    fn focused_grid(&self, focused: &FocusHandle, cx: &App) -> Option<Entity<Grid>> {
        let results = self
            .results
            .iter()
            .filter_map(|panel| panel.read(cx).table());
        let browses = self
            .browses
            .iter()
            .filter_map(|panel| panel.read(cx).table());
        results
            .chain(browses)
            .find(|table| table.focus_handle(cx) == *focused)
            .cloned()
    }

    /// The entries of `Copy As`, for the grid that has the keyboard or else the one on screen.
    pub(crate) fn copy_as_states(&self, focused: FocusHandle, cx: &App) -> Vec<EntryState> {
        let table = self
            .focused_grid(&focused, cx)
            .or_else(|| self.grid_on_screen(cx));
        let Some(table) = table else {
            return Vec::new();
        };
        let grid = table.read(cx);
        copy_as_entries(&grid.selection(cx), grid.delegate(cx).extent(cx))
    }
}

fn selected_columns(table: &Entity<Grid>, cx: &App) -> usize {
    let grid = table.read(cx);
    grid.selection(cx)
        .column_count(grid.delegate(cx).extent(cx))
}

fn input_targets(input: &AnyInputState, cx: &App) -> EditTargets {
    let capabilities = match input {
        AnyInputState::Input(state) => state.read(cx).context_menu_capabilities(),
        AnyInputState::Textarea(state) => state.read(cx).context_menu_capabilities(),
        AnyInputState::Editor(state) => state.read(cx).context_menu_capabilities(),
        AnyInputState::Otp(_) => return EditTargets::default(),
    };
    let editable = capabilities.is_editable();
    let clipboard_text = cx.read_from_clipboard().and_then(|item| item.text());
    EditTargets {
        // @NOTE: the input does not say whether it has something to undo.
        history: editable,
        cut: editable && capabilities.is_copyable(),
        copy: capabilities.is_copyable(),
        paste: editable && clipboard_text.is_some(),
        select_all: !input.value(cx).is_empty(),
        find: matches!(input, AnyInputState::Editor(_)),
        ..EditTargets::default()
    }
}
