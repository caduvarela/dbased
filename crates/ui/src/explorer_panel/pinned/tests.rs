use gpui::px;

use super::*;

/// A folder, a connection, two schemas with tables, then a second connection.
fn tree() -> Vec<Outlined> {
    outline([0, 1, 2, 3, 3, 3, 2, 3, 3, 1, 0].into_iter())
}

fn pinned(rows: f32) -> Vec<usize> {
    pinned_rows(&tree(), px(rows * 24.0), px(24.0), 4)
}

#[test]
fn a_row_knows_its_parent() {
    let outlined = tree();

    assert_eq!(outlined[0].parent, None);
    assert_eq!(outlined[3].parent, Some(2));
    assert_eq!(outlined[7].parent, Some(6));
    assert_eq!(outlined[10].parent, None);
}

#[test]
fn nothing_is_pinned_at_the_top() {
    assert!(pinned(0.0).is_empty());
}

#[test]
fn the_open_ancestors_of_what_scrolled_away_are_pinned() {
    assert_eq!(pinned(0.5), [0, 1, 2]);
    assert_eq!(pinned(1.0), [0, 1, 2]);
    assert_eq!(pinned(2.0), [0, 1, 2]);
    // The next schema takes the place of the one before as it arrives.
    assert_eq!(pinned(5.0), [0, 1, 6]);
}

#[test]
fn a_path_ends_where_the_next_row_is_of_a_higher_level() {
    // Under the folder comes the second connection, then a row of the root.
    assert_eq!(pinned(8.0), [0]);
    assert_eq!(pinned(9.0), [0]);
    assert!(pinned(10.0).is_empty());
}

#[test]
fn the_path_is_at_most_four_rows_and_a_third_of_the_height() {
    assert_eq!(most_rows(px(720.0), px(24.0)), 4);
    assert_eq!(most_rows(px(216.0), px(24.0)), 3);
    assert_eq!(most_rows(px(71.0), px(24.0)), 0);
    assert_eq!(pinned_rows(&tree(), px(24.0), px(24.0), 2), [0, 1]);
}

#[test]
fn every_row_under_its_own_ancestors_is_clear_of_the_path() {
    let outlined = tree();
    let height = px(24.0);
    for step in 0..(outlined.len() * 2) {
        let scrolled = height * (step as f32 / 2.0);
        let path = pinned_rows(&outlined, scrolled, height, 4);
        for (index, row) in outlined.iter().enumerate() {
            // What scrolling to a row with its ancestors' places left free guarantees.
            let top = height * index as f32 - scrolled;
            if top >= height * row.depth.min(4) as f32 {
                let covered = height * path.len() as f32;
                assert!(top >= covered || path.contains(&index), "{index} at {step}");
            }
        }
    }
}
