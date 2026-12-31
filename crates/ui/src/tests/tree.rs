//! The explorer's clicks and its pinned path (docs/PROJECT.md 32.4).

use dbased_commands::{Command, ConnectionId, ConnectionState, fake::FakeCore};
use gpui::{
    Bounds, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    ScrollStrategy, TestAppContext, VisualTestContext, px,
};

use super::{Sent, commands, labels, launch_on, open_public, run_script, select, settle};
use crate::look::{self, Density, Look};
use crate::workspace::Workspace;

fn bounds(selector: &str, cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(Box::leak(selector.to_string().into_boxed_str()))
}

fn row_of(workspace: &Entity<Workspace>, label: &str, cx: &mut VisualTestContext) -> usize {
    labels(workspace, cx)
        .iter()
        .position(|shown| shown == label)
        .unwrap_or_else(|| panic!("{label} is in the tree"))
}

fn clicks(position: Point<Pixels>, count: usize, cx: &mut VisualTestContext) {
    for click_count in 1..=count {
        cx.simulate_event(MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count,
        });
        cx.run_until_parked();
    }
    settle(cx);
}

fn click_on(selector: &str, count: usize, cx: &mut VisualTestContext) {
    let target = bounds(selector, cx).unwrap_or_else(|| panic!("{selector} is not on screen"));
    clicks(target.center(), count, cx);
}

/// The name of a row, clear of its chevron.
fn click_row(workspace: &Entity<Workspace>, label: &str, count: usize, cx: &mut VisualTestContext) {
    let row = row_of(workspace, label, cx);
    click_on(&format!("explorer-name-{row}"), count, cx);
}

fn connects(sent: &Sent) -> usize {
    let connects = |command: &&Command| matches!(command, Command::Connect { .. });
    commands(sent).iter().filter(connects).count()
}

fn selected(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        let tree = workspace.explorer().read(cx).tree().read(cx);
        tree.selected_item().map(|item| item.label.to_string())
    })
}

fn state_of(workspace: &Entity<Workspace>, id: u64, cx: &mut VisualTestContext) -> ConnectionState {
    workspace.read_with(cx, |workspace, cx| {
        let connections = &workspace.state().read(cx).connections;
        connections
            .state_of(Some(ConnectionId(id)))
            .expect("a known connection")
    })
}

#[gpui::test]
fn one_click_selects_and_neither_opens_nor_connects(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    let before = labels(&workspace, cx);

    for (row, label) in before.clone().iter().enumerate() {
        click_on(&format!("explorer-name-{row}"), 1, cx);
        assert_eq!(selected(&workspace, cx).as_ref(), Some(label));
    }

    assert_eq!(labels(&workspace, cx), before);
    assert_eq!(connects(&sent), 0);
}

#[gpui::test]
fn a_double_click_connects_then_opens_and_a_second_one_leaves_it_open(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    let name = labels(&workspace, cx)[0].clone();
    assert_eq!(state_of(&workspace, 1, cx), ConnectionState::Disconnected);
    assert!(bounds("chevron-0", cx).is_none(), "one click would connect");

    click_row(&workspace, &name, 2, cx);

    assert_eq!(connects(&sent), 1);
    assert_eq!(state_of(&workspace, 1, cx), ConnectionState::Connected);
    let opened = labels(&workspace, cx);
    assert!(opened.contains(&"public".to_string()), "{opened:?}");

    click_row(&workspace, &name, 2, cx);
    assert_eq!(labels(&workspace, cx), opened);
    assert_eq!(connects(&sent), 1);
}

#[gpui::test]
fn the_chevron_opens_and_closes_without_selecting(cx: &mut TestAppContext) {
    let (workspace, _sent, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    select(&workspace, "public", cx);
    let open = labels(&workspace, cx);

    click_on("chevron-0", 1, cx);

    assert!(labels(&workspace, cx).len() < open.len());
    assert!(bounds("chevron-0", cx).is_some(), "it can be opened again");

    click_on("chevron-0", 1, cx);
    assert_eq!(labels(&workspace, cx), open);
}

#[gpui::test]
fn a_double_click_on_a_table_opens_it_and_not_its_columns(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    let before = labels(&workspace, cx);
    let opened = |sent: &Sent| {
        let opens = |command: &Command| matches!(command, Command::OpenBrowse { .. });
        commands(sent).iter().any(opens)
    };

    click_row(&workspace, "users", 1, cx);
    assert!(!opened(&sent));
    click_row(&workspace, "users", 2, cx);

    assert!(opened(&sent));
    assert_eq!(labels(&workspace, cx), before);
}

/// A tree long enough to scroll, with `public` of the first connection closed again.
fn long_tree(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (workspace, _sent, cx) = launch_on(FakeCore::with_generated_tables(200), cx);
    open_public(&workspace, cx);
    select(&workspace, "public", cx);
    cx.simulate_keystrokes("left");
    select(&workspace, "generated", cx);
    cx.simulate_keystrokes("right");
    settle(cx);
    run_script(&workspace, "select 1", cx);
    (workspace, cx)
}

fn scroll_to(workspace: &Entity<Workspace>, row: usize, cx: &mut VisualTestContext) {
    workspace.update(cx, |workspace, cx| {
        let tree = workspace.explorer().read(cx).tree().clone();
        tree.update(cx, |tree, cx| {
            tree.scroll_handle()
                .scroll_to_item_strict(row, ScrollStrategy::Top);
            cx.notify();
        });
    });
    settle(cx);
}

#[gpui::test]
fn the_ancestors_of_the_first_row_stay_on_top_and_a_click_goes_to_them(cx: &mut TestAppContext) {
    let (workspace, cx) = long_tree(cx);
    assert!(bounds("pinned-path", cx).is_none());
    let schema = row_of(&workspace, "generated", cx);

    scroll_to(&workspace, schema + 50, cx);

    let path = bounds("pinned-path", cx).expect("the path");
    let body = bounds("explorer-body", cx).expect("the tree");
    assert_eq!(path.origin.y, body.origin.y);
    assert!(path.size.height <= body.size.height / 3.0 + px(1.0));
    assert!(bounds("pinned-row-0", cx).is_some(), "the connection");
    assert!(bounds(&format!("pinned-row-{schema}"), cx).is_some());

    click_on(&format!("pinned-name-{schema}"), 1, cx);

    assert_eq!(selected(&workspace, cx).as_deref(), Some("generated"));
    let row = bounds(&format!("explorer-row-{schema}"), cx).expect("shown");
    let covered = bounds("pinned-path", cx).map_or(body.origin.y, |path| path.bottom() - px(1.0));
    assert!(row.origin.y >= covered, "{row:?} under {covered:?}");
}

#[gpui::test]
fn a_row_the_keyboard_reaches_is_never_under_the_path(cx: &mut TestAppContext) {
    let (workspace, cx) = long_tree(cx);
    let start = row_of(&workspace, "generated", cx) + 60;
    let tree = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).tree().clone()
    });
    tree.update_in(cx, |tree, window, cx| {
        tree.set_selected_index(Some(start), cx);
        tree.focus(window, cx);
    });
    settle(cx);

    for (step, key) in ["up"; 70].into_iter().chain(["down"; 40]).enumerate() {
        cx.simulate_keystrokes(key);
        settle(cx);
        let index = tree.read_with(cx, |tree, _| tree.selected_index().expect("a row"));
        let row = bounds(&format!("explorer-row-{index}"), cx).expect("shown");
        let body = bounds("explorer-body", cx).expect("the tree");
        assert!(row.origin.y >= body.origin.y - px(0.5), "step {step}");
        assert!(row.bottom() <= body.bottom() + px(0.5), "step {step}");
        if let Some(path) = bounds("pinned-path", cx) {
            let pinned = bounds(&format!("pinned-row-{index}"), cx).is_some();
            let covered = path.bottom() - px(1.5);
            assert!(
                pinned || row.origin.y >= covered,
                "step {step}: row {index}"
            );
        }
    }
}

#[gpui::test]
fn environment_names_end_in_one_column_pinned_or_not(cx: &mut TestAppContext) {
    let (workspace, _sent, cx) = launch_on(FakeCore::new().with_environments(), cx);
    open_public(&workspace, cx);
    select(&workspace, "generated", cx);
    cx.simulate_keystrokes("right");
    settle(cx);
    for density in Density::ALL {
        cx.update(|_, cx| {
            cx.set_global(Look {
                density,
                ..look::current(cx)
            })
        });
        scroll_to(&workspace, 0, cx);
        let body = bounds("explorer-body", cx).expect("the tree");
        let column = body.right() - look::TREE_END_MARGIN;
        let first = bounds("explorer-environment-0", cx).expect("the first connection");
        assert_eq!(first.right(), column, "{density:?}");

        scroll_to(&workspace, row_of(&workspace, "generated", cx) + 30, cx);
        let pinned = bounds("pinned-environment-0", cx).expect("pinned");
        assert_eq!(pinned.right(), column, "{density:?}");
    }
}
