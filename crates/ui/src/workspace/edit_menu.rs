//! What the clipboard and history entries of the Edit menu would act on: whatever had the
//! keyboard when the menu opened.

use gpui::{App, FocusHandle, Focusable as _, Window};
use gpui_component::{WindowExt as _, input::AnyInputState};

use super::Workspace;
use crate::registry::ActionId;

#[derive(Debug, Clone, Copy, Default)]
pub struct EditTargets {
    history: bool,
    cut: bool,
    copy: bool,
    paste: bool,
    select_all: bool,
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
        EditTargets {
            copy: focused.is_some_and(|focused| self.grid_has_cell(&focused, cx)),
            ..EditTargets::default()
        }
    }

    fn grid_has_cell(&self, focused: &FocusHandle, cx: &App) -> bool {
        let results = self
            .results
            .iter()
            .filter_map(|panel| panel.read(cx).table());
        let browses = self
            .browses
            .iter()
            .filter_map(|panel| panel.read(cx).table());
        let in_grid = results.chain(browses).any(|table| {
            table.focus_handle(cx) == *focused && table.read(cx).selected_cell().is_some()
        });
        let mut lists = self.browses.iter().map(|panel| panel.read(cx).details());
        in_grid || lists.any(|details| details.read(cx).has_cell(focused, cx))
    }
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
    }
}
