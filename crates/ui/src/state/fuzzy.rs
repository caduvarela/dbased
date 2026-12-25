//! Fuzzy matching for the command palette: the query's characters must appear in order.

const MATCH: i32 = 1;
const WORD_START: i32 = 8;
const CONSECUTIVE: i32 = 5;
const GAP: i32 = 1;

/// How well `query` matches `candidate`, higher is better; `None` when it does not.
/// Case and whitespace in the query are ignored.
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    let wanted: Vec<char> = query
        .chars()
        .filter(|character| !character.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if wanted.is_empty() {
        return Some(0);
    }
    let characters: Vec<char> = candidate.chars().flat_map(char::to_lowercase).collect();
    // @NOTE: `best[position]`: the best score with the latest query character matched there.
    let mut best = first_matches(wanted[0], &characters);
    for character in &wanted[1..] {
        best = next_matches(*character, &characters, &best);
    }
    best.into_iter().flatten().max()
}

/// Indices of the matching candidates, best first. On a tie a candidate that is exactly the
/// query wins, else the given order holds.
pub fn rank<'a>(query: &str, candidates: impl IntoIterator<Item = &'a str>) -> Vec<usize> {
    let wanted = query.trim().to_lowercase();
    let mut scored: Vec<(usize, i32, bool)> = candidates
        .into_iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            let score = fuzzy_score(query, candidate)?;
            Some((index, score, candidate.to_lowercase() == wanted))
        })
        .collect();
    scored.sort_by_key(|(_, score, exact)| (std::cmp::Reverse(*score), !*exact));
    scored.into_iter().map(|(index, _, _)| index).collect()
}

fn position_score(characters: &[char], position: usize) -> i32 {
    let starts_word = position == 0 || !characters[position - 1].is_alphanumeric();
    if starts_word {
        MATCH + WORD_START
    } else {
        MATCH
    }
}

fn first_matches(wanted: char, characters: &[char]) -> Vec<Option<i32>> {
    characters
        .iter()
        .enumerate()
        .map(|(position, character)| {
            (*character == wanted).then(|| position_score(characters, position))
        })
        .collect()
}

fn next_matches(wanted: char, characters: &[char], previous: &[Option<i32>]) -> Vec<Option<i32>> {
    (0..characters.len())
        .map(|position| {
            if characters[position] != wanted {
                return None;
            }
            let reached = previous[..position]
                .iter()
                .enumerate()
                .filter_map(|(earlier, score)| {
                    let skipped = position - earlier - 1;
                    let link = match skipped {
                        0 => CONSECUTIVE,
                        _ => -GAP * i32::try_from(skipped).unwrap_or(i32::MAX / 2),
                    };
                    Some(score.as_ref()?.saturating_add(link))
                })
                .max()?;
            Some(reached.saturating_add(position_score(characters, position)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TITLES: [&str; 5] = [
        "New tab",
        "Close tab",
        "Run current",
        "Run all",
        "New connection",
    ];

    fn ranked(query: &str) -> Vec<&'static str> {
        rank(query, TITLES)
            .into_iter()
            .map(|index| TITLES[index])
            .collect()
    }

    #[test]
    fn an_empty_query_keeps_every_candidate_in_order() {
        assert_eq!(ranked(""), TITLES);
        assert_eq!(ranked("  "), TITLES);
    }

    #[test]
    fn characters_must_appear_in_order() {
        assert!(fuzzy_score("nwtb", "New tab").is_some());
        assert!(fuzzy_score("bat", "New tab").is_none());
        assert!(fuzzy_score("new tabs", "New tab").is_none());
    }

    #[test]
    fn word_starts_rank_above_scattered_letters() {
        assert_eq!(ranked("nc").first(), Some(&"New connection"));
        assert_eq!(ranked("ra").first(), Some(&"Run all"));
        assert_eq!(ranked("rc").first(), Some(&"Run current"));
    }

    #[test]
    fn case_and_spaces_do_not_matter() {
        assert_eq!(ranked("NEWTAB"), ["New tab"]);
        assert_eq!(ranked("close t"), ["Close tab"]);
    }

    #[test]
    fn non_ascii_text_matches() {
        assert!(fuzzy_score("ÇÃ", "Conexão e ação").is_some());
        assert!(fuzzy_score("ß", "New tab").is_none());
    }

    #[test]
    fn no_match_yields_nothing() {
        assert!(ranked("zzz").is_empty());
    }
}
