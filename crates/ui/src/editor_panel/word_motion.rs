//! Word motion and deletion in the SQL editor. The input follows Unicode word boundaries,
//! which read `schema.table` as one word; SQL wants a stop at the punctuation. Deleting over
//! a line break also stops at the next word.

use std::ops::Range;

use gpui::{Context, Div, Focusable as _, InteractiveElement as _, Window};
use gpui_component::input::{
    DeleteToNextWordEnd, DeleteToPreviousWordStart, MoveToNextWord, MoveToPreviousWord,
    SelectToNextWordEnd, SelectToPreviousWordStart,
};
use unicode_segmentation::UnicodeSegmentation as _;

use super::EditorPanel;

#[derive(Clone, Copy)]
enum Motion {
    Move,
    Select,
    Delete,
}

#[derive(Clone, Copy)]
enum Direction {
    Previous,
    Next,
}

impl EditorPanel {
    /// Takes the word actions of `element`'s editor before the input sees them.
    pub(super) fn capture_word_actions(element: Div, cx: &mut Context<Self>) -> Div {
        use Direction::{Next, Previous};
        use Motion::{Delete, Move, Select};

        element
            .capture_action(cx.listener(|panel, _: &MoveToPreviousWord, window, cx| {
                panel.word_action(Move, Previous, window, cx);
            }))
            .capture_action(cx.listener(|panel, _: &MoveToNextWord, window, cx| {
                panel.word_action(Move, Next, window, cx);
            }))
            .capture_action(
                cx.listener(|panel, _: &SelectToPreviousWordStart, window, cx| {
                    panel.word_action(Select, Previous, window, cx);
                }),
            )
            .capture_action(cx.listener(|panel, _: &SelectToNextWordEnd, window, cx| {
                panel.word_action(Select, Next, window, cx);
            }))
            .capture_action(
                cx.listener(|panel, _: &DeleteToPreviousWordStart, window, cx| {
                    panel.word_action(Delete, Previous, window, cx);
                }),
            )
            .capture_action(cx.listener(|panel, _: &DeleteToNextWordEnd, window, cx| {
                panel.word_action(Delete, Next, window, cx);
            }))
    }

    /// Acts only where our rules make a difference, and otherwise leaves the action to the
    /// input, which also moves every additional cursor.
    fn word_action(
        &mut self,
        motion: Motion,
        direction: Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // @NOTE: the input does not list its cursors, and setting a selection keeps only one,
        // so with several the input's own word rules act on every one, in one undo step.
        // @TODO: use `delete_words` over `selections` once the library lists them.
        if self.may_have_cursors {
            return;
        }
        let editor = self.editor.read(cx);
        // @NOTE: the editor's search field sends the same actions from inside the element.
        if !editor.focus_handle(cx).is_focused(window) {
            return;
        }
        let selection = editor.selected_range();
        if matches!(motion, Motion::Delete) && !selection.is_empty() {
            return;
        }
        let cursor = editor.cursor();
        let text = editor.value();
        let line_break = matches!(motion, Motion::Delete)
            .then(|| blank_run_stop(&text, cursor, direction))
            .flatten();
        let stop = line_break.or_else(|| match direction {
            Direction::Previous => previous_stop(&text, cursor),
            Direction::Next => next_stop(&text, cursor),
        });
        let Some(stop) = stop else {
            return;
        };
        let anchor = if editor.is_selection_reversed() {
            selection.end
        } else {
            selection.start
        };
        cx.stop_propagation();
        self.editor.update(cx, |editor, cx| match motion {
            Motion::Move => editor.set_selected_range(stop..stop, cx),
            Motion::Select => {
                let range = anchor.min(stop)..anchor.max(stop);
                editor.set_selected_range_with_direction(range, stop < anchor, cx);
            }
            Motion::Delete => {
                editor.set_selected_range(cursor.min(stop)..cursor.max(stop), cx);
                editor.replace("", window, cx);
            }
        });
    }
}

fn is_separator(character: char) -> bool {
    character.is_ascii_punctuation() && character != '_'
}

/// Where a deletion stops when only blanks, a line break among them, lie between `cursor`
/// and the word in that direction.
fn blank_run_stop(text: &str, cursor: usize, direction: Direction) -> Option<usize> {
    let (stop, run) = match direction {
        Direction::Previous => {
            let before = text.get(..cursor)?;
            let stop = before.trim_end().len();
            (stop, &before[stop..])
        }
        Direction::Next => {
            let after = text.get(cursor..)?;
            let run = &after[..after.len() - after.trim_start().len()];
            (cursor + run.len(), run)
        }
    };
    run.contains('\n').then_some(stop)
}

/// What one press of word deletion removes at a cursor.
#[cfg_attr(not(test), expect(dead_code))]
fn word_deletion(text: &str, cursor: usize, direction: Direction) -> Range<usize> {
    let stop = blank_run_stop(text, cursor, direction).unwrap_or_else(|| match direction {
        Direction::Previous => previous_stop(text, cursor).unwrap_or_else(|| {
            text[..cursor]
                .split_word_bound_indices()
                .rfind(|(_, word)| !word.trim_start().is_empty())
                .map_or(0, |(start, _)| start)
        }),
        Direction::Next => next_stop(text, cursor).unwrap_or_else(|| {
            text[cursor..]
                .split_word_bound_indices()
                .find(|(_, word)| !word.trim_start().is_empty())
                .map_or(text.len(), |(start, word)| cursor + start + word.len())
        }),
    });
    cursor.min(stop)..cursor.max(stop)
}

/// Word deletion at several selections (docs/PROJECT.md 30.4): the ranges to remove, last one
/// first so that each is still valid when its turn comes, and the cursors afterwards, in the
/// order of the text. A selection that is not empty is removed as it is.
// @TODO: wire to the editor's `selections`, `set_selections` and an undo group.
#[cfg_attr(not(test), expect(dead_code))]
fn delete_words(
    text: &str,
    selections: &[Range<usize>],
    direction: Direction,
) -> (Vec<Range<usize>>, Vec<usize>) {
    let mut ranges: Vec<Range<usize>> = selections
        .iter()
        .map(|selection| match selection.is_empty() {
            true => word_deletion(text, selection.start, direction),
            false => selection.clone(),
        })
        .collect();
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    let mut removed = 0;
    let cursors = merged
        .iter()
        .map(|range| {
            let cursor = range.start - removed;
            removed += range.len();
            cursor
        })
        .collect();
    merged.retain(|range| !range.is_empty());
    merged.reverse();
    (merged, cursors)
}

/// Where a step back from `cursor` stops, when punctuation inside the word the input would
/// cross stops it earlier.
fn previous_stop(text: &str, cursor: usize) -> Option<usize> {
    let (start, word) = text
        .get(..cursor)?
        .split_word_bound_indices()
        .rfind(|(_, word)| !word.trim_start().is_empty())?;
    let (position, separator) = word
        .char_indices()
        .rfind(|(_, character)| is_separator(*character))?;
    let after = position + separator.len_utf8();
    let stop = if after == word.len() { position } else { after };
    (stop > 0).then_some(start + stop)
}

/// The same for a step forward.
fn next_stop(text: &str, cursor: usize) -> Option<usize> {
    let (start, word) = text
        .get(cursor..)?
        .split_word_bound_indices()
        .find(|(_, word)| !word.trim_start().is_empty())?;
    let (position, separator) = word
        .char_indices()
        .find(|(_, character)| is_separator(*character))?;
    let stop = if position == 0 {
        separator.len_utf8()
    } else {
        position
    };
    (stop < word.len()).then_some(cursor + start + stop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_back_stops_at_punctuation_the_word_rules_would_cross() {
        let text = "from information_schema.tables";
        assert_eq!(previous_stop(text, text.len()), Some(24));
        assert_eq!(previous_stop("1.5", 3), Some(2));
        assert_eq!(previous_stop("a.b  ", 5), Some(2));
    }

    #[test]
    fn a_step_forward_stops_at_punctuation_the_word_rules_would_cross() {
        let text = "from information_schema.tables";
        assert_eq!(next_stop(text, 4), Some(23));
        assert_eq!(next_stop("don't", 0), Some(3));
    }

    #[test]
    fn words_the_input_already_splits_are_left_to_it() {
        for text in ["select snake_case", "count(", "a, b", "x.", "", "   "] {
            assert_eq!(previous_stop(text, text.len()), None, "{text:?}");
        }
        assert_eq!(next_stop("snake_case(", 0), None);
        assert_eq!(next_stop(".tables", 0), None);
    }

    /// `text` with `|` at the cursor, after one press.
    fn deleted(marked: &str, direction: Direction) -> String {
        let cursor = marked.find('|').unwrap();
        let mut text = marked.replace('|', "");
        let range = word_deletion(&text, cursor, direction);
        let at = range.start;
        text.replace_range(range, "");
        text.insert(at, '|');
        text
    }

    #[test]
    fn a_line_break_among_the_blanks_stops_the_deletion_at_the_word() {
        let table = [
            (
                "select * \n  from \n  |app.users;",
                "select * \n  from|app.users;",
            ),
            ("from\r\n\r\n|x", "from|x"),
            ("\n\n  |x", "|x"),
            ("from\n|  app", "from|  app"),
            // Blanks on one line go with the word, as before.
            ("select from   |", "select |"),
            ("a.b\n  |", "a.b|"),
            ("app.|users", "app|users"),
        ];
        for (before, after) in table {
            assert_eq!(deleted(before, Direction::Previous), after, "{before:?}");
        }
        let table = [
            ("from| \n  app.users", "from|app.users"),
            ("x|\r\n\r\n", "x|"),
            ("|   from x", "| x"),
            ("|app.users", "|.users"),
        ];
        for (before, after) in table {
            assert_eq!(deleted(before, Direction::Next), after, "{before:?}");
        }
    }

    #[test]
    fn every_selection_is_deleted_from_the_last_one_up() {
        let text = "a.id,\n  |b.id";
        let text = text.replace('|', "");
        let cursors = [4..4, 12..12];
        let (edits, after) = delete_words(&text, &cursors, Direction::Previous);
        assert_eq!(edits, [10..12, 2..4]);
        assert_eq!(after, [2, 8]);
        let mut changed = text.clone();
        for edit in edits {
            changed.replace_range(edit, "");
        }
        assert_eq!(changed, "a.,\n  b.");
    }

    #[test]
    fn deletions_that_meet_become_one_and_a_selection_goes_as_it_is() {
        let (edits, after) = delete_words("one two", &[5..5, 7..7], Direction::Previous);
        assert_eq!(edits, [Range { start: 4, end: 7 }]);
        assert_eq!(after, [4]);
        let (edits, after) = delete_words("one two", &[1..2, 7..7], Direction::Previous);
        assert_eq!(edits, [4..7, 1..2]);
        assert_eq!(after, [1, 3]);
        let (edits, after) = delete_words("ab", &[Range { start: 0, end: 0 }], Direction::Previous);
        assert!(edits.is_empty());
        assert_eq!(after, [0]);
    }
}
