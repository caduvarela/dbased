//! What the open value viewer costs, and what happens to it outside its tab (docs/PROJECT.md
//! 23.9): the workspace draws it over the room a tab keeps.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use dbased_commands::{
    COMMAND_CAPACITY, Command, ConnectionId, EVENT_CAPACITY, Event, TableName, bridge,
    fake::FakeCore,
};
use gpui::{Entity, Focusable as _, ScrollDelta, ScrollEvent, TestAppContext, point, px, size};

use super::{
    browse_ids, commands, launch_over, open_public, panel, run_script, settle,
    value_viewer::{Viewer, open},
};
use crate::{browse_panel::BrowsePanel, grid::Grid, value_panel::ValuePanel};

const EMAIL: usize = 1;

fn grid_of(viewer: &mut Viewer) -> Entity<Grid> {
    let tab = viewer.tab.clone();
    tab.read_with(viewer.cx, |tab, _| tab.table().expect("a grid").clone())
}

fn renders(value: &Entity<ValuePanel>, viewer: &mut Viewer) -> usize {
    value.read_with(viewer.cx, |panel, _| panel.renders())
}

fn draws(viewer: &mut Viewer) -> u64 {
    let workspace = viewer.workspace.clone();
    workspace.read_with(viewer.cx, |workspace, _| workspace.draws())
}

/// Low enough that the sixteen samples do not fit.
fn open_scrollable<'a>(cx: &'a mut TestAppContext) -> (Viewer<'a>, Entity<ValuePanel>) {
    let mut viewer = open("samples", cx);
    viewer.cx.simulate_resize(size(px(1200.0), px(420.0)));
    let value = viewer.show(0, EMAIL);
    (viewer, value)
}

#[gpui::test]
fn scrolling_the_grid_does_not_draw_the_panel(cx: &mut TestAppContext) {
    let (mut viewer, value) = open_scrollable(cx);
    let grid = grid_of(&mut viewer);
    // @NOTE: the text measures itself while first drawn, which the next frame takes in.
    grid.update(viewer.cx, |_, cx| cx.notify());
    viewer.cx.run_until_parked();
    let (frames, panel_draws) = (draws(&mut viewer), renders(&value, &mut viewer));

    for frame in 0..20 {
        let row = if frame % 2 == 0 { 15 } else { 0 };
        grid.update(viewer.cx, |grid, cx| {
            grid.scroll_to_row(row, cx);
            cx.notify();
        });
        viewer.cx.run_until_parked();
    }

    assert!(draws(&mut viewer) >= frames + 20, "the grid moved");
    assert_eq!(renders(&value, &mut viewer), panel_draws);
}

#[gpui::test]
fn the_wheel_over_the_panel_leaves_the_grid_where_it_is(cx: &mut TestAppContext) {
    let (mut viewer, _value) = open_scrollable(cx);
    let grid = grid_of(&mut viewer);
    let before = grid.read_with(viewer.cx, |grid, cx| grid.scroll_position(cx));
    let bounds = viewer.cx.debug_bounds("value-panel").expect("on screen");

    viewer.cx.simulate_event(ScrollEvent {
        position: bounds.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-200.0))),
        ..ScrollEvent::default()
    });
    settle(viewer.cx);

    let after = grid.read_with(viewer.cx, |grid, cx| grid.scroll_position(cx));
    assert_eq!(after, before);
}

#[gpui::test]
fn holding_down_draws_the_panel_once_for_each_value_shown(cx: &mut TestAppContext) {
    let mut viewer = open("samples", cx);
    let value = viewer.show(0, EMAIL);
    let before = renders(&value, &mut viewer);

    viewer.cx.simulate_keystrokes("down");
    viewer.cx.run_until_parked();
    let moving = renders(&value, &mut viewer);
    for _ in 0..5 {
        viewer.cx.simulate_keystrokes("down");
        viewer.cx.run_until_parked();
    }

    assert_eq!(moving, before + 1, "the old value is dimmed, once");
    assert_eq!(renders(&value, &mut viewer), moving);

    settle(viewer.cx);
    assert_eq!(renders(&value, &mut viewer), moving + 1);
}

#[gpui::test]
fn an_idle_grid_with_the_panel_open_draws_no_frame(cx: &mut TestAppContext) {
    let mut viewer = open("samples", cx);
    let value = viewer.show(0, EMAIL);
    let (frames, panel_draws) = (draws(&mut viewer), renders(&value, &mut viewer));

    viewer.cx.executor().advance_clock(Duration::from_secs(30));
    viewer.cx.run_until_parked();

    assert_eq!(draws(&mut viewer), frames);
    assert_eq!(renders(&value, &mut viewer), panel_draws);
}

#[gpui::test]
fn escape_leaves_the_panel_before_it_cancels_a_query(cx: &mut TestAppContext) {
    let mut viewer = open("samples", cx);
    viewer
        .workspace
        .update_in(viewer.cx, |workspace, _, cx| workspace.new_tab(cx));
    viewer.cx.run_until_parked();
    run_script(&viewer.workspace, "sleep", viewer.cx);
    let tab = viewer.tab.clone();
    let table = TableName {
        schema: "public".to_string(),
        name: "samples".to_string(),
    };
    viewer
        .workspace
        .update_in(viewer.cx, |workspace, window, cx| {
            workspace.open_table(ConnectionId(1), table, window, cx);
        });
    settle(viewer.cx);
    viewer.tab = tab;
    viewer.show(0, EMAIL);
    viewer.press("shift-f7");

    viewer.press("escape");

    let cancels = |viewer: &Viewer| {
        let sent = commands(&viewer.sent);
        let cancels = sent
            .iter()
            .filter(|command| matches!(command, Command::Cancel { .. }));
        cancels.count()
    };
    assert_eq!(cancels(&viewer), 0);
    assert_eq!(viewer.selected(), Some((0, EMAIL)));
    viewer.press("escape");
    viewer.press("escape");
    assert_eq!(cancels(&viewer), 1, "the query was running all along");
}

fn open_table(
    workspace: &Entity<crate::workspace::Workspace>,
    name: &str,
    cx: &mut gpui::VisualTestContext,
) {
    let table = TableName {
        schema: "public".to_string(),
        name: name.to_string(),
    };
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.open_table(ConnectionId(1), table, window, cx);
    });
    settle(cx);
}

#[gpui::test]
fn only_the_tab_on_screen_has_its_value_drawn(cx: &mut TestAppContext) {
    let mut viewer = open("samples", cx);
    viewer.show(0, EMAIL);
    let first = viewer.tab.clone();

    open_table(&viewer.workspace, "users", viewer.cx);

    let ids = browse_ids(&viewer.workspace, viewer.cx);
    let second: Entity<BrowsePanel> = panel(&viewer.workspace, ids[1], viewer.cx);
    let placed = |tab: &Entity<BrowsePanel>, cx: &mut gpui::VisualTestContext| {
        tab.read_with(cx, |tab, _| tab.placed_value().is_some())
    };
    assert!(!placed(&first, viewer.cx));
    assert!(placed(&second, viewer.cx));

    viewer.press("ctrl-w");
    assert!(placed(&first, viewer.cx));
    assert!(viewer.cx.debug_bounds("value-panel").is_some());
    viewer.press("ctrl-w");
    assert!(viewer.cx.debug_bounds("value-panel").is_none());
}

#[gpui::test]
fn an_answer_after_the_tab_closed_changes_nothing(cx: &mut TestAppContext) {
    let (ui_link, core_link) = bridge(COMMAND_CAPACITY, EVENT_CAPACITY);
    let held: Arc<Mutex<Vec<Event>>> = Arc::default();
    let holding = held.clone();
    let events = core_link.events.clone();
    cx.executor()
        .spawn(async move {
            let mut core = FakeCore::new();
            for event in core.initial_events() {
                core_link.events.send(event).await.ok();
            }
            while let Ok(command) = core_link.commands.recv().await {
                for event in core.handle(command) {
                    if matches!(event, Event::ValueLoaded { .. }) {
                        if let Ok(mut held) = holding.lock() {
                            held.push(event);
                        }
                    } else {
                        core_link.events.send(event).await.ok();
                    }
                }
            }
        })
        .detach();
    let (workspace, cx) = launch_over(ui_link, cx);
    open_public(&workspace, cx);
    open_table(&workspace, "users", cx);
    let tab = panel(&workspace, browse_ids(&workspace, cx)[0], cx);
    let grid = tab.read_with(cx, |tab, _| tab.table().expect("a grid").clone());
    grid.update_in(cx, |grid, window, cx| {
        grid.focus_handle(cx).focus(window, cx);
        grid.set_selected_cell(0, EMAIL, cx);
    });
    cx.simulate_keystrokes("f7");
    settle(cx);

    cx.simulate_keystrokes("ctrl-w");
    settle(cx);
    let late = held.lock().expect("held").remove(0);
    events.try_send(late).expect("room for an event");
    settle(cx);

    assert!(browse_ids(&workspace, cx).is_empty());
    assert!(cx.debug_bounds("value-panel").is_none());
}

#[gpui::test]
fn a_closed_results_dock_draws_no_value(cx: &mut TestAppContext) {
    let (workspace, cx) = super::launch(cx);
    run_script(&workspace, "select 3", cx);
    super::click("show-value", cx);
    let drawn = |cx: &mut gpui::VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| workspace.placed_values(cx).len())
    };
    assert_eq!(drawn(cx), 1);

    open_public(&workspace, cx);
    open_table(&workspace, "users", cx);

    assert_eq!(drawn(cx), 1, "the table's alone");
}
