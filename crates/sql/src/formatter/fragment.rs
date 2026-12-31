//! What an editor needs: formatting a selection where it sits, and knowing where its cursor
//! goes.

use std::ops::Range;

use super::{FormatError, FormatStyle, format_sql_with, verify};
use crate::scanner::tokenize;
use crate::token::{Dialect, Token, TokenKind};

/// A part of a script and what to put there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replacement {
    pub range: Range<usize>,
    pub text: String,
}

/// Formats the tokens a selection touches, at the indentation they sit at. A token is taken
/// whole, and a dotted name with all its parts. `None` when the selection holds only blanks.
pub fn format_selection(
    script: &str,
    selection: Range<usize>,
    dialect: Dialect,
) -> Result<Option<Replacement>, FormatError> {
    format_selection_with(script, selection, dialect, FormatStyle::default())
}

/// `format_selection` with a style other than the default.
pub fn format_selection_with(
    script: &str,
    selection: Range<usize>,
    dialect: Dialect,
    style: impl Into<FormatStyle>,
) -> Result<Option<Replacement>, FormatError> {
    let Some(tokens) = touched(script, selection, dialect) else {
        return Ok(None);
    };
    let line_start = script[..tokens.start].rfind('\n').map_or(0, |at| at + 1);
    let before = &script[line_start..tokens.start];
    let blanks = before.len() - before.trim_start().len();
    let indent = &before[..blanks];
    let starts_line = blanks == before.len();

    let formatted = format_sql_with(
        &reindent(&script[tokens.clone()], dialect, indent, ""),
        dialect,
        style,
    )?;
    // @NOTE: a river may pad its first word, which only a line of its own has room for.
    let formatted = match starts_line {
        true => formatted.as_str(),
        false => formatted.trim_start_matches(' '),
    };
    let mut text = reindent(formatted, dialect, "", indent);
    if script.contains("\r\n") {
        text = crlf(&text, dialect);
    }
    let start = if starts_line {
        text.insert_str(0, indent);
        line_start
    } else {
        tokens.start
    };
    // @NOTE: the part may mean something else beside what surrounds it.
    let whole = [&script[..start], &text, &script[tokens.end..]].concat();
    verify::check(script, &whole, dialect)?;
    Ok(Some(Replacement {
        range: start..tokens.end,
        text,
    }))
}

fn touched(script: &str, selection: Range<usize>, dialect: Dialect) -> Option<Range<usize>> {
    let tokens = tokenize(script, dialect);
    let inside = |token: &Token| {
        token.kind != TokenKind::Whitespace
            && token.span.end > selection.start
            && token.span.start < selection.end
    };
    let mut first = tokens.iter().position(inside)?;
    let mut last = tokens.iter().rposition(inside)?;
    let dotted = |one: usize, two: usize| {
        [one, two].iter().any(|&at| tokens[at].text(script) == ".")
            && [one, two]
                .iter()
                .all(|&at| tokens[at].kind != TokenKind::Whitespace)
    };
    while first > 0 && dotted(first - 1, first) {
        first -= 1;
    }
    while last + 1 < tokens.len() && dotted(last, last + 1) {
        last += 1;
    }
    // @NOTE: a line comment holds the `\r` of its line break.
    let end = script[..tokens[last].span.end].trim_end_matches('\r').len();
    Some(tokens[first].span.start..end)
}

/// Replaces the indentation of every line that starts between two tokens, so that no string
/// or comment is touched.
fn reindent(source: &str, dialect: Dialect, from: &str, to: &str) -> String {
    let tokens = tokenize(source, dialect);
    // @NOTE: rows after `COPY ... FROM stdin` are data, where a leading blank counts.
    let holds_data = tokens
        .iter()
        .any(|token| token.text(source).eq_ignore_ascii_case("stdin"));
    if from == to || holds_data {
        return source.to_string();
    }
    let mut output = String::with_capacity(source.len());
    for token in tokens {
        let text = token.text(source);
        if token.kind != TokenKind::Whitespace {
            output.push_str(text);
            continue;
        }
        let mut lines = text.split('\n');
        output.push_str(lines.next().unwrap_or_default());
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

/// Gives the line breaks between tokens the `\r` the rest of the script has.
fn crlf(source: &str, dialect: Dialect) -> String {
    tokenize(source, dialect)
        .iter()
        .map(|token| {
            let text = token.text(source);
            match token.kind {
                TokenKind::Whitespace => text.replace("\r\n", "\n").replace('\n', "\r\n"),
                _ => text.to_string(),
            }
        })
        .collect()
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
        let line_of = |at: usize| self.lines.partition_point(|&start| start <= at);
        if line_of(offset) == line_of(old.span.start) {
            new.span.start
        } else {
            previous()
        }
    }
}
