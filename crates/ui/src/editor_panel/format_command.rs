//! "Format SQL": the selection, or else the whole document, as one step to undo
//! (docs/PROJECT.md 9.6).

use std::ops::Range;

use dbased_sql::{
    Dialect, FormatError, Indentation, OffsetMap, format_selection_with, format_sql_with,
    is_same_sql,
};
use gpui::{Context, EntityInputHandler as _, Pixels, SharedString, Window, px};
use gpui_component::input::EditorState;

use super::EditorPanel;

/// Longer documents are formatted off the UI thread; this much takes about a frame.
pub(crate) const BACKGROUND_FROM: usize = 32 * 1024;

/// What to replace, and where the cursor goes.
struct Change {
    range: Range<usize>,
    text: String,
    /// Only for the whole document: a formatted selection stays selected.
    offsets: Option<OffsetMap>,
}

/// `None` when the text is already formatted.
fn change(
    script: &str,
    selection: Range<usize>,
    dialect: Option<Dialect>,
    indentation: Indentation,
) -> Result<Option<Change>, FormatError> {
    // @NOTE: a tab without a connection has no dialect; Postgres is the closest to the standard,
    // but the result must be the same SQL in the others too: a `#` starts a comment in MySQL,
    // and joining the next line to it would silently drop SQL.
    let Some(dialect) = dialect else {
        let change = change_in(script, selection, Dialect::Postgres, indentation)?;
        if let Some(change) = &change {
            let mut whole = script.to_owned();
            whole.replace_range(change.range.clone(), &change.text);
            let is_safe = [Dialect::MySql, Dialect::Sqlite]
                .into_iter()
                .all(|other| is_same_sql(script, &whole, other));
            if !is_safe {
                return Err(FormatError::TokensChanged);
            }
        }
        return Ok(change);
    };
    change_in(script, selection, dialect, indentation)
}

fn change_in(
    script: &str,
    selection: Range<usize>,
    dialect: Dialect,
    indentation: Indentation,
) -> Result<Option<Change>, FormatError> {
    if !selection.is_empty() {
        let replacement = format_selection_with(script, selection, dialect, indentation)?;
        return Ok(replacement
            .filter(|found| script[found.range.clone()] != found.text)
            .map(|found| Change {
                range: found.range,
                text: found.text,
                offsets: None,
            }));
    }
    let text = format_sql_with(script, dialect, indentation)?;
    if text == script {
        return Ok(None);
    }
    Ok(Some(Change {
        range: 0..script.len(),
        offsets: Some(OffsetMap::new(script, &text, dialect)),
        text,
    }))
}

impl EditorPanel {
    pub fn format_sql(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        if !editor.is_editable() {
            return;
        }
        let script = editor.value();
        let selection = editor.selected_range();
        let dialect = self.state.read(cx).tab_dialect(self.tab);
        let indentation = self.indentation_view(cx).unit;
        if script.len() < BACKGROUND_FROM {
            let outcome = change(&script, selection, dialect, indentation);
            self.finish_formatting(outcome, window, cx);
            return;
        }
        let source: SharedString = script.clone();
        let work = cx
            .background_executor()
            .spawn(async move { change(&source, selection, dialect, indentation) });
        cx.spawn_in(window, async move |panel, cx| {
            let outcome = work.await;
            panel
                .update_in(cx, |panel, window, cx| {
                    // @NOTE: what was typed meanwhile is worth more than the formatting.
                    if panel.editor.read(cx).value() == script {
                        panel.finish_formatting(outcome, window, cx);
                    }
                })
                .ok();
        })
        .detach();
    }

    fn finish_formatting(
        &mut self,
        outcome: Result<Option<Change>, FormatError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok(Some(change)) => self.apply(change, window, cx),
            Ok(None) => {}
            Err(error) => {
                let message = match error {
                    FormatError::NotUnderstood => crate::i18n::text("format.not_understood"),
                    FormatError::TokensChanged | FormatError::StatementsChanged => {
                        crate::i18n::text("format.would_change")
                    }
                };
                self.state.update(cx, |state, cx| {
                    state.dismiss_notice();
                    state.notice = Some(message.to_string());
                    cx.notify();
                });
            }
        }
    }

    fn apply(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        // @NOTE: not typing, so the suggestions stay closed.
        self.quiet_edit = true;
        self.close_suggestions(cx);
        self.editor.update(cx, |editor, cx| {
            replace(editor, change, window, cx);
        });
    }
}

fn replace(
    editor: &mut EditorState,
    change: Change,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let script = editor.value();
    let reversed = editor.is_selection_reversed();
    let cursor = editor.cursor();
    let scroll = editor.scroll_offset();
    let old_bounds = editor.range_to_bounds(&(cursor..cursor));
    let selection = match &change.offsets {
        Some(offsets) => {
            let cursor = offsets.carry(cursor);
            cursor..cursor
        }
        None => change.range.start..change.range.start + change.text.len(),
    };
    let utf16 = |offset: usize| script[..offset].encode_utf16().count();
    let range = utf16(change.range.start)..utf16(change.range.end);
    // @NOTE: replacing an explicit range leaves the selection as it was at the time of the
    // edit, so one undo brings it back.
    editor.replace_text_in_range(Some(range), &change.text, window, cx);
    let caret = if reversed {
        selection.start
    } else {
        selection.end
    };
    let rows = line_number(&editor.value(), caret) - line_number(&script, cursor);
    editor.set_selected_range_with_direction(selection, reversed, cx);
    keep_view(
        editor,
        scroll,
        old_bounds.map(|bounds| bounds.top()),
        rows,
        cx,
    );
}

fn line_number(text: &str, offset: usize) -> f32 {
    let before = text.get(..offset).unwrap_or(text);
    before.matches('\n').count() as f32
}

/// Leaves the view where it was, unless that would hide the caret; then the caret keeps its
/// height on screen.
fn keep_view(
    editor: &mut EditorState,
    mut scroll: gpui::Point<Pixels>,
    old_top: Option<Pixels>,
    rows_moved: f32,
    cx: &mut Context<EditorState>,
) {
    if let (Some(top), Some(height)) = (old_top, editor.line_height()) {
        let viewport = editor.input_bounds();
        let new_top = top + height * rows_moved;
        let hidden = new_top < viewport.top() || new_top + height > viewport.bottom();
        if hidden {
            scroll.y = (scroll.y - height * rows_moved).min(px(0.));
        }
    }
    editor.set_scroll_offset(scroll, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_dialect_a_mysql_comment_never_swallows_the_next_line() {
        let script = "select a # the key\n, b from t";
        let refused = change(script, 0..0, None, Indentation::default());
        assert!(matches!(refused, Err(FormatError::TokensChanged)));

        let formatted = change(script, 0..0, Some(Dialect::MySql), Indentation::default())
            .unwrap()
            .unwrap();
        assert!(is_same_sql(script, &formatted.text, Dialect::MySql));
    }

    #[test]
    fn without_a_dialect_common_sql_formats() {
        let formatted = change(
            "select a from t -- x\nwhere b = 'c'",
            0..0,
            None,
            Indentation::default(),
        );
        let text = formatted.unwrap().unwrap().text;
        assert_eq!(text, "SELECT a\nFROM t -- x\nWHERE b = 'c'");
    }
}
