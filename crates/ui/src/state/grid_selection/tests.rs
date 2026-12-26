use std::ops::Range;

use super::*;

const EXTENT: Extent = Extent {
    rows: 10,
    columns: 3,
};
const PLAIN: SelectModifiers = SelectModifiers {
    extend: false,
    toggle: false,
};
const SHIFT: SelectModifiers = SelectModifiers {
    extend: true,
    toggle: false,
};
const CTRL: SelectModifiers = SelectModifiers {
    extend: false,
    toggle: true,
};

fn cells(anchor: (usize, usize), active: (usize, usize)) -> GridSelection {
    GridSelection::Cells { anchor, active }
}

fn press(from: &GridSelection, target: GridTarget, with: SelectModifiers) -> GridSelection {
    from.press(target, with, EXTENT).0
}

fn rows_of(selection: &GridSelection) -> Vec<Range<usize>> {
    selection.row_ranges(EXTENT)
}

#[test]
fn a_press_on_a_cell_selects_it_and_a_drag_extends() {
    let target = GridTarget::Cell(2, 1);
    let (selected, drag) = GridSelection::None.press(target, PLAIN, EXTENT);
    let drag = drag.expect("a drag");

    assert_eq!(selected, GridSelection::cell(2, 1));
    assert_eq!(drag.to((4, 2)), cells((2, 1), (4, 2)));
    assert_eq!(drag.to((2, 1)).single_cell(), Some((2, 1)));
}

#[test]
fn shift_extends_from_the_anchor_and_ctrl_on_a_cell_is_a_plain_press() {
    let one = GridSelection::cell(2, 1);

    let extended = press(&one, GridTarget::Cell(0, 2), SHIFT);
    assert_eq!(extended, cells((2, 1), (0, 2)));
    assert_eq!(rows_of(&extended), [0..3]);
    assert_eq!(extended.column_ranges(EXTENT), [1..3]);
    assert_eq!(extended.cell_count(EXTENT), 6);
    assert_eq!(
        press(&extended, GridTarget::Cell(5, 0), CTRL),
        GridSelection::cell(5, 0)
    );
}

#[test]
fn ctrl_on_row_numbers_adds_and_removes_rows() {
    let mut selected = press(&GridSelection::None, GridTarget::Row(3), PLAIN);
    for row in [7, 9] {
        selected = press(&selected, GridTarget::Row(row), CTRL);
    }
    assert_eq!(rows_of(&selected), [3..4, 7..8, 9..10]);
    assert_eq!(selected.active(), Some((9, 0)));

    selected = press(&selected, GridTarget::Row(7), CTRL);
    assert_eq!(rows_of(&selected), [3..4, 9..10]);
    assert!(selected.contains(3, 2) && !selected.contains(7, 2));

    selected = press(&selected, GridTarget::Row(8), CTRL);
    assert_eq!(rows_of(&selected), [3..4, 8..10]);
    let left = press(
        &press(&GridSelection::None, GridTarget::Row(1), PLAIN),
        GridTarget::Row(1),
        CTRL,
    );
    assert_eq!(left, GridSelection::None);
}

#[test]
fn shift_on_row_numbers_moves_the_range_of_the_anchor_only() {
    let first = press(&GridSelection::None, GridTarget::Row(1), PLAIN);
    let second = press(&first, GridTarget::Row(5), CTRL);

    let extended = press(&second, GridTarget::Row(7), SHIFT);
    assert_eq!(rows_of(&extended), [1..2, 5..8]);
    let back = press(&extended, GridTarget::Row(4), SHIFT);
    assert_eq!(rows_of(&back), [1..2, 4..6]);
    let from_cell = press(&GridSelection::cell(2, 1), GridTarget::Row(4), SHIFT);
    assert_eq!(rows_of(&from_cell), [2..5]);
}

#[test]
fn headers_select_columns_over_every_loaded_row() {
    let first = press(&GridSelection::None, GridTarget::Column(0), PLAIN);
    let both = press(&first, GridTarget::Column(2), CTRL);

    assert_eq!(both.column_ranges(EXTENT), [0..1, 2..3]);
    assert_eq!(rows_of(&both), [0..10]);
    let more = Extent {
        rows: 500,
        columns: 3,
    };
    assert_eq!(both.row_count(more), 500);
    let all = press(&first, GridTarget::Column(2), SHIFT);
    assert_eq!(all.column_ranges(EXTENT), [0..3]);
}

#[test]
fn the_corner_and_ctrl_a_select_everything_loaded() {
    let all = press(&GridSelection::cell(4, 1), GridTarget::Corner, PLAIN);

    assert_eq!(all, GridSelection::All { active: (4, 1) });
    assert_eq!(all.cell_count(EXTENT), 30);
    let empty = Extent {
        rows: 0,
        columns: 3,
    };
    assert_eq!(all.all(empty), GridSelection::None);
    let without_three = press(&all, GridTarget::Row(3), CTRL);
    assert_eq!(rows_of(&without_three), [0..3, 4..10]);
}

#[test]
fn space_turns_cells_into_their_rows_or_columns() {
    let block = cells((1, 1), (3, 2));

    assert_eq!(rows_of(&block.whole_rows(EXTENT)), [1..4]);
    assert_eq!(block.whole_rows(EXTENT).column_count(EXTENT), 3);
    assert_eq!(block.whole_columns(EXTENT).column_ranges(EXTENT), [1..3]);
    let columns = block.whole_columns(EXTENT);
    assert_eq!(
        columns.whole_rows(EXTENT),
        GridSelection::All { active: (3, 2) }
    );
    assert_eq!(GridSelection::None.whole_rows(EXTENT), GridSelection::None);
}

#[test]
fn the_keys_move_the_active_cell_and_stop_at_the_edges() {
    let moved = |step| GridSelection::cell(0, 2).moved(step, false, EXTENT);
    let at = |row, column| Some(GridSelection::cell(row, column));

    assert_eq!(moved(GridMove::Up), at(0, 2));
    assert_eq!(moved(GridMove::Right), at(0, 2));
    assert_eq!(moved(GridMove::Down), at(1, 2));
    assert_eq!(moved(GridMove::PageDown(50)), at(9, 2));
    assert_eq!(moved(GridMove::Home), at(0, 0));
    assert_eq!(moved(GridMove::Bottom), at(9, 2));
    let larger = cells((1, 0), (4, 1));
    assert_eq!(larger.moved(GridMove::Down, false, EXTENT), at(5, 1));
}

#[test]
fn shift_with_a_key_extends() {
    let one = GridSelection::cell(4, 1);
    let extend = |from: &GridSelection, step| from.moved(step, true, EXTENT).expect("a move");

    let down = extend(&one, GridMove::Down);
    assert_eq!(down, cells((4, 1), (5, 1)));
    assert_eq!(extend(&down, GridMove::Right), cells((4, 1), (5, 2)));
    assert_eq!(extend(&down, GridMove::Top), cells((4, 1), (0, 1)));
    let all = one.all(EXTENT);
    assert_eq!(extend(&all, GridMove::Up), cells((4, 1), (3, 1)));
}

#[test]
fn shift_with_a_key_extends_whole_rows_and_columns() {
    let row = press(&GridSelection::None, GridTarget::Row(4), PLAIN);
    let extend = |from: &GridSelection, step| from.moved(step, true, EXTENT).expect("a move");

    let two = extend(&row, GridMove::Down);
    assert_eq!(rows_of(&two), [4..6]);
    let sideways = extend(&two, GridMove::Right);
    assert_eq!(rows_of(&sideways), [4..6]);
    assert_eq!(sideways.active(), Some((5, 1)));
    assert_eq!(rows_of(&extend(&sideways, GridMove::Up)), [4..5]);
    let column = press(&GridSelection::None, GridTarget::Column(0), PLAIN);
    assert_eq!(extend(&column, GridMove::End).column_ranges(EXTENT), [0..3]);
}

#[test]
fn without_rows_or_with_one_column() {
    let empty = Extent {
        rows: 0,
        columns: 1,
    };
    let none = GridSelection::None;

    assert_eq!(none.moved(GridMove::Down, false, empty), None);
    assert_eq!(none.moved(GridMove::Bottom, false, empty), None);
    let column = none.press(GridTarget::Column(0), PLAIN, empty).0;
    assert_eq!(column.cell_count(empty), 0);
    assert_eq!(column.moved(GridMove::Down, false, empty), None);
    assert_eq!(column.moved(GridMove::Top, true, empty), None);
    assert_eq!(
        none.moved(GridMove::Down, false, EXTENT),
        Some(GridSelection::cell(0, 0))
    );
}

#[test]
fn new_rows_above_move_the_active_cell_along() {
    let loaded = cells((3, 0), (5, 1));

    assert_eq!(loaded.following_new_rows(0, 1), GridSelection::cell(6, 1));
    assert_eq!(loaded.following_new_rows(2, 0), GridSelection::cell(3, 1));
    assert_eq!(loaded.following_new_rows(1, 1), loaded);
    let new_row = GridSelection::cell(0, 2);
    assert_eq!(new_row.following_new_rows(1, 2), new_row);
    assert_eq!(new_row.following_new_rows(1, 0), GridSelection::None);
}
