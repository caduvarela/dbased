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
    let walk = walk_words(query, name, |_| {});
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
            walk_words(query, &lowered, &mut add);
        }
        // @NOTE: the same walk that ranked it: the greedy one unless it came to a dead end.
        Tier::Scattered => {
            if walk_words(query, &lowered, |_| {}).is_some() {
                walk_words(query, &lowered, &mut add);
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

fn is_subsequence(query: &str, name: &str) -> bool {
    let mut rest = name;
    query.chars().all(|wanted| match rest.find(wanted) {
        Some(at) => {
            rest = &rest[at + wanted.len_utf8()..];
            true
        }
        None => false,
    })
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
/// that starts with the character, else take its next occurrence.
fn walk_words(query: &str, name: &str, mut matched: impl FnMut(Range<usize>)) -> Option<Walk> {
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
            let word = rest
                .match_indices(wanted)
                .map(|(at, _)| from + at)
                .find(|at| is_word_start(name, *at));
            walk.all_at_word_starts &= word.is_some();
            match word {
                Some(at) => at,
                None => from + rest.find(wanted)?,
            }
        };
        from = at + wanted.len_utf8();
        matched(at..from);
    }
    Some(walk)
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

/// Indices of the matching candidates, best first: by tier, position, shorter text, then the
/// given order.
pub fn rank<'a>(query: &str, candidates: impl IntoIterator<Item = &'a str>) -> Vec<usize> {
    let query = normalize_query(query);
    let mut found: Vec<(Tier, u32, usize, usize)> = candidates
        .into_iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            if query.is_empty() {
                return Some((Tier::Prefix, 0, 0, index));
            }
            let Match { tier, position } = match_title(&query, candidate)?;
            Some((tier, position, candidate.len(), index))
        })
        .collect();
    found.sort_unstable();
    found.into_iter().map(|(_, _, _, index)| index).collect()
}

#[cfg(test)]
#[path = "matcher_tests.rs"]
mod tests;
