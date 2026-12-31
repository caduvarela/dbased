//! The autocomplete popup under the editor's word (docs/PROJECT.md 15.1, 15.7). Ours, not
//! the upstream menu, so that it opens in the frame of the edit and only takes keys the user
//! can predict. Focus never leaves the editor.

use dbased_commands::LimitKey;
use std::ops::Range;

use gpui::{
    Anchor, App, Bounds, Context, Div, EntityInputHandler as _, Focusable as _, FontWeight,
    HighlightStyle, InteractiveElement as _, IntoElement, KeystrokeEvent, MouseButton,
    ParentElement as _, Pixels, Point, ScrollStrategy, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledText, UniformListScrollHandle, Window,
    anchored, deferred, div, point, prelude::FluentBuilder as _, px, uniform_list,
};
use gpui_component::{
    ActiveTheme as _, Icon, Sizable as _, h_flex,
    input::{EditorState, InputEditsEvent, Paste, Redo, RopeExt as _, Undo},
    v_flex,
};
use gpui_kit_assets::IconName;

use super::EditorPanel;
use crate::{
    actions::{
        AcceptHighlightedSuggestion, AcceptSuggestion, CloseSuggestions, NextSuggestion,
        PreviousSuggestion, SUGGESTING_CONTEXT, SUGGESTING_REASON_CONTEXT, SuggestNames,
    },
    client,
    icons::with_hint,
    look,
    state::suggest::{Cursor, RowKind, SuggestionRow, Suggestions},
};

const WIDTH: f32 = 420.0;
const MARGIN: f32 = 4.0;

/// The popup while it is open.
pub(super) struct Popup {
    suggestions: Suggestions,
    highlighted: Option<usize>,
    /// Where the cursor was and how long the text was when this was computed, to tell a
    /// move of the cursor from an edit.
    cursor: usize,
    length: usize,
    /// The word's bounds when the popup opened, which it stays under.
    anchor: Bounds<Pixels>,
    scroll_at_open: Point<Pixels>,
    above: bool,
    scroll: UniformListScrollHandle,
    /// Opened by `Ctrl+Space`, so it keeps offering what only a request gets.
    asked: bool,
    /// An input method is composing, and the keys are its own.
    composing: bool,
}

impl Popup {
    fn has_rows(&self) -> bool {
        !self.suggestions.rows.is_empty()
    }

    fn highlight(&mut self, row: usize) {
        self.highlighted = Some(row);
        self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
    }
}

/// The word's place on screen as last painted. What was typed since has no place yet, so the
/// closest painted character before it on the line stands in.
fn word_bounds(editor: &EditorState, start: usize) -> Option<Bounds<Pixels>> {
    let text = editor.text().to_string();
    let line_start = text.get(..start)?.rfind('\n').map_or(0, |found| found + 1);
    let painted = std::iter::once(start).chain(
        text.get(line_start..start)?
            .char_indices()
            .rev()
            .map(|(offset, _)| line_start + offset),
    );
    painted
        .into_iter()
        .find_map(|offset| editor.range_to_bounds(&(offset..offset)))
}

impl EditorPanel {
    /// Shows `suggestions` for the editor as it is now, replacing what the popup shows. The
    /// popup keeps its place while it is about the same word.
    pub fn present(&mut self, suggestions: Suggestions, cx: &mut Context<Self>) {
        let asked = self.popup.as_ref().is_some_and(|popup| popup.asked);
        if suggestions.rows.is_empty() && suggestions.status.is_none() {
            self.close_suggestions(cx);
            return;
        }
        let editor = self.editor.read(cx);
        let (cursor, length) = (editor.cursor(), editor.text().len());
        let same_word = self
            .popup
            .as_ref()
            .filter(|popup| popup.suggestions.word.start == suggestions.word.start);
        let placed = match same_word {
            Some(popup) => Some((popup.anchor, popup.scroll_at_open, Some(popup.above))),
            None => word_bounds(editor, suggestions.word.start)
                .map(|anchor| (anchor, editor.scroll_offset(), None)),
        };
        let Some((anchor, scroll_at_open, above)) = placed else {
            self.close_suggestions(cx);
            return;
        };
        let highlighted = suggestions.highlighted;
        let mut popup = Popup {
            suggestions,
            highlighted: None,
            cursor,
            length,
            anchor,
            scroll_at_open,
            above: above.unwrap_or(false),
            scroll: UniformListScrollHandle::new(),
            asked,
            composing: false,
        };
        if let Some(row) = highlighted {
            popup.highlight(row);
        }
        // @NOTE: the side needs the window, which only drawing has, so it is chosen there once.
        self.side_is_chosen = above.is_some();
        self.popup = Some(popup);
        cx.notify();
    }

    /// Adds what arrived while the popup was open below what it shows, so nothing moves under
    /// the user's hand (15.5).
    pub fn present_late(&mut self, mut late: Suggestions, cx: &mut Context<Self>) {
        let Some(popup) = self.popup.as_mut() else {
            return;
        };
        if popup.suggestions.word != late.word {
            return;
        }
        let shown = &mut popup.suggestions;
        late.rows.retain(|row| {
            !shown
                .rows
                .iter()
                .any(|kept| kept.insert == row.insert && kept.detail == row.detail)
        });
        shown.rows.append(&mut late.rows);
        shown.status = late.status;
        if shown.rows.is_empty() && shown.status.is_none() {
            self.popup = None;
        }
        cx.notify();
    }

    /// Computes the suggestions for the editor as it is, asking for what they turn out to
    /// need. `None` when the tab has no connection. `retry` is for the user's own request only:
    /// a failure that asked again by itself would loop.
    fn compute(&mut self, asked: bool, retry: bool, cx: &mut Context<Self>) -> Option<Suggestions> {
        let tab = self.tab;
        let mut commands: Vec<_> = self
            .state
            .update(cx, |state, _| state.load_names_for(tab, retry))
            .into_iter()
            .collect();
        let editor = self.editor.read(cx);
        let script = editor.value();
        let cursor = Cursor {
            script: &script,
            offset: editor.cursor(),
            asked,
        };
        let found = self
            .state
            .read(cx)
            .suggestions(tab, cursor, &mut self.statement_start);
        if let Some(found) = &found {
            commands.extend(self.state.update(cx, |state, _| {
                state.fetch_for_suggestions(tab, found, retry)
            }));
        }
        client::dispatch(&self.sink, &self.state, commands, cx);
        found
    }

    /// Brings the popup up to date with the text, opening it if `may_open`.
    fn refresh_suggestions(&mut self, may_open: bool, cx: &mut Context<Self>) {
        let asked = self.popup.as_ref().is_some_and(|popup| popup.asked);
        let Some(found) = self.compute(asked, false, cx) else {
            self.close_suggestions(cx);
            return;
        };
        if self.dismissed_word != Some(found.word.start) {
            self.dismissed_word = None;
        }
        let dismissed = self.dismissed_word.is_some();
        if self.popup.is_some() {
            // @NOTE: an open one stays for as long as it has something to say.
            if found.rows.is_empty() && !found.opens {
                self.close_suggestions(cx);
            } else {
                self.present(found, cx);
            }
        } else if may_open && found.opens && !dismissed {
            self.present(found, cx);
        }
    }

    /// Runs on every edit, in the same flush, so the popup is drawn with the text.
    pub(super) fn on_edits(
        &mut self,
        event: &InputEditsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let quiet = std::mem::take(&mut self.quiet_edit);
        // @NOTE: a schema or an alias was accepted: the popup goes on with its content.
        let continued = std::mem::take(&mut self.open_after_accept);
        let typed = match event.edits() {
            [(edit, text)] => {
                let inserted = text.slice(edit.start_byte..edit.new_end_byte);
                inserted.chars().count() == 1
            }
            _ => false,
        };
        let composing = self.editor.update(cx, |editor, cx| {
            editor.marked_text_range(window, cx).is_some()
        });
        let may_open = continued || (typed && !quiet && !self.has_several_cursors(cx));
        self.forget_occurrences(cx);
        self.refresh_suggestions(may_open, cx);
        if let Some(popup) = self.popup.as_mut() {
            popup.composing = composing;
        }
    }

    /// `Ctrl+Space`: opens for the word at the cursor, even an empty one.
    pub(super) fn ask_for_suggestions(&mut self, cx: &mut Context<Self>) {
        if self.popup.as_ref().is_some_and(Popup::has_rows) {
            return;
        }
        // @NOTE: accepting replaces one word, so several cursors become one.
        self.editor.update(cx, |editor, cx| {
            let cursor = editor.cursor();
            editor.set_selected_range(cursor..cursor, cx);
        });
        self.dismissed_word = None;
        self.popup = None;
        let Some(found) = self.compute(true, true, cx) else {
            return;
        };
        self.present(found, cx);
        if let Some(popup) = self.popup.as_mut() {
            popup.asked = true;
        }
    }

    /// Adds what has arrived since the popup was computed.
    pub(super) fn refresh_late_suggestions(&mut self, cx: &mut Context<Self>) {
        let revision = self.state.read(cx).suggestion_revision();
        if std::mem::replace(&mut self.seen_revision, revision) == revision {
            return;
        }
        let Some(asked) = self.popup.as_ref().map(|popup| popup.asked) else {
            return;
        };
        if let Some(found) = self.compute(asked, false, cx) {
            self.present_late(found, cx);
        }
    }

    pub(super) fn close_suggestions(&mut self, cx: &mut Context<Self>) {
        if self.popup.take().is_some() {
            cx.notify();
        }
    }

    /// Closes it when the cursor left the word or the editor has a selection (15.1).
    pub(super) fn follow_cursor(&mut self, cx: &mut Context<Self>) {
        let Some(popup) = self.popup.as_ref() else {
            return;
        };
        let editor = self.editor.read(cx);
        let selected = !editor.selected_range().is_empty() || self.has_several_cursors(cx);
        let cursor = editor.cursor();
        // @NOTE: a new length means an edit, which its own handler answers.
        let moved = editor.text().len() == popup.length && cursor != popup.cursor;
        let word: &Range<usize> = &popup.suggestions.word;
        let left = moved && !(word.start..=word.end).contains(&cursor);
        if selected || left {
            self.close_suggestions(cx);
        } else if moved {
            // @NOTE: only what is before the cursor is matched.
            self.refresh_suggestions(false, cx);
        }
    }

    /// A shortcut closes the popup and then does what it does.
    pub(super) fn close_on_shortcut(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.editor.read(cx).focus_handle(cx).is_focused(window) {
            return;
        }
        // @NOTE: a new keystroke: whatever edit follows is its own.
        self.quiet_edit = false;
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        let shortcut = modifiers.control || modifiers.alt || modifiers.platform;
        // @NOTE: deleting updates the popup, and these two ask for it.
        let keeps = matches!(
            keystroke.key.as_str(),
            "backspace" | "delete" | "space" | "i"
        );
        if shortcut && !keeps {
            self.close_suggestions(cx);
        }
    }

    fn accept(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(popup) = self.popup.take() else {
            return;
        };
        cx.notify();
        let Some(row) = popup.suggestions.rows.get(row) else {
            return;
        };
        let word = popup.suggestions.word.clone();
        if self.editor.read(cx).text().len() != popup.length {
            return;
        }
        let continues = row.insert.ends_with('.');
        self.quiet_edit = true;
        self.editor.update(cx, |editor, cx| {
            let text = editor.text();
            let utf16 =
                text.offset_to_offset_utf16(word.start)..text.offset_to_offset_utf16(word.end);
            // @NOTE: the moves before and after end the undo steps around this one, so the
            // accepted name neither merges with the typing before it nor with what follows.
            let cursor = editor.cursor();
            editor.set_selected_range(cursor..cursor, cx);
            editor.replace_text_in_range(Some(utf16), &row.insert, window, cx);
            let end = word.start + row.insert.len();
            editor.set_selected_range(end..end, cx);
        });
        if continues {
            self.open_after_accept = true;
        }
    }

    fn accept_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let row = self.popup.as_ref().and_then(|popup| popup.highlighted);
        self.accept(row.unwrap_or(0), window, cx);
    }

    /// `Enter` takes only a highlighted row that would change the text; else it is a line
    /// break.
    fn accept_highlighted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let taken = self.popup.as_ref().and_then(|popup| {
            let index = popup.highlighted?;
            let row = popup.suggestions.rows.get(index)?;
            let word = popup.suggestions.word.clone();
            let unchanged = self.editor.read(cx).text().slice(word) == row.insert;
            (!unchanged).then_some(index)
        });
        match taken {
            Some(index) => self.accept(index, window, cx),
            None => {
                self.close_suggestions(cx);
                cx.propagate();
            }
        }
    }

    fn move_highlight(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(popup) = self.popup.as_mut() else {
            return;
        };
        let Some(last) = popup.suggestions.rows.len().checked_sub(1) else {
            return;
        };
        let next = match popup.highlighted {
            Some(row) => row.saturating_add_signed(step).min(last),
            None => 0,
        };
        popup.highlight(next);
        cx.notify();
    }

    /// `Esc` also keeps the popup closed for the rest of this word.
    fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.dismissed_word = self
            .popup
            .as_ref()
            .map(|popup| popup.suggestions.word.start);
        self.close_suggestions(cx);
    }

    /// The key context and the handlers around the editor.
    pub(super) fn capture_suggestion_keys(&self, element: Div, cx: &mut Context<Self>) -> Div {
        let context = self
            .popup
            .as_ref()
            .filter(|popup| !popup.composing)
            .map(|popup| {
                if popup.has_rows() {
                    SUGGESTING_CONTEXT
                } else {
                    SUGGESTING_REASON_CONTEXT
                }
            });
        element
            .when_some(context, |element, context| element.key_context(context))
            .on_action(cx.listener(|panel, _: &AcceptSuggestion, window, cx| {
                panel.accept_first(window, cx);
            }))
            .on_action(
                cx.listener(|panel, _: &AcceptHighlightedSuggestion, window, cx| {
                    panel.accept_highlighted(window, cx);
                }),
            )
            .on_action(cx.listener(|panel, _: &PreviousSuggestion, _, cx| {
                panel.move_highlight(-1, cx);
            }))
            .on_action(cx.listener(|panel, _: &NextSuggestion, _, cx| {
                panel.move_highlight(1, cx);
            }))
            .on_action(cx.listener(|panel, _: &CloseSuggestions, _, cx| panel.dismiss(cx)))
            .on_action(cx.listener(|panel, _: &SuggestNames, _, cx| {
                panel.ask_for_suggestions(cx);
            }))
            // @NOTE: pasting, undoing and redoing are not typing, and never open the popup.
            .capture_action(cx.listener(|panel, _: &Paste, _, _| panel.quiet_edit = true))
            .capture_action(cx.listener(|panel, _: &Undo, _, cx| {
                panel.quiet_edit = true;
                panel.close_suggestions(cx);
            }))
            .capture_action(cx.listener(|panel, _: &Redo, _, cx| {
                panel.quiet_edit = true;
                panel.close_suggestions(cx);
            }))
            .capture_any_mouse_down(cx.listener(|panel, _, _, cx| panel.close_suggestions(cx)))
    }

    pub(super) fn render_suggestions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let popup = self.popup.as_mut()?;
        let editor = self.editor.read(cx);
        let shift = editor.scroll_offset() - popup.scroll_at_open;
        let word = Bounds::new(popup.anchor.origin + shift, popup.anchor.size);
        let viewport = editor.input_bounds();
        if word.top() < viewport.top() || word.bottom() > viewport.bottom() {
            return None;
        }
        let window_size = window.viewport_size();
        if !self.side_is_chosen {
            let visible = self.state.read(cx).limits.count(LimitKey::SuggestionRows);
            let tallest = look::sizes(cx).suggestion_row * (visible + 1) as f32;
            popup.above = window_size.height - word.bottom() < tallest && word.top() > tallest;
            self.side_is_chosen = true;
        }
        let width = px(WIDTH).min(window_size.width - px(2.0 * MARGIN));
        let (corner, position) = if popup.above {
            (Anchor::BottomLeft, point(word.left(), word.top()))
        } else {
            (Anchor::TopLeft, point(word.left(), word.bottom()))
        };
        let list = popup.has_rows().then(|| self.render_rows(cx)).flatten();
        let popup = self.popup.as_ref()?;
        let status = popup.suggestions.status.as_ref().map(|status| {
            div()
                .debug_selector(|| "suggestion-status".to_string())
                .px_2()
                .py_1()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .when(popup.has_rows(), |line| {
                    line.border_t_1().border_color(cx.theme().border)
                })
                .child(SharedString::from(status.text()))
        });
        let panel = v_flex()
            .debug_selector(|| "suggestions".to_string())
            .occlude()
            .w(width)
            .overflow_hidden()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .text_sm()
            .shadow_md()
            .children(list)
            .children(status);
        Some(
            deferred(
                anchored()
                    .anchor(corner)
                    .position(position)
                    .snap_to_window_with_margin(px(MARGIN))
                    .child(panel),
            )
            .with_priority(1),
        )
    }

    /// Only the rows on screen are built, so a hundred of them cost eight.
    fn render_rows(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let popup = self.popup.as_ref()?;
        let count = popup.suggestions.rows.len();
        let visible = self.state.read(cx).limits.count(LimitKey::SuggestionRows);
        let height = look::sizes(cx).suggestion_row * count.min(visible) as f32;
        let list = uniform_list(
            "suggestion-rows",
            count,
            cx.processor(|panel, range: Range<usize>, _, cx| {
                range
                    .filter_map(|index| panel.render_row(index, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&popup.scroll)
        .h(height)
        .w_full();
        Some(list)
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let popup = self.popup.as_ref()?;
        let row = popup.suggestions.rows.get(index)?;
        let highlighted = popup.highlighted == Some(index);
        let element = h_flex()
            .id(("suggestion", index))
            .debug_selector(move || format!("suggestion-{index}"))
            .h(look::sizes(cx).suggestion_row)
            .w_full()
            .px_2()
            .gap_2()
            .items_center()
            .cursor_pointer()
            .when(highlighted, |element| {
                element
                    .bg(cx.theme().accent)
                    .text_color(cx.theme().accent_foreground)
            })
            .child(kind_icon(row, index, cx))
            .child(div().flex_1().min_w_0().truncate().child(label(row, cx)))
            .child(
                div()
                    .max_w(px(WIDTH * 0.45))
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(SharedString::from(row.detail.clone())),
            )
            // @NOTE: the editor keeps the keyboard.
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |panel, _, window, cx| panel.accept(index, window, cx)));
        Some(element)
    }

    #[cfg(test)]
    pub fn suggestion_labels(&self) -> Vec<String> {
        self.popup.as_ref().map_or_else(Vec::new, |popup| {
            popup
                .suggestions
                .rows
                .iter()
                .map(|row| row.label.clone())
                .collect()
        })
    }

    #[cfg(test)]
    pub fn highlighted_suggestion(&self) -> Option<String> {
        let popup = self.popup.as_ref()?;
        let row = popup.suggestions.rows.get(popup.highlighted?)?;
        Some(row.label.clone())
    }

    #[cfg(test)]
    pub fn suggestion_status(&self) -> Option<String> {
        let status = self.popup.as_ref()?.suggestions.status.as_ref()?;
        Some(status.text())
    }

    #[cfg(test)]
    pub fn suggestions_open(&self) -> bool {
        self.popup.is_some()
    }

    #[cfg(test)]
    pub fn suggestions_above(&self) -> bool {
        self.popup.as_ref().is_some_and(|popup| popup.above)
    }
}

fn kind_icon(row: &SuggestionRow, index: usize, cx: &App) -> impl IntoElement + use<> {
    let (icon, key) = match row.kind {
        RowKind::Table => (IconName::Table, "suggest.kind_table"),
        RowKind::View => (IconName::Eye, "suggest.kind_view"),
        RowKind::Cte => (IconName::Table, "suggest.kind_cte"),
        RowKind::Schema => (IconName::Layers, "suggest.kind_schema"),
        RowKind::Column => (IconName::Columns3, "suggest.kind_column"),
        RowKind::Alias => (IconName::Table, "suggest.kind_alias"),
    };
    with_hint(
        ("suggestion-kind", index),
        crate::i18n::text(key),
        Icon::new(icon)
            .small()
            .text_color(cx.theme().muted_foreground),
    )
}

fn label(row: &SuggestionRow, cx: &App) -> StyledText {
    let style = HighlightStyle {
        color: Some(cx.theme().link),
        font_weight: Some(FontWeight::BOLD),
        ..Default::default()
    };
    let highlights: Vec<_> = row
        .matched
        .iter()
        .map(|range| (range.clone(), style))
        .collect();
    StyledText::new(row.label.clone()).with_highlights(highlights)
}
