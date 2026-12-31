//! What a tab holds for the saved session, and filling a restored editor when it is first
//! shown (docs/PROJECT.md 18.4).

use std::{ops::Range, sync::Arc};

use dbased_commands::SavedTabId;
use gpui::{App, Context, Pixels, Point, Window, point, px};
use gpui_component::{Rope, RopeExt as _, input::EditorState};

use super::{EditorPanel, EditorPanelEvent};

/// A tab's text without copying it: making a string of it is left to whoever saves it.
#[derive(Debug, Clone)]
pub enum TabText {
    Typed(Rope),
    Restored(Arc<str>),
}

impl TabText {
    pub fn len(&self) -> usize {
        match self {
            Self::Typed(text) => text.len(),
            Self::Restored(text) => text.len(),
        }
    }

    pub fn is_blank(&self) -> bool {
        match self {
            Self::Typed(text) => text.chars().all(char::is_whitespace),
            Self::Restored(text) => text.trim().is_empty(),
        }
    }

    pub fn to_shared(&self) -> Arc<str> {
        match self {
            Self::Typed(text) => text.to_string().into(),
            Self::Restored(text) => text.clone(),
        }
    }
}

/// Where the cursor, the other end of the selection and the view were.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EditorView {
    pub anchor: usize,
    pub cursor: usize,
    pub scroll: (f32, f32),
}

/// What the view looked like when the session was last told about it.
pub(super) type SeenView = (Range<usize>, usize, Point<Pixels>);

pub(super) fn view_of(editor: &EditorState) -> SeenView {
    (
        editor.selected_range(),
        editor.cursor(),
        editor.scroll_offset(),
    )
}

impl EditorPanel {
    pub fn saved_tab(&self) -> SavedTabId {
        self.saved_tab
    }

    pub fn tab_text(&self, cx: &App) -> TabText {
        match &self.unfilled {
            Some((text, _)) => TabText::Restored(text.clone()),
            None => TabText::Typed(self.editor.read(cx).text().clone()),
        }
    }

    pub fn editor_view(&self, cx: &App) -> EditorView {
        if let Some((_, view)) = &self.unfilled {
            return *view;
        }
        let editor = self.editor.read(cx);
        let selection = editor.selected_range();
        let cursor = editor.cursor();
        let anchor = if cursor == selection.start {
            selection.end
        } else {
            selection.start
        };
        let scroll = editor.scroll_offset();
        EditorView {
            anchor,
            cursor,
            scroll: (scroll.x.as_f32(), scroll.y.as_f32()),
        }
    }

    pub fn is_oversized(&self) -> bool {
        self.oversized
    }

    /// Holds `text` until the tab is first shown, so that restoring many stays quick.
    pub fn restore_content(&mut self, text: Arc<str>, view: EditorView, cx: &mut Context<Self>) {
        self.oversized = text.len() > self.state.read(cx).limits.saved_tab_bytes();
        self.unfilled = Some((text, view));
        cx.notify();
    }

    /// Scrolls to the cursor once the text is on screen; only then is it known where.
    pub fn reveal_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor.clone();
        cx.on_next_frame(window, move |panel, window, cx| {
            // @NOTE: the next frame fills and lays out the text, the one after can scroll.
            panel.fill(window, cx);
            cx.on_next_frame(window, move |_, window, cx| {
                editor.update(cx, |editor, cx| {
                    let position = editor.text().offset_to_position(editor.cursor());
                    editor.set_cursor_position(position, window, cx);
                });
            });
        });
    }

    #[cfg(test)]
    pub fn is_filled(&self) -> bool {
        self.unfilled.is_none()
    }

    pub(super) fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((text, view)) = self.unfilled.take() else {
            return;
        };
        self.adopt_indentation(&text, cx);
        self.editor.update(cx, |editor, cx| {
            editor.set_value(text.to_string(), window, cx);
            let length = editor.text().len();
            let (anchor, cursor) = (view.anchor.min(length), view.cursor.min(length));
            let selection = anchor.min(cursor)..anchor.max(cursor);
            editor.set_selected_range_with_direction(selection, cursor < anchor, cx);
            editor.set_scroll_offset(point(px(view.scroll.0), px(view.scroll.1)), cx);
        });
        self.color_parameters(cx);
    }

    /// Tells the workspace that the text changed.
    pub(super) fn text_was_edited(&mut self, cx: &mut Context<Self>) {
        let limit = self.state.read(cx).limits.saved_tab_bytes();
        let oversized = self.editor.read(cx).text().len() > limit;
        if oversized != self.oversized {
            self.oversized = oversized;
            cx.notify();
        }
        self.color_parameters(cx);
        cx.emit(EditorPanelEvent::Edited);
    }

    /// Tells the workspace when the cursor, selection or scroll moved.
    pub(super) fn follow_view(&mut self, cx: &mut Context<Self>) {
        let view = view_of(self.editor.read(cx));
        if view != self.seen_view {
            self.seen_view = view;
            cx.emit(EditorPanelEvent::Moved);
        }
    }
}
