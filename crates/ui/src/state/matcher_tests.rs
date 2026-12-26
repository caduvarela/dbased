use super::*;

fn tier(query: &str, name: &str) -> Option<Tier> {
    match_lowercased(&normalize_query(query), &lowercase(name)).map(|found| found.tier)
}

fn highlighted<'a>(query: &str, name: &'a str) -> Vec<&'a str> {
    match_ranges(&normalize_query(query), name)
        .into_iter()
        .map(|range| &name[range])
        .collect()
}

#[test]
fn the_tiers_of_the_table() {
    assert_eq!(tier("orders", "orders"), Some(Tier::Exact));
    assert_eq!(tier("ord", "orders"), Some(Tier::Prefix));
    assert_eq!(tier("item", "order_item"), Some(Tier::WordStart));
    assert_eq!(tier("oi", "order_item"), Some(Tier::WordRuns));
    assert_eq!(tier("ordit", "order_item"), Some(Tier::WordRuns));
    assert_eq!(tier("oi", "invoice"), Some(Tier::Inside));
    assert_eq!(tier("odtm", "order_item"), Some(Tier::Scattered));
}

#[test]
fn a_later_word_start_beats_an_earlier_occurrence() {
    let found = match_lowercased("item", "lineitem_item");
    let found = found.map(|found| (found.tier, found.position));
    assert_eq!(found, Some((Tier::WordStart, 9)));
}

#[test]
fn letters_the_greedy_runs_jump_past_still_match() {
    // @NOTE: the jump to the word "b" leaves no "d" behind it.
    assert_eq!(tier("abd", "abxd_b"), Some(Tier::Scattered));
    assert_eq!(highlighted("abd", "abxd_b"), ["ab", "d"]);
}

#[test]
fn underscores_can_be_typed_or_skipped_and_spaces_do_not_matter() {
    assert_eq!(tier("order_item", "order_item"), Some(Tier::Exact));
    assert_eq!(tier("orderitem", "order_item"), Some(Tier::WordRuns));
    assert_eq!(tier("Order Item", "order_item"), Some(Tier::WordRuns));
}

#[test]
fn letters_out_of_order_do_not_match() {
    assert_eq!(tier("bat", "New tab"), None);
    assert_eq!(tier("new tabs", "New tab"), None);
}

#[test]
fn non_ascii_names_match_without_accent_folding() {
    assert_eq!(tier("ÇÃ", "Conexão e ação"), Some(Tier::Inside));
    assert_eq!(tier("ca", "ação"), None);
    assert_eq!(tier("ß", "New tab"), None);
    assert_eq!(highlighted("ÇÃ", "Conexão e AÇÃO"), ["ÇÃ"]);
    // @NOTE: 'İ' lowercases to two characters, so the offsets move.
    assert_eq!(highlighted("x", "İİx"), ["x"]);
}

#[test]
fn highlights_cover_what_matched() {
    assert_eq!(highlighted("ord", "Orders"), ["Ord"]);
    assert_eq!(highlighted("item", "order_item"), ["item"]);
    assert_eq!(highlighted("oi", "order_item"), ["o", "i"]);
    assert_eq!(highlighted("odtm", "order_item"), ["o", "d", "t", "m"]);
    assert_eq!(highlighted("zzz", "order_item"), Vec::<&str>::new());
    assert_eq!(highlighted("", "order_item"), Vec::<&str>::new());
}

/// The order of the box for plain titles: indices of the matching candidates, best first: by tier, position, shorter text, then the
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
fn word_starts_rank_above_scattered_letters() {
    assert_eq!(ranked("nc").first(), Some(&"New connection"));
    assert_eq!(ranked("ra").first(), Some(&"Run all"));
    assert_eq!(ranked("rc").first(), Some(&"Run current"));
}

#[test]
fn case_and_spaces_do_not_matter_when_ranking() {
    assert_eq!(ranked("NEWTAB"), ["New tab"]);
    assert_eq!(ranked("close t"), ["Close tab"]);
    assert!(ranked("zzz").is_empty());
}
