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

/// The lines of a block that are not blank, as their start and content.
fn written<'a>(lines: &Lines<'a>, block: &RangeInclusive<usize>) -> Vec<(usize, &'a str)> {
    block
        .clone()
        .map(|line| (lines.start(line), lines.content(line)))
        .filter(|(_, content)| !content.trim().is_empty())
        .collect()
}

/// Comments the lines of each block at its smallest indentation, or uncomments them when
/// those of every block are comments already. Blank lines are left alone, and `None` means
/// there is nothing else.
pub(super) fn toggled(
    lines: &Lines,
    blocks: &[RangeInclusive<usize>],
    selections: &[Range<usize>],
) -> Option<LineEdit> {
    let written: Vec<Vec<(usize, &str)>> =
        blocks.iter().map(|block| written(lines, block)).collect();
    let all_comments = written
        .iter()
        .flatten()
        .all(|(_, content)| content.trim_start().starts_with(MARKER));
    let mut changes = Vec::new();
    for block in &written {
        let Some(indent) = block.iter().map(|(_, content)| indent_of(content)).min() else {
            continue;
        };
        changes.extend(block.iter().map(|&(start, content)| match all_comments {
            true => uncommented(start, content),
            false => Change {
                at: start + indent,
                removed: 0,
                inserted: INSERTED,
            },
        }));
    }
    if changes.is_empty() {
        return None;
    }

    let range = lines.start(*blocks.first()?.start())..lines.content_end(*blocks.last()?.end());
    let mut replacement = lines.text[range.clone()].to_string();
    for change in changes.iter().rev() {
        let at = change.at - range.start;
        replacement.replace_range(at..at + change.removed, change.inserted);
    }
    let follow = |offset: usize, is_cursor: bool| {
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
    let selections = selections
        .iter()
        .map(|selection| {
            let is_cursor = selection.is_empty();
            follow(selection.start, is_cursor)..follow(selection.end, is_cursor)
        })
        .collect();
    Some(LineEdit {
        selections,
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
