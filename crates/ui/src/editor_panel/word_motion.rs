//! Word motion and deletion in the SQL editor. The input follows Unicode word boundaries,
//! which read `schema.table` as one word; SQL wants a stop at the punctuation.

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

    /// Acts only where punctuation makes a difference, and otherwise leaves the action to
    /// the input, which also moves every additional cursor.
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
        let selection = editor.selected_range();
        if matches!(motion, Motion::Delete) && !selection.is_empty() {
            return;
        }
        let cursor = editor.cursor();
        let text = editor.value();
        let stop = match direction {
            Direction::Previous => previous_stop(&text, cursor),
            Direction::Next => next_stop(&text, cursor),
        };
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
}
