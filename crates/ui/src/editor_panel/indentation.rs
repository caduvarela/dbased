//! How one tab is indented: what was chosen for it, else what its text is written with, else
//! the setting. A text is only looked at as it enters the tab, so the size never changes while
//! the user types.

use std::ops::Range;

use dbased_sql::{Indentation, detect_indentation};
use gpui::{
    App, Context, Div, EntityInputHandler as _, Focusable as _, InteractiveElement as _, Window,
};
use gpui_component::input::{Outdent, OutdentInline, Paste, TabSize};

use super::{EditorPanel, line_commands::utf16_offset};
use crate::settings::IndentPreference;

#[derive(Debug, Default)]
pub(super) struct TabIndentation {
    inferred: Option<Indentation>,
    /// Picked in the status bar, for this tab only.
    chosen: Option<u8>,
    /// The width and hard tabs the editor was last given.
    applied: Option<(usize, bool)>,
}

/// What the status bar shows of a tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndentationView {
    pub unit: Indentation,
    /// How many columns a level, or a tab character, takes.
    pub width: u8,
    pub chosen: Option<u8>,
}

impl TabIndentation {
    fn view(&self, preference: IndentPreference) -> IndentationView {
        let inferred = self.inferred.filter(|_| preference.adapt);
        let unit = self
            .chosen
            .map(Indentation::Spaces)
            .or(inferred)
            .unwrap_or(Indentation::Spaces(preference.tab_size));
        let width = match unit {
            Indentation::Spaces(width) => width,
            Indentation::Tabs => preference.tab_size,
        };
        IndentationView {
            unit,
            width,
            chosen: self.chosen,
        }
    }
}

impl EditorPanel {
    pub fn indentation_view(&self, cx: &App) -> IndentationView {
        self.indentation.view(self.state.read(cx).indentation)
    }

    /// Gives the editor the indentation in force.
    pub(super) fn apply_indentation(&mut self, cx: &mut Context<Self>) {
        let view = self.indentation_view(cx);
        let applied = (usize::from(view.width), view.unit == Indentation::Tabs);
        if self.indentation.applied == Some(applied) {
            return;
        }
        self.indentation.applied = Some(applied);
        let (tab_size, hard_tabs) = applied;
        self.editor.update(cx, |editor, cx| {
            editor.set_tab_size(
                TabSize {
                    tab_size,
                    hard_tabs,
                },
                cx,
            );
        });
    }

    /// Looks at a text that has just entered the tab.
    pub(super) fn adopt_indentation(&mut self, text: &str, cx: &mut Context<Self>) {
        self.indentation.inferred = detect_indentation(text);
        self.apply_indentation(cx);
        self.tell_indentation(cx);
    }

    /// `None` goes back to the text and the setting.
    pub fn choose_indentation(&mut self, width: Option<u8>, cx: &mut Context<Self>) {
        self.indentation.chosen = width;
        self.apply_indentation(cx);
        self.tell_indentation(cx);
    }

    // @NOTE: deferred, because a restored tab is filled while the window is being drawn.
    fn tell_indentation(&self, cx: &mut Context<Self>) {
        let state = self.state.clone();
        cx.defer(move |cx| state.update(cx, |_, cx| cx.notify()));
    }

    pub(super) fn capture_indentation_actions(element: Div, cx: &mut Context<Self>) -> Div {
        element
            .capture_action(cx.listener(|panel, _: &Paste, window, cx| {
                if panel.tab_text(cx).is_blank() {
                    // @NOTE: the editor has the pasted text only after the action.
                    cx.defer_in(window, |panel, _, cx| {
                        let text = panel.editor.read(cx).value();
                        panel.adopt_indentation(&text, cx);
                    });
                }
            }))
            .capture_action(cx.listener(|panel, _: &OutdentInline, window, cx| {
                panel.outdent(window, cx);
            }))
            .capture_action(cx.listener(|panel, _: &Outdent, window, cx| {
                panel.outdent(window, cx);
            }))
    }

    /// The upstream outdent removes only a whole level written the way Tab writes it, so a
    /// line with a tab character among spaces, or with a partial level, would stay.
    // @NOTE: several cursors are left to the upstream one.
    fn outdent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        // @NOTE: the search box of the editor sends the same actions.
        let in_the_text = editor.focus_handle(cx).is_focused(window);
        if !in_the_text || !editor.is_editable() || self.has_several_cursors(cx) {
            return;
        }
        let width = usize::from(self.indentation_view(cx).width);
        let edit = outdent_edit(&editor.value(), editor.selected_range(), width);
        let Some(edit) = edit else {
            return;
        };
        cx.stop_propagation();
        self.quiet_edit = true;
        self.close_suggestions(cx);
        self.editor.update(cx, |editor, cx| {
            let text = editor.value();
            let reversed = editor.is_selection_reversed();
            let range = utf16_offset(&text, edit.range.start)..utf16_offset(&text, edit.range.end);
            editor.replace_text_in_range(Some(range), &edit.replacement, window, cx);
            editor.set_selected_range_with_direction(edit.selection, reversed, cx);
        });
    }
}

#[derive(Debug, PartialEq, Eq)]
struct OutdentEdit {
    range: Range<usize>,
    replacement: String,
    selection: Range<usize>,
}

/// Takes one level off every line `selection` touches, or `None` when none has any.
fn outdent_edit(text: &str, selection: Range<usize>, width: usize) -> Option<OutdentEdit> {
    let line_start = |offset: usize| text[..offset].rfind('\n').map_or(0, |at| at + 1);
    let start = line_start(selection.start);
    let end = text[selection.end..]
        .find('\n')
        .map_or(text.len(), |at| selection.end + at);
    let mut replacement = String::new();
    let mut removed = Vec::new();
    let mut offset = start;
    for line in text[start..end].split_inclusive('\n') {
        let length = match line.strip_prefix('\t') {
            Some(_) => 1,
            None => line.bytes().take(width).take_while(|&b| b == b' ').count(),
        };
        if length > 0 {
            removed.push(offset..offset + length);
        }
        replacement.push_str(&line[length..]);
        offset += line.len();
    }
    if removed.is_empty() {
        return None;
    }
    let follow = |offset: usize| {
        let before: usize = removed
            .iter()
            .map(|range| range.end.min(offset) - range.start.min(offset))
            .sum();
        offset - before
    };
    Some(OutdentEdit {
        selection: follow(selection.start)..follow(selection.end),
        range: start..end,
        replacement,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outdented(text: &str, selection: Range<usize>) -> Option<(String, Range<usize>)> {
        let edit = outdent_edit(text, selection, 4)?;
        let mut changed = text.to_string();
        changed.replace_range(edit.range, &edit.replacement);
        Some((changed, edit.selection))
    }

    #[test]
    fn one_level_goes_from_each_line_however_it_is_written() {
        let table = [
            ("    a", 5..5, "a", 1..1),
            ("      a", 1..1, "  a", 0..0),
            ("  a", 3..3, "a", 1..1),
            ("\ta", 2..2, "a", 1..1),
            ("\t\ta", 0..0, "\ta", 0..0),
            ("    a\r\n\tb\r\nc", 0..11, "a\r\nb\r\nc", 0..6),
            ("x\n    y", 6..7, "x\ny", 2..3),
        ];
        for (text, selection, expected, moved) in table {
            assert_eq!(
                outdented(text, selection),
                Some((expected.to_string(), moved)),
                "{text:?}"
            );
        }
        assert_eq!(outdented("a\nb", 0..3), None);
    }

    #[test]
    fn the_choice_then_the_text_then_the_setting_decides() {
        let preference = IndentPreference {
            tab_size: 4,
            adapt: true,
        };
        let mut tab = TabIndentation::default();
        assert_eq!(tab.view(preference).unit, Indentation::Spaces(4));

        tab.inferred = Some(Indentation::Tabs);
        assert_eq!(tab.view(preference).unit, Indentation::Tabs);
        assert_eq!(tab.view(preference).width, 4);
        let fixed = IndentPreference {
            adapt: false,
            ..preference
        };
        assert_eq!(tab.view(fixed).unit, Indentation::Spaces(4));

        tab.chosen = Some(2);
        assert_eq!(tab.view(preference).unit, Indentation::Spaces(2));
    }
}
