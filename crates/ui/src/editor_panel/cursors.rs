//! Several cursors (docs/PROJECT.md Part 30): the four commands, and what the number of
//! cursors changes around the editor.

use dbased_commands::LimitKey;
use gpui::{Context, Pixels, Window, px};
use gpui_component::input::{GutterColumn, GutterDecorationCollection};

use super::EditorPanel;
use crate::{
    actions::{SEVERAL_CURSORS_CONTEXT, SQL_EDITOR_CONTEXT},
    state::{
        format_count,
        occurrences::{Occurrences, Outcome, Selected},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorCommand {
    SelectNext,
    Skip,
    UndoLast,
    SelectAll,
}

/// What the library binds to "Replace".
const REPLACE_KEYS: &str = if cfg!(target_os = "macos") {
    "Cmd+Shift+F"
} else {
    "Ctrl+H"
};

// @NOTE: the library's widths of its fold column and of the gap it adds to a strip of
// marks; a test checks that the text does not move.
const FOLD_COLUMN: Pixels = px(18.);
const STRIP_GAP: Pixels = px(4.);

#[derive(Default)]
pub(super) struct Cursors {
    occurrences: Occurrences,
    /// As last seen; zero before the editor was looked at.
    count: usize,
    /// An empty strip that keeps the room of the fold column while folding is off.
    fold_room: Option<GutterDecorationCollection>,
}

impl EditorPanel {
    pub fn cursor_count(&self) -> usize {
        self.cursors.count
    }

    pub(super) fn has_several_cursors(&self, cx: &gpui::App) -> bool {
        self.editor.read(cx).selections().len() > 1
    }

    pub(super) fn key_context(&self) -> String {
        if self.cursors.count > 1 {
            return format!("{SQL_EDITOR_CONTEXT} {SEVERAL_CURSORS_CONTEXT}");
        }
        SQL_EDITOR_CONTEXT.to_string()
    }

    /// Whether Run Current takes the selected text rather than the statement at the cursor.
    pub(super) fn selection_is_to_run(&self, cx: &gpui::App) -> bool {
        let selections = self.editor.read(cx).selections();
        selections.len() == 1 && !self.cursors.occurrences.selected_a_word(&selections)
    }

    /// To be called on every edit.
    pub(super) fn forget_occurrences(&mut self) {
        self.cursors.occurrences.forget();
    }

    pub fn run_cursor_command(
        &mut self,
        command: CursorCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.takes_cursor_command(window, cx) {
            return;
        }
        self.close_suggestions(cx);
        let limit = self.state.read(cx).limits.count(LimitKey::Cursors);
        let editor = self.editor.read(cx);
        let (text, now) = (editor.value(), editor.selections());
        let occurrences = &mut self.cursors.occurrences;
        let outcome = match command {
            CursorCommand::SelectNext => occurrences.next(&text, &now, limit),
            CursorCommand::Skip => occurrences.skip(&text, &now, limit),
            CursorCommand::UndoLast => occurrences.undo_last(&now),
            CursorCommand::SelectAll => occurrences.all(&text, &now, limit),
        };
        match outcome {
            Outcome::Select(selections) => self.show_selections(selections, cx),
            Outcome::TooMany { found, limit } => self.tell_too_many(found, limit, cx),
            Outcome::Nothing => {}
        }
    }

    /// Not from the search field of the editor, nor from another control of the tab. The
    /// palette and the menus give the keyboard back to the text.
    fn takes_cursor_command(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.is_focused(window, cx) {
            return true;
        }
        if self.focus_handle.contains_focused(window, cx) {
            return false;
        }
        self.focus(window, cx);
        true
    }

    /// Applies them and shows the one just taken; with none, the view stays where it is.
    fn show_selections(&mut self, selections: Vec<Selected>, cx: &mut Context<Self>) {
        let newest = self.cursors.occurrences.newest();
        self.editor.update(cx, |editor, cx| {
            let scrolled = editor.scroll_offset();
            let at = newest
                .as_ref()
                .and_then(|newest| selections.iter().position(|(range, _)| range == newest));
            match at {
                // @NOTE: the view follows the first selection set, or the one added.
                Some(at) if at > 0 => {
                    let mut others = selections;
                    let (range, _) = others.remove(at);
                    editor.set_selections(others, cx);
                    editor.add_selection(range, cx);
                }
                _ => editor.set_selections(selections, cx),
            }
            if newest.is_none() {
                editor.set_scroll_offset(scrolled, cx);
            }
        });
        let shown = self.editor.read(cx).selections();
        self.cursors.occurrences.applied(shown);
    }

    fn tell_too_many(&mut self, found: usize, limit: usize, cx: &mut Context<Self>) {
        let message = tr!(
            "cursors.too_many",
            count = format_count(found as u64),
            limit = format_count(limit as u64),
            keys = REPLACE_KEYS
        );
        self.state.update(cx, |state, cx| {
            state.raise_notice(message);
            cx.notify();
        });
    }

    /// Runs when the editor changes: a new number of cursors is shown, and folding is off
    /// while there are several.
    // @NOTE: the library looks for blocks to fold once per cursor on each edit, and no
    // cursor may hide in a closed one. Blocks edited meanwhile get their fold mark back at
    // the next edit of their lines: asking sooner takes a new highlighter, a long frame.
    pub(super) fn follow_cursors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.editor.read(cx).selections().len();
        if count == self.cursors.count {
            return;
        }
        let was_several = self.cursors.count > 1;
        self.cursors.count = count;
        if was_several != (count > 1) {
            self.set_folding(count <= 1, window, cx);
        }
        cx.notify();
        let state = self.state.clone();
        cx.defer(move |cx| state.update(cx, |_, cx| cx.notify()));
    }

    fn set_folding(&mut self, folding: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(room) = self.cursors.fold_room.take() {
            room.dispose(cx);
        }
        self.cursors.fold_room = self.editor.update(cx, |editor, cx| {
            editor.set_folding(folding, window, cx);
            if folding {
                editor.set_gutter_order([], cx);
                return None;
            }
            // @NOTE: the strip takes the place of the fold column, next to the text.
            editor.set_gutter_order([GutterColumn::Decorations], cx);
            editor.set_gutter_decorations_width(FOLD_COLUMN - STRIP_GAP, cx);
            Some(editor.create_gutter_decorations_collection(Vec::new(), cx))
        });
    }
}
