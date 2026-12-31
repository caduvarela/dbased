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
    /// input. At several cursors our rules are followed at each of them.
    fn word_action(
        &mut self,
        motion: Motion,
        direction: Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.editor.read(cx);
        // @NOTE: the editor's search field sends the same actions from inside the element.
        if !editor.focus_handle(cx).is_focused(window) {
            return;
        }
        let selections = editor.selections();
        if selections.len() > 1 {
            match motion {
                Motion::Delete => self.delete_at_every_cursor(selections, direction, window, cx),
                Motion::Move | Motion::Select => {
                    let extends = matches!(motion, Motion::Select);
                    self.move_every_cursor(selections, direction, extends, cx)
                }
            }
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

impl EditorPanel {
    fn move_every_cursor(
        &mut self,
        selections: Vec<(Range<usize>, bool)>,
        direction: Direction,
        extends: bool,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        let text = self.editor.read(cx).value();
        let moved = move_words(&text, selections, direction, extends);
        self.editor
            .update(cx, |editor, cx| editor.set_selections(moved, cx));
    }

    fn delete_at_every_cursor(
        &mut self,
        selections: Vec<(Range<usize>, bool)>,
        direction: Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        let text = self.editor.read(cx).value();
        let ranges: Vec<Range<usize>> = selections.into_iter().map(|(range, _)| range).collect();
        let (edits, cursors) = delete_words(&text, &ranges, direction);
        if edits.is_empty() {
            return;
        }
        self.editor.update(cx, |editor, cx| {
            editor.begin_undo_group();
            editor.set_selections(forward(edits), cx);
            editor.replace("", window, cx);
            let cursors = cursors.into_iter().map(|cursor| cursor..cursor).collect();
            editor.set_selections(forward(cursors), cx);
            editor.end_undo_group();
        });
    }
}

fn forward(ranges: Vec<Range<usize>>) -> Vec<(Range<usize>, bool)> {
    ranges.into_iter().map(|range| (range, false)).collect()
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

/// Where one step by word from `cursor` ends: at our punctuation, else where the input
/// would take it.
fn word_stop(text: &str, cursor: usize, direction: Direction) -> usize {
    match direction {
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
    }
}

/// Every selection after one step by word: moved, or extended from its anchor.
fn move_words(
    text: &str,
    selections: Vec<(Range<usize>, bool)>,
    direction: Direction,
    extends: bool,
) -> Vec<(Range<usize>, bool)> {
    selections
        .into_iter()
        .map(|(range, reversed)| {
            let (anchor, cursor) = match reversed {
                true => (range.end, range.start),
                false => (range.start, range.end),
            };
            let stop = word_stop(text, cursor, direction);
            match extends {
                true => (anchor.min(stop)..anchor.max(stop), stop < anchor),
                false => (stop..stop, false),
            }
        })
        .collect()
}

/// What one press of word deletion removes at a cursor.
fn word_deletion(text: &str, cursor: usize, direction: Direction) -> Range<usize> {
    let stop = blank_run_stop(text, cursor, direction)
        .unwrap_or_else(|| word_stop(text, cursor, direction));
    cursor.min(stop)..cursor.max(stop)
}

/// Word deletion at several selections (docs/PROJECT.md 30.4): the ranges to remove, last one
/// first so that each is still valid when its turn comes, and the cursors afterwards: the one
/// of the first selection, which the input takes as the active one, then the order of the
/// text. A selection that is not empty is removed as it is.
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
    let active_start = ranges.first().map_or(0, |range| range.start);
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    let active = merged
        .iter()
        .rposition(|range| range.start <= active_start)
        .unwrap_or_default();
    let mut removed = 0;
    let mut cursors: Vec<usize> = merged
        .iter()
        .map(|range| {
            let cursor = range.start - removed;
            removed += range.len();
            cursor
        })
        .collect();
    if active < cursors.len() {
        let cursor = cursors.remove(active);
        cursors.insert(0, cursor);
    }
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
    fn every_cursor_steps_to_its_own_punctuation() {
        let cursors = vec![(4..4, false), (12..12, false)];
        let moved = move_words("a.id, x b.id", cursors.clone(), Direction::Previous, false);
        assert_eq!(moved, [(2..2, false), (10..10, false)]);
        let extended = move_words("a.id, x b.id", cursors, Direction::Previous, true);
        assert_eq!(extended, [(2..4, true), (10..12, true)]);
        let back = move_words("a.id", vec![(2..4, true)], Direction::Next, true);
        assert_eq!(back, [(4..4, false)]);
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
    fn the_cursor_of_the_active_selection_stays_first() {
        let (_, after) = delete_words("a.id,\n  b.id", &[12..12, 4..4], Direction::Previous);
        assert_eq!(after, [8, 2]);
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
