use super::*;

const LIMIT: usize = 500;

fn cursor(at: usize) -> Selected {
    (at..at, false)
}

fn span(range: Range<usize>) -> Selected {
    (range, false)
}

fn selected(outcome: Outcome) -> Vec<Selected> {
    match outcome {
        Outcome::Select(list) => list,
        other => panic!("expected a selection, got {other:?}"),
    }
}

fn starts(list: &[Selected]) -> Vec<usize> {
    list.iter().map(|(range, _)| range.start).collect()
}

#[test]
fn a_cursor_takes_its_word_from_either_end_or_the_middle() {
    for at in [2, 3, 4] {
        let mut memory = Occurrences::default();
        let list = selected(memory.next("a.id_1 = 2", &[cursor(at)], LIMIT));
        assert_eq!(list, [span(2..6)]);
        assert_eq!(memory.newest(), Some(2..6));
    }
}

#[test]
fn a_cursor_away_from_any_word_and_an_empty_text_do_nothing() {
    let mut memory = Occurrences::default();
    for (text, now) in [("", cursor(0)), ("a  =  b", cursor(2))] {
        assert_eq!(
            memory.next(text, std::slice::from_ref(&now), LIMIT),
            Outcome::Nothing
        );
        assert_eq!(
            memory.skip(text, std::slice::from_ref(&now), LIMIT),
            Outcome::Nothing
        );
        assert_eq!(memory.all(text, &[now], LIMIT), Outcome::Nothing);
    }
    assert_eq!(memory.next("abc", &[], LIMIT), Outcome::Nothing);
    assert_eq!(memory.undo_last(&[cursor(0)]), Outcome::Nothing);
}

#[test]
fn from_a_cursor_only_whole_words_and_from_a_selection_anywhere() {
    let text = "id grid id_2 id";
    let mut memory = Occurrences::default();
    let word = selected(memory.next(text, &[cursor(0)], LIMIT));
    let two = selected(memory.next(text, &word, LIMIT));
    assert_eq!(starts(&two), [0, 13]);
    assert_eq!(memory.next(text, &two, LIMIT), Outcome::Nothing);

    let mut memory = Occurrences::default();
    let all = selected(memory.all(text, &[span(0..2)], LIMIT));
    assert_eq!(starts(&all), [0, 5, 8, 13]);
}

#[test]
fn the_case_must_be_the_same() {
    let text = "id ID Id id";
    let mut memory = Occurrences::default();
    let all = selected(memory.all(text, &[cursor(0)], LIMIT));
    assert_eq!(starts(&all), [0, 9]);
}

#[test]
fn the_search_goes_on_from_the_top_after_the_end() {
    let text = "x x x";
    let mut memory = Occurrences::default();
    let one = selected(memory.next(text, &[span(2..3)], LIMIT));
    assert_eq!(starts(&one), [2, 4]);
    let two = selected(memory.next(text, &one, LIMIT));
    assert_eq!(starts(&two), [2, 0, 4]);
    assert_eq!(memory.newest(), Some(0..1));
    assert_eq!(memory.next(text, &two, LIMIT), Outcome::Nothing);
}

#[test]
fn a_reversed_first_selection_stays_first_and_reversed() {
    let mut memory = Occurrences::default();
    let list = selected(memory.next("ab ab", &[(3..5, true)], LIMIT));
    assert_eq!(list, [(3..5, true), span(0..2)]);
}

#[test]
fn selections_with_different_texts_do_nothing() {
    let mut memory = Occurrences::default();
    let now = [span(0..1), span(2..3)];
    assert_eq!(memory.next("a b a b", &now, LIMIT), Outcome::Nothing);
    assert_eq!(memory.skip("a b a b", &now, LIMIT), Outcome::Nothing);
    assert_eq!(memory.all("a b a b", &now, LIMIT), Outcome::Nothing);
}

#[test]
fn several_cursors_take_their_words_first() {
    let text = "ab cd ab";
    for command in [Occurrences::next, Occurrences::skip, Occurrences::all] {
        let mut memory = Occurrences::default();
        let words = selected(command(&mut memory, text, &[cursor(1), cursor(4)], LIMIT));
        assert_eq!(words, [span(0..2), span(3..5)]);
    }
}

#[test]
fn two_cursors_in_one_word_become_one_selection() {
    let mut memory = Occurrences::default();
    let now = [cursor(2), cursor(0)];
    let word = selected(memory.next("abc abc", &now, LIMIT));
    assert_eq!(word, [span(0..3)]);
    assert_eq!(selected(memory.undo_last(&word)), now);
}

#[test]
fn matches_never_overlap() {
    let mut memory = Occurrences::default();
    assert_eq!(memory.next("aaa", &[span(0..2)], LIMIT), Outcome::Nothing);
    assert_eq!(memory.all("aaa", &[span(1..3)], LIMIT), Outcome::Nothing);
    // @NOTE: greedy matching from the top alone would miss the free place after this one.
    let list = selected(memory.next("aaaaaa", &[span(1..3)], LIMIT));
    assert_eq!(list, [span(1..3), span(4..6)]);
}

#[test]
fn matches_that_touch_are_left_out_as_the_editor_would_join_them() {
    let mut memory = Occurrences::default();
    let all = selected(memory.all("ababab ab", &[span(2..4)], LIMIT));
    assert_eq!(all, [span(2..4), span(7..9)]);

    let mut memory = Occurrences::default();
    assert_eq!(memory.next("abab", &[span(0..2)], LIMIT), Outcome::Nothing);
    assert_eq!(
        selected(memory.skip("abab", &[span(0..2)], LIMIT)),
        [span(2..4)]
    );
    assert_eq!(
        selected(memory.all("é,éé,é", &[span(0..2)], LIMIT)).len(),
        3
    );
}

#[test]
fn a_word_taken_from_a_cursor_is_not_a_selection_of_the_user() {
    let text = "id, id";
    let mut memory = Occurrences::default();
    let word = selected(memory.next(text, &[cursor(0)], LIMIT));
    assert!(memory.selected_a_word(&word));
    assert!(!memory.selected_a_word(&[span(4..6)]));

    let mut memory = Occurrences::default();
    let two = selected(memory.next(text, &[span(0..2)], LIMIT));
    assert!(!memory.selected_a_word(&two));
    let back = selected(memory.undo_last(&two));
    assert!(!memory.selected_a_word(&back));
}

#[test]
fn accents_and_emoji_keep_character_boundaries() {
    let text = "ação 😀 ação,ações 😀";
    let mut memory = Occurrences::default();
    // @NOTE: offset 3 is inside the word, after "aç".
    let all = selected(memory.all(text, &[cursor(3)], LIMIT));
    let found: Vec<&str> = all.iter().map(|(range, _)| &text[range.clone()]).collect();
    assert_eq!(found, ["ação", "ação"]);

    let emoji = text.find('😀').map(|at| at..at + '😀'.len_utf8());
    let emoji = emoji.map(span).into_iter().collect::<Vec<_>>();
    let both = selected(memory.next(text, &emoji, LIMIT));
    assert_eq!(both.len(), 2);
}

#[test]
fn offsets_that_do_not_fit_the_text_do_nothing() {
    let mut memory = Occurrences::default();
    for now in [cursor(2), cursor(90), span(0..2), span(4..90)] {
        assert_eq!(memory.next("aé", &[now], LIMIT), Outcome::Nothing);
    }
}

#[test]
fn skip_then_next() {
    let text = "x x x x";
    let mut memory = Occurrences::default();
    let one = selected(memory.next(text, &[cursor(0)], LIMIT));
    let two = selected(memory.next(text, &one, LIMIT));
    let skipped = selected(memory.skip(text, &two, LIMIT));
    assert_eq!(starts(&skipped), [0, 4]);
    let three = selected(memory.next(text, &skipped, LIMIT));
    assert_eq!(starts(&three), [0, 4, 6]);
}

#[test]
fn skipping_the_only_one_moves_it_and_stays_when_there_is_no_other() {
    let mut memory = Occurrences::default();
    let moved = selected(memory.skip("x x", &[span(0..1)], LIMIT));
    assert_eq!(moved, [span(2..3)]);
    assert_eq!(selected(memory.skip("x x", &moved, LIMIT)), [span(0..1)]);
    assert_eq!(memory.skip("x y", &[span(0..1)], LIMIT), Outcome::Nothing);
}

#[test]
fn undo_goes_back_one_press_after_each_command() {
    let text = "x x x x";
    let mut memory = Occurrences::default();
    let mut history = vec![vec![cursor(0)]];
    for command in [
        Occurrences::next,
        Occurrences::next,
        Occurrences::skip,
        Occurrences::all,
    ] {
        let now = history.last().cloned().unwrap_or_default();
        history.push(selected(command(&mut memory, text, &now, LIMIT)));
    }
    while let Some(now) = history.pop() {
        let Some(before) = history.last() else { break };
        assert_eq!(selected(memory.undo_last(&now)), *before);
    }
    assert_eq!(memory.undo_last(&[cursor(0)]), Outcome::Nothing);
}

#[test]
fn undo_of_a_skip_of_the_first_brings_it_back() {
    let mut memory = Occurrences::default();
    let moved = selected(memory.skip("x x", &[span(0..1)], LIMIT));
    assert_eq!(selected(memory.undo_last(&moved)), [span(0..1)]);
}

#[test]
fn an_edit_or_a_move_starts_over() {
    let text = "id grid id";
    let mut memory = Occurrences::default();
    let word = selected(memory.next(text, &[cursor(0)], LIMIT));
    memory.forget();
    assert_eq!(memory.undo_last(&word), Outcome::Nothing);
    // @NOTE: with the words forgotten, the same selection now searches anywhere.
    assert_eq!(starts(&selected(memory.next(text, &word, LIMIT))), [0, 5]);

    let word = selected(memory.next(text, &[cursor(0)], LIMIT));
    let moved = [span(8..10)];
    assert_eq!(memory.undo_last(&moved), Outcome::Nothing);
    assert_eq!(memory.undo_last(&word), Outcome::Nothing);
}

#[test]
fn select_all_over_the_limit_selects_nothing() {
    let text = "x ".repeat(20);
    let mut memory = Occurrences::default();
    let too_many = Outcome::TooMany {
        found: 20,
        limit: 10,
    };
    assert_eq!(memory.all(&text, &[cursor(0)], 10), too_many);
    assert_eq!(memory.undo_last(&[cursor(0)]), Outcome::Nothing);
    assert_eq!(selected(memory.all(&text, &[cursor(0)], 20)).len(), 20);
}

#[test]
fn next_stops_at_the_limit() {
    let text = "x x x";
    let mut memory = Occurrences::default();
    let one = selected(memory.next(text, &[span(0..1)], 2));
    let too_many = Outcome::TooMany { found: 3, limit: 2 };
    assert_eq!(memory.next(text, &one, 2), too_many);
    assert_eq!(selected(memory.undo_last(&one)), [span(0..1)]);
}

#[test]
fn no_more_steps_are_kept_than_the_limit() {
    let text = "x x x";
    let mut memory = Occurrences::default();
    let mut now = vec![span(0..1)];
    for _ in 0..5 {
        now = selected(memory.skip(text, &now, 3));
    }
    for _ in 0..3 {
        now = selected(memory.undo_last(&now));
    }
    assert_eq!(memory.undo_last(&now), Outcome::Nothing);
}

// @NOTE: no clock here. A search that went quadratic would not finish in any useful time.
#[test]
fn a_five_megabyte_script_of_one_letter_words() {
    const CURSORS: usize = 10_000;
    let text = "a ".repeat(2_500_000);
    let mut memory = Occurrences::default();
    let too_many = Outcome::TooMany {
        found: 2_500_000,
        limit: CURSORS,
    };
    assert_eq!(memory.all(&text, &[cursor(0)], CURSORS), too_many);
    assert_eq!(memory.all(&text, &[span(0..1)], CURSORS), too_many);

    let now: Vec<Selected> = (0..CURSORS).map(|at| span(at * 2..at * 2 + 1)).collect();
    assert_eq!(memory.next(&text, &now, CURSORS), too_many);
    assert_eq!(
        starts(&selected(memory.skip(&text, &now, CURSORS))).len(),
        CURSORS
    );

    let one_word = "a".repeat(5_000_000);
    let word = selected(memory.all(&one_word, &[cursor(1)], CURSORS));
    assert_eq!(word, [span(0..one_word.len())]);
}
