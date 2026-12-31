//! What the dialog writes of a run's SQL: one line for its row, a few for the preview, and
//! where the searched words are (docs/PROJECT.md 20.2).

use std::ops::Range;

/// A search looks at no more than this much of what is typed (20.3).
const SEARCH_CHARACTERS: usize = 500;
/// A match further into a row than this would be cut off.
const SEEN_CHARACTERS: usize = 60;
/// What is kept in front of a match that a long line hides.
const LEAD_CHARACTERS: usize = 20;
/// Far more than a row is wide; the rest is never drawn.
const ROW_CHARACTERS: usize = 200;
const PREVIEW_LINES: usize = 8;
const PREVIEW_CHARACTERS: usize = 160;
const CUT: &str = "… ";

/// A line to draw and the byte ranges of it that matched.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub highlights: Vec<Range<usize>>,
}

/// The words of a search, as `LIKE` compares them: only ASCII letters ignore case.
pub fn words(query: &str) -> Vec<String> {
    let used: String = query.chars().take(SEARCH_CHARACTERS).collect();
    used.split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect()
}

/// The first byte of `sql` where any of the words is.
pub fn first_match(sql: &str, words: &[String]) -> Option<usize> {
    // @NOTE: lowering ASCII keeps every byte where it was.
    let lowered = sql.to_ascii_lowercase();
    words
        .iter()
        .filter_map(|word| lowered.find(word.as_str()))
        .min()
}

/// The whole text as one line, starting at the matching line when the match would not show.
pub fn row_line(sql: &str, words: &[String]) -> Line {
    let start = first_match(sql, words).and_then(|found| hidden_start(sql, found));
    let text = match start {
        Some(start) => format!("{CUT}{}", collapsed(&sql[start..], ROW_CHARACTERS)),
        None => collapsed(sql, ROW_CHARACTERS),
    };
    line(text, words)
}

/// At most eight lines, from the one with the first match.
pub fn preview(sql: &str, words: &[String]) -> Vec<Line> {
    let found = first_match(sql, words);
    let line_start = found.map_or(0, |found| start_of_line(sql, found));
    // @NOTE: a match far into its own line is brought into sight.
    let cut_start = found
        .filter(|found| exceeds(&sql[line_start..*found], PREVIEW_CHARACTERS / 2))
        .map(|found| before(sql, found, LEAD_CHARACTERS));
    let shown = &sql[cut_start.unwrap_or(line_start)..];
    let mut lines: Vec<Line> = shown
        .lines()
        .take(PREVIEW_LINES)
        .map(|text| line(shortened(text, PREVIEW_CHARACTERS), words))
        .collect();
    if let Some(first) = lines.first_mut().filter(|_| cut_start.is_some()) {
        *first = line(format!("{CUT}{}", first.text), words);
    }
    lines
}

/// Where a row must start for the match at `found` to show, if not at the start.
fn hidden_start(sql: &str, found: usize) -> Option<usize> {
    if !exceeds(&sql[..found], SEEN_CHARACTERS) {
        return None;
    }
    let line_start = start_of_line(sql, found);
    if exceeds(&sql[line_start..found], SEEN_CHARACTERS) {
        return Some(before(sql, found, LEAD_CHARACTERS));
    }
    Some(line_start)
}

fn start_of_line(sql: &str, at: usize) -> usize {
    sql[..at].rfind('\n').map_or(0, |newline| newline + 1)
}

/// `characters` before the byte `at`.
fn before(sql: &str, at: usize, characters: usize) -> usize {
    sql[..at]
        .char_indices()
        .rev()
        .nth(characters - 1)
        .map_or(0, |(index, _)| index)
}

fn exceeds(text: &str, characters: usize) -> bool {
    collapsed(text, characters + 1).chars().count() > characters
}

/// Line breaks and runs of spaces as one space, cut after `limit` characters.
fn collapsed(text: &str, limit: usize) -> String {
    let mut shown = String::new();
    let mut length = 0;
    let mut gap = false;
    for character in text.chars() {
        if character.is_whitespace() {
            gap = length > 0;
            continue;
        }
        if gap {
            shown.push(' ');
            length += 1;
            gap = false;
        }
        if length >= limit {
            break;
        }
        shown.push(character);
        length += 1;
    }
    shown
}

fn shortened(text: &str, limit: usize) -> String {
    let kept: String = text.chars().take(limit).collect();
    let kept = kept.replace('\t', "    ").trim_end().to_string();
    if text.chars().nth(limit).is_some() {
        return format!("{kept}…");
    }
    kept
}

fn line(text: String, words: &[String]) -> Line {
    let highlights = highlights(&text, words);
    Line { text, highlights }
}

/// Every place of every word, in order, overlaps joined.
fn highlights(text: &str, words: &[String]) -> Vec<Range<usize>> {
    let lowered = text.to_ascii_lowercase();
    let mut found: Vec<Range<usize>> = words
        .iter()
        .flat_map(|word| {
            lowered
                .match_indices(word.as_str())
                .map(|(start, matched)| start..start + matched.len())
        })
        .collect();
    found.sort_by_key(|range| range.start);
    let mut joined: Vec<Range<usize>> = Vec::new();
    for range in found {
        match joined.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => joined.push(range),
        }
    }
    joined
}
