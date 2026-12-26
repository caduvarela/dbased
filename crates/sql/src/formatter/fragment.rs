//! What an editor needs to format a selection: the indentation it sits at, and where its
//! cursor goes.

use super::{FormatError, format_sql};
use crate::scanner::tokenize;
use crate::token::{Dialect, Token, TokenKind};

/// Formats a part of a script that sits at `indent`. `starts_line` says whether the part
/// begins at the start of its line, so that its first line takes the indentation too.
pub fn format_fragment(
    source: &str,
    dialect: Dialect,
    indent: &str,
    starts_line: bool,
) -> Result<String, FormatError> {
    // @NOTE: taking the indentation off first keeps what is left as written from drifting.
    let flush = reindent(source, dialect, indent, "");
    let formatted = format_sql(&flush, dialect)?;
    let mut indented = reindent(&formatted, dialect, "", indent);
    if starts_line {
        indented.insert_str(0, indent);
    }
    Ok(indented)
}

/// Replaces the indentation of every line that starts between two tokens, so that no string
/// or comment is touched.
fn reindent(source: &str, dialect: Dialect, from: &str, to: &str) -> String {
    let tokens = tokenize(source, dialect);
    // @NOTE: rows after `COPY ... FROM stdin` are data, where a leading blank counts.
    let holds_data = tokens
        .iter()
        .any(|token| token.text(source).eq_ignore_ascii_case("stdin"));
    if (from.is_empty() && to.is_empty()) || holds_data {
        return source.to_string();
    }
    let mut output = String::with_capacity(source.len());
    let mut strip = source.starts_with(from) && !from.is_empty();
    for token in tokens {
        let text = token.text(source);
        if token.kind != TokenKind::Whitespace {
            output.push_str(text);
            strip = false;
            continue;
        }
        let mut lines = text.split('\n');
        let first = lines.next().unwrap_or_default();
        let first = strip
            .then(|| first.strip_prefix(from))
            .flatten()
            .unwrap_or(first);
        strip = false;
        output.push_str(first);
        for line in lines {
            output.push('\n');
            let line = line.strip_prefix(from).unwrap_or(line);
            // @NOTE: an empty line stays empty.
            if !line.starts_with(['\r', '\n']) {
                output.push_str(to);
            }
            output.push_str(line);
        }
    }
    output
}

/// Where each token of a text went once only its whitespace and keyword case changed.
#[derive(Debug, Default)]
pub struct OffsetMap {
    /// The old and the new range of each token.
    tokens: Vec<(Token, Token)>,
    /// Old offsets where a line starts.
    lines: Vec<usize>,
}

impl OffsetMap {
    pub fn new(before: &str, after: &str, dialect: Dialect) -> Self {
        let significant = |source: &str| {
            let mut tokens = tokenize(source, dialect);
            tokens.retain(|token| token.kind != TokenKind::Whitespace);
            tokens
        };
        Self {
            tokens: significant(before)
                .into_iter()
                .zip(significant(after))
                .collect(),
            lines: before.match_indices('\n').map(|(at, _)| at + 1).collect(),
        }
    }

    /// The offset in the new text that stands at the same place among the tokens.
    pub fn carry(&self, offset: usize) -> usize {
        let next = self
            .tokens
            .partition_point(|(old, _)| old.span.end < offset);
        let previous = || {
            next.checked_sub(1)
                .and_then(|index| self.tokens.get(index))
                .map_or(0, |(_, new)| new.span.end)
        };
        let Some((old, new)) = self.tokens.get(next) else {
            return previous();
        };
        if offset >= old.span.start {
            return new.span.start + (offset - old.span.start).min(new.span.len());
        }
        // @NOTE: between tokens: stay with the one on the same line.
        let line_between = self.lines.partition_point(|&start| start <= offset)
            != self.lines.partition_point(|&start| start <= old.span.start);
        if line_between {
            previous()
        } else {
            new.span.start
        }
    }
}
