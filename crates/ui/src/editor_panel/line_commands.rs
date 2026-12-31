//! Moving, copying and commenting whole lines, as VS Code does (docs/PROJECT.md 9.4), at
//! every cursor and as one step to undo (30.4).

use std::ops::{Range, RangeInclusive};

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

/// One replacement, and where the selections are after it, in the order they were given.
#[derive(Debug, PartialEq, Eq)]
struct LineEdit {
    range: Range<usize>,
    replacement: String,
    selections: Vec<Range<usize>>,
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
            let (selections, reversed): (Vec<_>, Vec<_>) = editor.selections().into_iter().unzip();
            let Some(edit) = line_edit(&text, &selections, command) else {
                return;
            };
            // @NOTE: the group remembers every selection, so one undo brings all back.
            editor.begin_undo_group();
            let range = utf16_offset(&text, edit.range.start)..utf16_offset(&text, edit.range.end);
            editor.replace_text_in_range(Some(range), &edit.replacement, window, cx);
            let first = edit.selections.first().cloned().unwrap_or_default();
            let caret = if reversed.first() == Some(&true) {
                first.start
            } else {
                first.end
            };
            // @NOTE: the layout still holds the text as it was, so the caret's new place
            // is reckoned from the old one.
            let old_caret = editor.cursor();
            let old_bounds = editor.range_to_bounds(&(old_caret..old_caret));
            let old_line = line_number(&text, old_caret);
            editor.set_selections(edit.selections.into_iter().zip(reversed).collect(), cx);
            editor.end_undo_group();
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

/// The lines `selections` touch, as blocks in the order of the text. Lines next to each
/// other are one block, which moves and copies as a whole.
fn blocks(lines: &Lines, selections: &[Range<usize>]) -> Vec<RangeInclusive<usize>> {
    let mut touched: Vec<(usize, usize)> = selections
        .iter()
        .map(|selection| {
            let first = lines.line_of(selection.start);
            let mut last = lines.line_of(selection.end);
            // @NOTE: a selection that ends before a line's first character does not take it
            // along.
            if last > first && selection.end == lines.start(last) {
                last -= 1;
            }
            (first, last)
        })
        .collect();
    touched.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(touched.len());
    for (first, last) in touched {
        match merged.last_mut() {
            Some(block) if first <= block.1 + 1 => block.1 = block.1.max(last),
            _ => merged.push((first, last)),
        }
    }
    merged
        .into_iter()
        .map(|(first, last)| first..=last)
        .collect()
}

/// What `command` does to the lines the selections touch. Nothing moves when any of them is
/// at that end of the text.
fn line_edit(text: &str, selections: &[Range<usize>], command: LineCommand) -> Option<LineEdit> {
    let lines = Lines::of(text);
    let blocks = blocks(&lines, selections);
    let top = *blocks.first()?.start();
    let bottom = *blocks.last()?.end();
    match command {
        LineCommand::MoveUp => {
            let above = top.checked_sub(1)?;
            let mut order: Vec<usize> = (above..=bottom).collect();
            for block in &blocks {
                order[block.start() - 1 - above..=block.end() - above].rotate_left(1);
            }
            Some(moved(&lines, above..=bottom, order, selections, |line| {
                line - 1
            }))
        }
        LineCommand::MoveDown => {
            let below = bottom + 1;
            if below >= lines.count() {
                return None;
            }
            let mut order: Vec<usize> = (top..=below).collect();
            for block in &blocks {
                order[block.start() - top..=block.end() + 1 - top].rotate_right(1);
            }
            Some(moved(&lines, top..=below, order, selections, |line| {
                line + 1
            }))
        }
        LineCommand::ToggleComment => comment::toggled(&lines, &blocks, selections),
        LineCommand::CopyUp | LineCommand::CopyDown => {
            Some(copied(&lines, &blocks, selections, command))
        }
    }
}

/// Rewrites the lines of `span` with their contents in `order`.
fn moved(
    lines: &Lines,
    span: RangeInclusive<usize>,
    order: Vec<usize>,
    selections: &[Range<usize>],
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
    let selections = selections
        .iter()
        .map(|selection| follow(selection.start)..follow(selection.end))
        .collect();
    LineEdit {
        selections,
        range,
        replacement,
    }
}

/// Puts a second copy of each block next to it. The upper copy takes the place of the
/// original, so only a copy downwards moves its selection past it.
fn copied(
    lines: &Lines,
    blocks: &[RangeInclusive<usize>],
    selections: &[Range<usize>],
    command: LineCommand,
) -> LineEdit {
    // @NOTE: the last line has no break of its own; the first one says which is in use.
    let line_break = Some(lines.line_break(0))
        .filter(|line_break| !line_break.is_empty())
        .unwrap_or("\n");
    let start = blocks
        .first()
        .map_or(0, |block| lines.start(*block.start()));
    let mut replacement = String::new();
    let mut copied_to = start;
    // Where each block starts, and what the copies before it and its own add.
    let mut shifts = Vec::with_capacity(blocks.len());
    let mut added = 0;
    for block in blocks {
        let from = lines.start(*block.start());
        replacement.push_str(&lines.text[copied_to..from]);
        replacement.push_str(&lines.text[from..lines.content_end(*block.end())]);
        replacement.push_str(line_break);
        copied_to = from;
        let length = lines.content_end(*block.end()) - from + line_break.len();
        let shift = match command {
            LineCommand::CopyDown => added + length,
            _ => added,
        };
        shifts.push((from, shift));
        added += length;
    }
    let selections = selections
        .iter()
        .map(|selection| {
            let block = shifts.partition_point(|(from, _)| *from <= selection.start);
            let shift = block.checked_sub(1).map_or(0, |block| shifts[block].1);
            selection.start + shift..selection.end + shift
        })
        .collect();
    LineEdit {
        range: start..copied_to,
        selections,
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
        let edit = line_edit(&text, std::slice::from_ref(&selection), command)?;
        text.replace_range(edit.range, &edit.replacement);
        Some(mark(&text, edit.selections[0].clone()))
    }

    /// The same with a cursor at each `|`.
    fn apply_at_cursors(marked: &str, command: LineCommand) -> Option<String> {
        let mut text = String::new();
        let mut cursors = Vec::new();
        for (index, part) in marked.split('|').enumerate() {
            if index > 0 {
                cursors.push(text.len()..text.len());
            }
            text.push_str(part);
        }
        let edit = line_edit(&text, &cursors, command)?;
        text.replace_range(edit.range, &edit.replacement);
        for cursor in edit.selections.iter().rev() {
            text.insert(cursor.start, '|');
        }
        Some(text)
    }

    #[test]
    fn every_cursor_takes_its_line_along() {
        let table = [
            (MoveDown, "a|a\nbb\nc|c\ndd", Some("bb\na|a\ndd\nc|c")),
            (MoveUp, "aa\nb|b\ncc\nd|d", Some("b|b\naa\nd|d\ncc")),
            // Lines next to each other go as one block.
            (MoveDown, "a|a\nb|b\ncc", Some("cc\na|a\nb|b")),
            // Two cursors on one line move it once.
            (MoveDown, "a|a|\nbb", Some("bb\na|a|")),
            (MoveUp, "a|a\nbb\nc|c", None),
            (MoveDown, "a|a\nbb\nc|c", None),
            (CopyDown, "a|a\nbb\nc|c", Some("aa\na|a\nbb\ncc\nc|c")),
            (CopyUp, "a|a\nbb\nc|c", Some("a|a\naa\nbb\nc|c\ncc")),
            (
                CopyDown,
                "a|a\r\nbb\r\nc|c",
                Some("aa\r\na|a\r\nbb\r\ncc\r\nc|c"),
            ),
            (
                ToggleComment,
                "a|a\nbb\n  c|c",
                Some("-- a|a\nbb\n  -- c|c"),
            ),
            (
                ToggleComment,
                "-- a|a\nbb\n  -- c|c",
                Some("a|a\nbb\n  c|c"),
            ),
            // One line that is not a comment makes all of them comments.
            (
                ToggleComment,
                "-- a|a\nbb\nc|c",
                Some("-- -- a|a\nbb\n-- c|c"),
            ),
        ];
        for (command, before, after) in table {
            assert_eq!(
                apply_at_cursors(before, command).as_deref(),
                after,
                "{command:?} {before:?}"
            );
        }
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
