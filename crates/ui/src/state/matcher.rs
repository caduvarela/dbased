//! How typed text matches a name, for the search box (docs/PROJECT.md 14.4). Text is
//! lowercased, white space in the query is dropped, and a match falls in one of six tiers.

use std::ops::Range;

/// Best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    Exact,
    Prefix,
    /// Contained, at a word start.
    WordStart,
    /// In order, every run starting at a word start.
    WordRuns,
    /// Contained anywhere else.
    Inside,
    Scattered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub tier: Tier,
    /// Where a contained match starts, or the number of runs; less is better.
    pub position: u32,
}

/// The only way text is lowercased here: query, names and highlights must agree.
pub fn lowercase(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// The query as it is compared: lowercase, without white space.
pub fn normalize_query(query: &str) -> String {
    query
        .chars()
        .filter(|character| !character.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Matches a normalized query against a lowercased name. An empty query matches everything.
pub fn match_lowercased(query: &str, name: &str) -> Option<Match> {
    let found = |tier, position: usize| {
        let position = u32::try_from(position).unwrap_or(u32::MAX);
        Some(Match { tier, position })
    };
    if query.is_empty() {
        return found(Tier::Prefix, 0);
    }
    // @NOTE: most names fail here, on one scan.
    if !is_subsequence(query, name) {
        return None;
    }
    if name.starts_with(query) {
        let tier = if name.len() == query.len() {
            Tier::Exact
        } else {
            Tier::Prefix
        };
        return found(tier, 0);
    }
    let mut occurrences = name.match_indices(query).map(|(at, _)| at).peekable();
    let first_occurrence = occurrences.peek().copied();
    if let Some(at) = occurrences.find(|at| is_word_start(name, *at)) {
        return found(Tier::WordStart, at);
    }
    // @NOTE: one character inside a word cannot start a run; short queries hit most names.
    if let Some(at) = first_occurrence
        && query.chars().nth(1).is_none()
    {
        return found(Tier::Inside, at);
    }
    // @NOTE: a contained match only loses to runs that all start words, so the walk gives up
    // at the first that does not: most of a large catalog ends here.
    let walk = walk_words(query, name, first_occurrence.is_some(), |_| {});
    if let Some(walk) = &walk
        && walk.all_at_word_starts
    {
        return found(Tier::WordRuns, walk.runs);
    }
    if let Some(at) = first_occurrence {
        return found(Tier::Inside, at);
    }
    let walk = walk.or_else(|| walk_forward(query, name, |_| {}))?;
    found(Tier::Scattered, walk.runs)
}

/// Like `match_lowercased` for a title of several words, where typing it all without its
/// spaces is exact too.
pub fn match_title(query: &str, title: &str) -> Option<Match> {
    if !query.is_empty() && normalize_query(title) == query {
        return Some(Match {
            tier: Tier::Exact,
            position: 0,
        });
    }
    match_lowercased(query, &lowercase(title))
}

/// The byte ranges of `name`, as written, that the normalized query matched; empty when it
/// does not match.
pub fn match_ranges(query: &str, name: &str) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    let lowered = lowercase(name);
    let Some(found) = match_lowercased(query, &lowered) else {
        return Vec::new();
    };
    let mut matched: Vec<Range<usize>> = Vec::new();
    let mut add = |at: Range<usize>| match matched.last_mut() {
        Some(last) if last.end >= at.start => last.end = at.end,
        _ => matched.push(at),
    };
    match found.tier {
        Tier::Exact | Tier::Prefix => add(0..query.len()),
        Tier::WordStart | Tier::Inside => {
            let start = found.position as usize;
            add(start..start + query.len());
        }
        Tier::WordRuns => {
            walk_words(query, &lowered, false, &mut add);
        }
        // @NOTE: the same walk that ranked it: the greedy one unless it came to a dead end.
        Tier::Scattered => {
            if walk_words(query, &lowered, false, |_| {}).is_some() {
                walk_words(query, &lowered, false, &mut add);
            } else {
                walk_forward(query, &lowered, &mut add);
            }
        }
    }
    original_ranges(name, &matched)
}

/// Maps ranges of the lowercased text back to `name`: lowercasing can change byte lengths.
fn original_ranges(name: &str, lowered: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut lowered_at = 0;
    for (start, character) in name.char_indices() {
        let length: usize = character.to_lowercase().map(char::len_utf8).sum();
        let covered = lowered
            .iter()
            .any(|range| range.start < lowered_at + length && range.end > lowered_at);
        lowered_at += length;
        if !covered {
            continue;
        }
        let end = start + character.len_utf8();
        match ranges.last_mut() {
            Some(last) if last.end == start => last.end = end,
            _ => ranges.push(start..end),
        }
    }
    ranges
}

// @NOTE: bytes are much cheaper than characters and never miss; the rare false yes for
// non-ASCII text is rejected by the walks, which compare characters.
fn is_subsequence(query: &str, name: &str) -> bool {
    let mut rest = name.bytes();
    query
        .bytes()
        .all(|wanted| rest.any(|found| found == wanted))
}

/// A word starts at the first character and after one that is neither letter nor digit.
fn is_word_start(name: &str, at: usize) -> bool {
    name[..at]
        .chars()
        .next_back()
        .is_none_or(|previous| !previous.is_alphanumeric())
}

struct Walk {
    runs: usize,
    all_at_word_starts: bool,
}

/// Greedy runs, without backtracking: continue the current run, else jump to the next word
/// that starts with the character, else take its next occurrence, or give up when
/// `only_word_starts`.
fn walk_words(
    query: &str,
    name: &str,
    only_word_starts: bool,
    mut matched: impl FnMut(Range<usize>),
) -> Option<Walk> {
    let mut walk = Walk {
        runs: 0,
        all_at_word_starts: true,
    };
    let mut from = 0;
    for wanted in query.chars() {
        let rest = &name[from..];
        let continues = walk.runs > 0 && rest.starts_with(wanted);
        let at = if continues {
            from
        } else {
            walk.runs += 1;
            let (first, word) = occurrences_in_words(wanted, name, from);
            if only_word_starts && word.is_none() {
                return None;
            }
            walk.all_at_word_starts &= word.is_some();
            word.or(first)?
        };
        from = at + wanted.len_utf8();
        matched(at..from);
    }
    Some(walk)
}

/// The first occurrence of `wanted` from `from` on, and the first that starts a word.
fn occurrences_in_words(wanted: char, name: &str, from: usize) -> (Option<usize>, Option<usize>) {
    // @NOTE: names are walked on every keystroke, and a byte loop is several times faster
    // than the string searcher on text this short.
    if wanted.is_ascii() {
        let bytes = name.as_bytes();
        let mut first = None;
        for (at, byte) in bytes.iter().enumerate().skip(from) {
            if char::from(*byte) != wanted {
                continue;
            }
            first = first.or(Some(at));
            if is_word_start(name, at) {
                return (first, Some(at));
            }
        }
        return (first, None);
    }
    let mut occurrences = name[from..].match_indices(wanted).map(|(at, _)| from + at);
    let first = occurrences.next();
    let mut all = first.into_iter().chain(occurrences);
    (first, all.find(|at| is_word_start(name, *at)))
}

/// The earliest occurrence of every character in turn: finds what `walk_words` jumped past.
fn walk_forward(query: &str, name: &str, mut matched: impl FnMut(Range<usize>)) -> Option<Walk> {
    let mut walk = Walk {
        runs: 0,
        all_at_word_starts: false,
    };
    let mut from = 0;
    for wanted in query.chars() {
        let at = from + name[from..].find(wanted)?;
        walk.runs += usize::from(walk.runs == 0 || at != from);
        from = at + wanted.len_utf8();
        matched(at..from);
    }
    Some(walk)
}

#[cfg(test)]
#[path = "matcher_tests.rs"]
mod tests;
