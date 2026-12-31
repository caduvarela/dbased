//! Select next, skip, undo last cursor and select all occurrences, over a text and its
//! selections (docs/PROJECT.md 30.3 and 30.5). Pure: the editor applies what comes out.

use std::{collections::HashSet, iter, ops::Range};

/// A byte range and whether it is reversed, in the library's order: the first cursor first,
/// the others by position.
pub type Selected = (Range<usize>, bool);

/// What the four commands remember from one press to the next.
#[derive(Debug, Default)]
pub struct Occurrences {
    whole_words: bool,
    /// Where the search goes on.
    last: Option<Range<usize>>,
    steps: Vec<Step>,
    /// What we left; anything else starts over.
    shown: Vec<Selected>,
}

/// What one press changed, and the memory it had before.
#[derive(Debug)]
struct Step {
    removed: Vec<Selected>,
    added: Vec<Selected>,
    first: Selected,
    whole_words: bool,
    last: Option<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Select(Vec<Selected>),
    Nothing,
    TooMany { found: usize, limit: usize },
}

impl Occurrences {
    /// A cursor selects its word; a selection adds the next place with the same text.
    pub fn next(&mut self, text: &str, now: &[Selected], limit: usize) -> Outcome {
        self.follow(now);
        if let Some(words) = at_words(text, now) {
            return self.select_words(now, words, limit);
        }
        let Some((found, pattern)) = self.following(text, now, &ranges(now)) else {
            return Outcome::Nothing;
        };
        if now.len() >= limit {
            let taken = ranges(now);
            let free = free_matches(text, pattern, self.whole_words, 0, &taken).count();
            let found = now.len() + free;
            return Outcome::TooMany { found, limit };
        }
        let mut after = now.to_vec();
        after.push((found.clone(), false));
        self.commit(now, after, Some(found), self.whole_words, limit)
    }

    /// Lets go of the last one taken and takes the next.
    pub fn skip(&mut self, text: &str, now: &[Selected], limit: usize) -> Outcome {
        self.follow(now);
        if let Some(words) = at_words(text, now) {
            return self.select_words(now, words, limit);
        }
        let anchor = self.anchor(now);
        // @NOTE: the one let go is in no one's way, not even next to the one taken.
        let mut taken = ranges(now);
        taken.retain(|range| Some(range) != anchor.as_ref());
        let Some((found, _)) = self.following(text, now, &taken) else {
            return Outcome::Nothing;
        };
        let after = now
            .iter()
            .map(|selected| match Some(&selected.0) == anchor.as_ref() {
                true => (found.clone(), false),
                false => selected.clone(),
            })
            .collect();
        self.commit(now, after, Some(found), self.whole_words, limit)
    }

    /// Every occurrence, or none when there are more than the limit.
    pub fn all(&mut self, text: &str, now: &[Selected], limit: usize) -> Outcome {
        self.follow(now);
        let words = at_words(text, now);
        let whole_words = self.whole_words || words.is_some();
        let mut selected = words.unwrap_or_else(|| now.to_vec());
        let Some(pattern) = shared_text(text, &selected) else {
            // @NOTE: cursors on different words still select them.
            return self.commit(now, selected, None, whole_words, limit);
        };
        let taken = ranges(&selected);
        let mut free = free_matches(text, pattern, whole_words, 0, &taken);
        let room = limit.saturating_sub(selected.len());
        let added: Vec<Selected> = free.by_ref().take(room).map(|at| (at, false)).collect();
        let beyond = free.count();
        if beyond > 0 {
            let found = selected.len() + added.len() + beyond;
            return Outcome::TooMany { found, limit };
        }
        selected.extend(added);
        self.commit(now, selected, None, whole_words, limit)
    }

    /// Goes back one press of the other three; never changes text.
    pub fn undo_last(&mut self, now: &[Selected]) -> Outcome {
        self.follow(now);
        let Some(step) = self.steps.pop() else {
            return Outcome::Nothing;
        };
        let mut after = vec![step.first];
        after.extend(missing(&self.shown, &step.added));
        after.extend(step.removed);
        self.shown = in_order(after);
        self.whole_words = step.whole_words;
        self.last = step.last;
        Outcome::Select(self.shown.clone())
    }

    /// What the editor holds after applying an outcome, which may list them otherwise.
    pub fn applied(&mut self, shown: Vec<Selected>) {
        self.shown = shown;
    }

    /// Whether `now` is one word these commands selected from a cursor. The user did not pick
    /// that text, so it is not what they mean to run.
    pub fn selected_a_word(&self, now: &[Selected]) -> bool {
        self.whole_words && now.len() == 1 && self.shown == now
    }

    /// To be called on every edit.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// The occurrence to scroll to after a `Select`, when one press took a single one.
    pub fn newest(&self) -> Option<Range<usize>> {
        self.last.clone()
    }

    fn follow(&mut self, now: &[Selected]) {
        if self.shown == now {
            return;
        }
        self.forget();
        self.shown = now.to_vec();
    }

    fn anchor(&self, now: &[Selected]) -> Option<Range<usize>> {
        let remembered = self
            .last
            .clone()
            .filter(|last| now.iter().any(|(range, _)| range == last));
        remembered.or_else(|| now.last().map(|(range, _)| range.clone()))
    }

    /// The next free occurrence after the anchor, from the top after the end, and the text
    /// searched for.
    fn following<'a>(
        &self,
        text: &'a str,
        now: &[Selected],
        taken: &[Range<usize>],
    ) -> Option<(Range<usize>, &'a str)> {
        let pattern = shared_text(text, now)?;
        let anchor = self.anchor(now)?;
        let from = anchor.end;
        let search = |from| {
            let mut free = free_matches(text, pattern, self.whole_words, from, taken);
            free.find(|found| *found != anchor)
        };
        let found = search(from).or_else(|| search(0))?;
        Some((found, pattern))
    }

    fn select_words(&mut self, now: &[Selected], words: Vec<Selected>, limit: usize) -> Outcome {
        let last = match words.as_slice() {
            [(word, _)] => Some(word.clone()),
            _ => None,
        };
        self.commit(now, words, last, true, limit)
    }

    fn commit(
        &mut self,
        before: &[Selected],
        after: Vec<Selected>,
        last: Option<Range<usize>>,
        whole_words: bool,
        limit: usize,
    ) -> Outcome {
        let after = in_order(after);
        let Some(first) = before.first().cloned() else {
            return Outcome::Nothing;
        };
        if after == before {
            return Outcome::Nothing;
        }
        self.steps.push(Step {
            removed: missing(before, &after),
            added: missing(&after, before),
            first,
            whole_words: self.whole_words,
            last: self.last.take(),
        });
        let surplus = self.steps.len().saturating_sub(limit);
        self.steps.drain(..surplus);
        self.whole_words = whole_words;
        self.last = last;
        self.shown = after.clone();
        Outcome::Select(after)
    }
}

/// Those of `list` that are not in `other`.
fn missing(list: &[Selected], other: &[Selected]) -> Vec<Selected> {
    let other: HashSet<&Selected> = other.iter().collect();
    let absent = list.iter().filter(|selected| !other.contains(selected));
    absent.cloned().collect()
}

/// The first stays first, the others go by position, each once.
fn in_order(mut list: Vec<Selected>) -> Vec<Selected> {
    let Some(first) = list.first().cloned() else {
        return list;
    };
    list.sort_by_key(|(range, reversed)| (range.start, range.end, *reversed));
    list.dedup();
    list.retain(|selected| *selected != first);
    list.insert(0, first);
    list
}

fn ranges(list: &[Selected]) -> Vec<Range<usize>> {
    let mut ranges: Vec<_> = list.iter().map(|(range, _)| range.clone()).collect();
    ranges.sort_by_key(|range| range.start);
    ranges
}

/// The text every selection holds, when it is the same and not empty.
fn shared_text<'a>(text: &'a str, list: &[Selected]) -> Option<&'a str> {
    let (first, _) = list.first()?;
    let shared = text
        .get(first.clone())
        .filter(|shared| !shared.is_empty())?;
    let same = list
        .iter()
        .all(|(range, _)| text.get(range.clone()) == Some(shared));
    same.then_some(shared)
}

/// Each cursor on a word turned into that word; `None` when there is no cursor.
fn at_words(text: &str, now: &[Selected]) -> Option<Vec<Selected>> {
    if now.iter().all(|(range, _)| !range.is_empty()) {
        return None;
    }
    let words = now.iter().map(|selected| {
        let (range, _) = selected;
        let word = range.is_empty().then(|| word_at(text, range.start));
        word.flatten()
            .map_or_else(|| selected.clone(), |word| (word, false))
    });
    Some(in_order(words.collect()))
}

fn is_word_character(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// The word holding the offset or touching it on either side.
fn word_at(text: &str, at: usize) -> Option<Range<usize>> {
    let (before, after) = (text.get(..at)?, text.get(at..)?);
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, character)| is_word_character(*character))
        .last()
        .map_or(at, |(start, _)| start);
    let length = after.find(|character| !is_word_character(character));
    let end = at + length.unwrap_or(after.len());
    (start < end).then_some(start..end)
}

fn words(text: &str) -> impl Iterator<Item = Range<usize>> {
    let mut at = 0;
    iter::from_fn(move || {
        let start = at + text.get(at..)?.find(is_word_character)?;
        let rest = &text[start..];
        let length = rest.find(|character| !is_word_character(character));
        at = start + length.unwrap_or(rest.len());
        Some(start..at)
    })
}

/// The end of the taken range that `range` shares text with or touches; `taken` is sorted
/// and disjoint.
// @NOTE: the editor joins selections that touch, so one next to another cannot be held.
fn touched_end(taken: &[Range<usize>], range: &Range<usize>) -> Option<usize> {
    let at = taken.partition_point(|other| other.end < range.start);
    let other = taken.get(at).filter(|other| other.start <= range.end)?;
    Some(other.end)
}

/// The offset after the character at `at`, past the end of the text when there is none.
fn past(text: &str, at: usize) -> usize {
    let next = text.get(at..).and_then(|rest| rest.chars().next());
    at + next.map_or(1, char::len_utf8)
}

/// Occurrences from `from` on that neither overlap nor touch each other or anything taken,
/// in the same case.
fn free_matches<'a>(
    text: &'a str,
    pattern: &'a str,
    whole_words: bool,
    from: usize,
    taken: &'a [Range<usize>],
) -> Box<dyn Iterator<Item = Range<usize>> + 'a> {
    if whole_words {
        let matching = words(text).filter(move |word| {
            word.start >= from
                && &text[word.clone()] == pattern
                && touched_end(taken, word).is_none()
        });
        return Box::new(matching);
    }
    let mut at = from;
    Box::new(iter::from_fn(move || {
        loop {
            let start = at + text.get(at..)?.find(pattern)?;
            let found = start..start + pattern.len();
            let Some(end) = touched_end(taken, &found) else {
                at = past(text, found.end);
                return Some(found);
            };
            // @NOTE: anything starting before the taken range ends touches it too.
            at = past(text, end);
        }
    }))
}

#[cfg(test)]
#[path = "occurrences_tests.rs"]
mod tests;
