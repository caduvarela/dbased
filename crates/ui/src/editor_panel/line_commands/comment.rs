//! Commenting whole lines with `--` and back, the same in every dialect.

use std::ops::{Range, RangeInclusive};

use super::{LineEdit, Lines};

const MARKER: &str = "--";
/// MySQL takes `--` for a comment only before a blank.
const INSERTED: &str = "-- ";

/// What happens to one line: `removed` bytes at `at` give way to `inserted`.
struct Change {
    at: usize,
    removed: usize,
    inserted: &'static str,
}

/// Comments the lines of `span` at their smallest indentation, or uncomments them when all
/// are comments already. Blank lines are left alone, and `None` means there is nothing else.
pub(super) fn toggled(
    lines: &Lines,
    span: RangeInclusive<usize>,
    selection: Range<usize>,
) -> Option<LineEdit> {
    let written: Vec<(usize, &str)> = span
        .clone()
        .map(|line| (lines.start(line), lines.content(line)))
        .filter(|(_, content)| !content.trim().is_empty())
        .collect();
    let indent = written
        .iter()
        .map(|(_, content)| indent_of(content))
        .min()?;
    let all_comments = written
        .iter()
        .all(|(_, content)| content.trim_start().starts_with(MARKER));
    let changes: Vec<Change> = written
        .iter()
        .map(|&(start, content)| match all_comments {
            true => uncommented(start, content),
            false => Change {
                at: start + indent,
                removed: 0,
                inserted: INSERTED,
            },
        })
        .collect();

    let range = lines.start(*span.start())..lines.content_end(*span.end());
    let mut replacement = lines.text[range.clone()].to_string();
    for change in changes.iter().rev() {
        let at = change.at - range.start;
        replacement.replace_range(at..at + change.removed, change.inserted);
    }
    let is_cursor = selection.is_empty();
    let follow = |offset: usize| {
        let (added, removed) = changes.iter().fold((0, 0), |(added, removed), change| {
            // @NOTE: a selection that starts where the marker goes takes the marker in.
            let is_after = offset > change.at || (is_cursor && offset == change.at);
            if !is_after {
                return (added, removed);
            }
            let gone = change.removed.min(offset - change.at);
            (added + change.inserted.len(), removed + gone)
        });
        offset + added - removed
    };
    Some(LineEdit {
        selection: follow(selection.start)..follow(selection.end),
        range,
        replacement,
    })
}

fn indent_of(content: &str) -> usize {
    content.len() - content.trim_start().len()
}

fn uncommented(start: usize, content: &str) -> Change {
    let indent = indent_of(content);
    let has_blank = content[indent..].starts_with(INSERTED);
    Change {
        at: start + indent,
        removed: if has_blank { INSERTED } else { MARKER }.len(),
        inserted: "",
    }
}
