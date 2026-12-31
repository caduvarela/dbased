//! How the split tab area is saved, and what happens to an arrangement that makes no sense
//! (docs/PROJECT.md 33.7).

use std::fs;
use std::path::Path;

use dbased_commands::{
    SavedEditor, SavedPane, SavedSide, SavedTab, SavedTabId, SavedText, SessionLayout,
    SplitDirection,
};
use serde_json::{Value, json};

use super::format;
use super::open;

fn editor(id: u64) -> SavedEditor {
    SavedEditor {
        parameters: Vec::new(),
        asks_parameters: true,
        id: SavedTabId(id),
        connection: None,
        number: id,
        name: None,
        file: None,
        file_stamp: None,
        anchor: 0,
        cursor: 0,
        scroll: (0.0, 0.0),
    }
}

fn group(tabs: &[usize], active: usize) -> SavedPane {
    SavedPane::Group {
        tabs: tabs.to_vec(),
        active,
    }
}

fn split(direction: SplitDirection, sides: Vec<(f32, SavedPane)>) -> SavedPane {
    SavedPane::Split {
        direction,
        sides: sides
            .into_iter()
            .map(|(share, pane)| SavedSide { share, pane })
            .collect(),
    }
}

/// Four tabs in three groups, one split inside the other.
fn three_groups() -> SavedPane {
    let right = split(
        SplitDirection::Column,
        vec![(0.3, group(&[2], 0)), (0.7, group(&[3], 0))],
    );
    split(
        SplitDirection::Row,
        vec![(0.6, group(&[0, 1], 1)), (0.4, right)],
    )
}

fn layout(panes: Option<SavedPane>) -> SessionLayout {
    SessionLayout {
        tabs: (1..=4).map(|id| SavedTab::Editor(editor(id))).collect(),
        active: Some(1),
        panes,
        ..SessionLayout::default()
    }
}

fn encoded(layout: &SessionLayout) -> Value {
    serde_json::from_slice(&format::encode(layout).unwrap()).unwrap()
}

fn decoded(file: &Value) -> SessionLayout {
    let bytes = serde_json::to_vec(file).unwrap();
    format::decode(&bytes).ok().unwrap()
}

#[test]
fn the_splits_return_as_saved() {
    let wanted = layout(Some(three_groups()));

    assert_eq!(decoded(&encoded(&wanted)), wanted);
}

#[test]
fn an_older_version_reads_the_file_since_only_one_key_is_new() {
    let split = encoded(&layout(Some(three_groups())));
    let mut stripped = split.clone();

    let added = stripped.as_object_mut().unwrap().remove("layout");

    assert!(added.is_some());
    assert_eq!(stripped, encoded(&layout(None)));
    assert_eq!(split["version"], 1);
}

fn nested(depth: usize) -> Value {
    let mut pane = json!({"kind": "group", "tabs": [0, 1, 2, 3], "active": 0});
    for _ in 1..depth {
        pane =
            json!({"kind": "split", "direction": "row", "sides": [{"share": 0.95, "pane": pane}]});
    }
    pane
}

fn two_sides(first_share: f32, first: Value, second: Value) -> Value {
    json!({"kind": "split", "direction": "row", "sides": [
        {"share": first_share, "pane": first},
        {"share": 0.5, "pane": second},
    ]})
}

fn tabs(indexes: &[i64]) -> Value {
    json!({"kind": "group", "tabs": indexes, "active": 0})
}

#[test]
fn a_damaged_arrangement_is_dropped_and_every_tab_is_kept() {
    let damaged = [
        (
            "an index twice",
            two_sides(0.5, tabs(&[0, 1]), tabs(&[1, 2, 3])),
        ),
        (
            "an index missing",
            two_sides(0.5, tabs(&[0, 1]), tabs(&[2])),
        ),
        (
            "out of range",
            two_sides(0.5, tabs(&[0, 1]), tabs(&[2, 3, 4])),
        ),
        ("negative", two_sides(0.5, tabs(&[0, 1]), tabs(&[2, 3, -1]))),
        (
            "too small a share",
            two_sides(0.04, tabs(&[0, 1]), tabs(&[2, 3])),
        ),
        (
            "too large a share",
            two_sides(0.96, tabs(&[0, 1]), tabs(&[2, 3])),
        ),
        ("too deep", nested(9)),
        (
            "an empty group",
            two_sides(0.5, tabs(&[0, 1, 2, 3]), tabs(&[])),
        ),
        (
            "an empty split",
            json!({"kind": "split", "direction": "row", "sides": []}),
        ),
        (
            "an active tab that is not there",
            json!({"kind": "group", "tabs": [0, 1, 2, 3], "active": 4}),
        ),
        ("an unknown kind", json!({"kind": "grid"})),
        ("not an object", json!("three columns")),
    ];
    let wanted = layout(None);

    for (name, pane) in damaged {
        let mut file = encoded(&wanted);
        file["layout"] = pane;

        assert_eq!(decoded(&file), wanted, "{name}");
    }
}

#[test]
fn the_limits_themselves_are_allowed() {
    for pane in [nested(8), two_sides(0.05, tabs(&[0, 1]), tabs(&[2, 3]))] {
        let mut file = encoded(&layout(None));
        file["layout"] = pane;

        assert!(decoded(&file).panes.is_some(), "{file}");
    }
}

fn texts(ids: &[u64]) -> Vec<SavedText> {
    ids.iter()
        .map(|id| SavedText {
            tab: SavedTabId(*id),
            text: format!("text {id}").into(),
        })
        .collect()
}

fn save(root: &Path, layout: &SessionLayout, ids: &[u64]) {
    let (mut store, _) = open(root, true);
    store.save(layout, &texts(ids)).unwrap();
}

#[test]
fn a_recovered_text_joins_the_first_group_and_the_splits_stay() {
    let root = tempfile::tempdir().unwrap();
    save(root.path(), &layout(Some(three_groups())), &[1, 2, 3, 4]);
    fs::write(root.path().join("1/tabs/9.sql"), "lost and found").unwrap();

    let (_store, session) = open(root.path(), true);

    let panes = session.layout.panes.unwrap();
    assert_eq!(session.layout.tabs.len(), 5);
    assert!(panes.fits(5), "{panes:?}");
    let SavedPane::Split { sides, .. } = panes else {
        panic!("the splits are gone");
    };
    assert_eq!(sides[0].pane, group(&[0, 1, 4], 1));
}

#[test]
fn a_second_instance_taken_over_joins_the_first_group() {
    let root = tempfile::tempdir().unwrap();
    let (mut first, _) = open(root.path(), true);
    let (mut second, _) = open(root.path(), true);
    first
        .save(&layout(Some(three_groups())), &texts(&[1, 2, 3, 4]))
        .unwrap();
    let other = SessionLayout {
        tabs: vec![SavedTab::Editor(editor(1))],
        ..SessionLayout::default()
    };
    second.save(&other, &texts(&[1])).unwrap();
    drop((first, second));

    let (_store, session) = open(root.path(), true);

    let panes = session.layout.panes.unwrap();
    assert_eq!(session.layout.tabs.len(), 5);
    assert!(panes.fits(5), "{panes:?}");
}
