//! Moving, copying and commenting whole lines, as VS Code does (docs/PROJECT.md 9.4).

use std::ops::Range;

use gpui::{Context, EntityInputHandler as _, Pixels, Window, px};
use gpui_component::input::EditorState;

use super::EditorPanel;

mod comment;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineCommand {
    MoveUp,
    MoveDown,
    CopyUp,
    CopyDown,
    ToggleComment,
}

/// One replacement, and where the selection is after it.
#[derive(Debug, PartialEq, Eq)]
struct LineEdit {
    range: Range<usize>,
    replacement: String,
    selection: Range<usize>,
}

impl EditorPanel {
    pub fn run_line_command(
        &mut self,
        command: LineCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.update(cx, |editor, cx| {
            let text = editor.value();
            let selection = editor.selected_range();
            let reversed = editor.is_selection_reversed();
            let Some(edit) = line_edit(&text, selection, command) else {
                return;
            };
            // @NOTE: replacing an explicit range leaves the selection where the user had
            // it at the time of the edit, so one undo brings both back.
            let range = utf16_offset(&text, edit.range.start)..utf16_offset(&text, edit.range.end);
            editor.replace_text_in_range(Some(range), &edit.replacement, window, cx);
            let caret = if reversed {
                edit.selection.start
            } else {
                edit.selection.end
            };
            // @NOTE: the layout still holds the text as it was, so the caret's new place
            // is reckoned from the old one.
            let old_caret = editor.cursor();
            let old_bounds = editor.range_to_bounds(&(old_caret..old_caret));
            let old_line = line_number(&text, old_caret);
            editor.set_selected_range_with_direction(edit.selection, reversed, cx);
            // @NOTE: setting a selection scrolls to its anchor only.
            let lines_moved = line_number(&editor.value(), caret) - old_line;
            if let Some(bounds) = old_bounds {
                reveal_row(editor, bounds.top() + bounds.size.height * lines_moved, cx);
            }
        });
    }
}

fn line_number(text: &str, offset: usize) -> f32 {
    let before = text.get(..offset).unwrap_or(text);
    before.matches('\n').count() as f32
}

/// Scrolls as little as needed to show the row that will be drawn at `top`.
fn reveal_row(editor: &mut EditorState, top: Pixels, cx: &mut Context<EditorState>) {
    let Some(height) = editor.line_height() else {
        return;
    };
    let viewport = editor.input_bounds();
    let above = (viewport.top() - top).max(px(0.));
    let below = (top + height - viewport.bottom()).max(px(0.));
    let mut offset = editor.scroll_offset();
    offset.y += above - below;
    editor.set_scroll_offset(offset, cx);
}

pub(super) fn utf16_offset(text: &str, offset: usize) -> usize {
    text.get(..offset)
        .map_or(0, |before| before.encode_utf16().count())
}

/// The lines of a text. A line's content leaves out its `\n` or `\r\n`, which stay where
/// they are when contents move.
struct Lines<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

impl<'a> Lines<'a> {
    fn of(text: &'a str) -> Self {
        let after_breaks = text.match_indices('\n').map(|(position, _)| position + 1);
        Self {
            text,
            starts: std::iter::once(0).chain(after_breaks).collect(),
        }
    }

    fn count(&self) -> usize {
        self.starts.len()
    }

    fn start(&self, line: usize) -> usize {
        self.starts.get(line).copied().unwrap_or(self.text.len())
    }

    fn content_end(&self, line: usize) -> usize {
        let Some(next) = self.starts.get(line + 1) else {
            return self.text.len();
        };
        let line_break = if self.text[..*next].ends_with("\r\n") {
            2
        } else {
            1
        };
        next - line_break
    }

    fn content(&self, line: usize) -> &'a str {
        &self.text[self.start(line)..self.content_end(line)]
    }

    /// The `\n` or `\r\n` after `line`, empty for the last one.
    fn line_break(&self, line: usize) -> &'a str {
        &self.text[self.content_end(line)..self.start(line + 1)]
    }

    fn line_of(&self, offset: usize) -> usize {
        self.starts.partition_point(|start| *start <= offset) - 1
    }

    fn position(&self, offset: usize) -> (usize, usize) {
        let line = self.line_of(offset);
        (line, offset - self.start(line))
    }

    /// The offset at a line and byte column, kept inside the text and the line.
    fn offset(&self, (line, column): (usize, usize)) -> usize {
        if line >= self.count() {
            return self.text.len();
        }
        (self.start(line) + column).min(self.content_end(line))
    }
}

/// What `command` does to the lines `selection` touches, or nothing at an end of the text.
fn line_edit(text: &str, selection: Range<usize>, command: LineCommand) -> Option<LineEdit> {
    let lines = Lines::of(text);
    let first = lines.line_of(selection.start);
    let mut last = lines.line_of(selection.end);
    // @NOTE: a selection that ends before a line's first character does not take it along.
    if last > first && selection.end == lines.start(last) {
        last -= 1;
    }
    match command {
        LineCommand::MoveUp => {
            let above = first.checked_sub(1)?;
            let order = (first..=last).chain([above]);
            Some(moved(&lines, above..=last, order, selection, |line| {
                line - 1
            }))
        }
        LineCommand::MoveDown => {
            let below = last + 1;
            if below >= lines.count() {
                return None;
            }
            let order = [below].into_iter().chain(first..=last);
            Some(moved(&lines, first..=below, order, selection, |line| {
                line + 1
            }))
        }
        LineCommand::ToggleComment => comment::toggled(&lines, first..=last, selection),
        LineCommand::CopyUp | LineCommand::CopyDown => {
            Some(copied(&lines, first..=last, selection, command))
        }
    }
}

/// Rewrites the lines of `span` with their contents in `order`.
fn moved(
    lines: &Lines,
    span: std::ops::RangeInclusive<usize>,
    order: impl Iterator<Item = usize>,
    selection: Range<usize>,
    new_line: impl Fn(usize) -> usize,
) -> LineEdit {
    let range = lines.start(*span.start())..lines.content_end(*span.end());
    let mut replacement = String::new();
    for (place, line) in span.clone().zip(order) {
        replacement.push_str(lines.content(line));
        if place != *span.end() {
            replacement.push_str(lines.line_break(place));
        }
    }
    let changed = format!(
        "{}{replacement}{}",
        &lines.text[..range.start],
        &lines.text[range.end..]
    );
    let changed = Lines::of(&changed);
    let follow = |offset: usize| {
        let (line, column) = lines.position(offset);
        changed.offset((new_line(line), column))
    };
    LineEdit {
        selection: follow(selection.start)..follow(selection.end),
        range,
        replacement,
    }
}

/// Puts a second copy of the lines of `span` next to them. The upper copy takes the place
/// of the original, so only a copy downwards moves the selection.
fn copied(
    lines: &Lines,
    span: std::ops::RangeInclusive<usize>,
    selection: Range<usize>,
    command: LineCommand,
) -> LineEdit {
    let start = lines.start(*span.start());
    let block = &lines.text[start..lines.content_end(*span.end())];
    // @NOTE: the last line has no break of its own; the first one says which is in use.
    let line_break = Some(lines.line_break(0))
        .filter(|line_break| !line_break.is_empty())
        .unwrap_or("\n");
    let replacement = format!("{block}{line_break}");
    let shift = match command {
        LineCommand::CopyDown => replacement.len(),
        _ => 0,
    };
    LineEdit {
        range: start..start,
        selection: selection.start + shift..selection.end + shift,
        replacement,
    }
}

#[cfg(test)]
mod tests {
    use super::{LineCommand::*, *};

    /// `text` with `|` around the selection, or once for a cursor.
    fn parse(marked: &str) -> (String, Range<usize>) {
        let start = marked.find('|').unwrap_or_default();
        let end = marked.rfind('|').unwrap_or_default();
        let text = marked.replace('|', "");
        let end = if end > start { end - 1 } else { start };
        (text, start..end)
    }

    fn mark(text: &str, selection: Range<usize>) -> String {
        let mut marked = text.to_string();
        if selection.start != selection.end {
            marked.insert(selection.end, '|');
        }
        marked.insert(selection.start, '|');
        marked
    }

    fn apply(marked: &str, command: LineCommand) -> Option<String> {
        let (mut text, selection) = parse(marked);
        let edit = line_edit(&text, selection, command)?;
        text.replace_range(edit.range, &edit.replacement);
        Some(mark(&text, edit.selection))
    }

    #[test]
    fn lines_move_and_copy_as_in_vs_code() {
        let table = [
            (MoveDown, "a|a\nbb\ncc", "bb\na|a\ncc"),
            (MoveUp, "aa\nb|b\ncc", "b|b\naa\ncc"),
            // The last line has no break of its own.
            (MoveDown, "aa\nb|b\ncc", "aa\ncc\nb|b"),
            (MoveUp, "aa\nc|c", "c|c\naa"),
            // A selection over several lines takes all of them.
            (MoveDown, "a|a\nb|b\ncc", "cc\na|a\nb|b"),
            (MoveUp, "aa\nb|b\nc|c", "b|b\nc|c\naa"),
            // Ending at column 0 leaves that line out.
            (MoveDown, "|aa\n|bb\ncc", "bb\n|aa\n|cc"),
            (CopyDown, "|aa\n|bb", "aa\n|aa\n|bb"),
            (CopyDown, "a|a\nbb", "aa\na|a\nbb"),
            (CopyUp, "a|a\nbb", "a|a\naa\nbb"),
            (CopyDown, "aa\nb|b", "aa\nbb\nb|b"),
            (CopyUp, "aa\nb|b", "aa\nb|b\nbb"),
            (CopyDown, "a|a\nb|b\ncc", "aa\nbb\na|a\nb|b\ncc"),
            // CRLF keeps its pairs.
            (MoveDown, "a|a\r\nbb\r\ncc", "bb\r\na|a\r\ncc"),
            (CopyDown, "aa\r\nb|b", "aa\r\nbb\r\nb|b"),
            // Empty lines.
            (MoveDown, "|\nbb", "bb\n|"),
            (MoveUp, "aa\n|", "|\naa"),
            (CopyDown, "|", "\n|"),
            // Columns past a shorter neighbour stay on the moved text.
            (MoveUp, "a\nlonger|\nz", "longer|\na\nz"),
            // Accented text.
            (MoveDown, "çã|o\nb", "b\nçã|o"),
        ];
        for (command, before, after) in table {
            assert_eq!(
                apply(before, command).as_deref(),
                Some(after),
                "{command:?} {before:?}"
            );
        }
    }

    #[test]
    fn lines_are_commented_at_the_smallest_indentation_and_back() {
        let table = [
            ("sel|ect 1", "-- sel|ect 1"),
            ("|select 1", "-- |select 1"),
            ("  a|bc", "  -- a|bc"),
            ("-- sel|ect 1", "sel|ect 1"),
            ("--a|bc", "a|bc"),
            (
                "|select *\n  from a\n\n where x;|",
                "|-- select *\n--   from a\n\n--  where x;|",
            ),
            (
                "|-- select *\n--   from a\n\n--  where x;|",
                "|select *\n  from a\n\n where x;|",
            ),
            // One line that is not a comment makes all of them comments.
            ("|  -- a\n  b|", "|  -- -- a\n  -- b|"),
            // Ending at column 0 leaves that line out.
            ("|a\n|b", "|-- a\n|b"),
            ("a|a\r\nb|b\r\n", "-- a|a\r\n-- b|b\r\n"),
        ];
        for (before, after) in table {
            assert_eq!(
                apply(before, ToggleComment).as_deref(),
                Some(after),
                "{before:?}"
            );
        }
        assert_eq!(apply("a\n  |\nb", ToggleComment), None);
    }

    #[test]
    fn nothing_moves_past_an_end_of_the_text() {
        for (command, text) in [(MoveUp, "a|a\nbb"), (MoveDown, "aa\nb|b"), (MoveUp, "|")] {
            assert_eq!(apply(text, command), None, "{command:?} {text:?}");
        }
    }
}
