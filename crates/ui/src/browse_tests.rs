//! Interaction tests of the read-only table browse (docs/PROJECT.md 13.1, 13.11 step 5,
//! 7.1 layer 2): the real UI over `FakeCore`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use dbased_commands::{BrowseEnd, BrowseId, ConnectionId, TableName};
use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext, VisualTestContext,
};
use gpui_component::table::TableDelegate as _;

use crate::{browse_panel::BrowsePanel, registry::ActionId, tests::launch, workspace::Workspace};

const POSTGRES: ConnectionId = ConnectionId(1);

fn labels(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).visible_labels(cx)
    })
}

/// Expands Postgres and `public`, leaving the tree focused.
pub(crate) fn open_public(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let tree = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).tree().clone()
    });
    tree.update_in(cx, |tree, window, cx| {
        tree.set_selected_index(Some(0), cx);
        tree.focus(window, cx);
    });
    for keys in ["right", "down", "right"] {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
    }
}

fn select(workspace: &Entity<Workspace>, label: &str, cx: &mut VisualTestContext) {
    let index = labels(workspace, cx)
        .iter()
        .position(|shown| shown == label)
        .unwrap_or_else(|| panic!("{label} is in the tree"));
    let tree = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).tree().clone()
    });
    tree.update_in(cx, |tree, window, cx| {
        tree.set_selected_index(Some(index), cx);
        tree.focus(window, cx);
    });
    cx.run_until_parked();
}

/// Opens `label` of `public` with the Enter key.
pub(crate) fn open_with_enter(
    workspace: &Entity<Workspace>,
    label: &str,
    cx: &mut VisualTestContext,
) {
    select(workspace, label, cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

pub(crate) fn browse_ids(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<BrowseId> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .state()
            .read(cx)
            .browses
            .iter()
            .map(|browse| browse.id)
            .collect()
    })
}

pub(crate) fn panel(
    workspace: &Entity<Workspace>,
    browse: BrowseId,
    cx: &mut VisualTestContext,
) -> Entity<BrowsePanel> {
    workspace
        .read_with(cx, |workspace, cx| workspace.browse_panel(browse, cx))
        .expect("a browse panel")
}

pub(crate) fn grid_rows(panel: &Entity<BrowsePanel>, cx: &mut VisualTestContext) -> u64 {
    panel.read_with(cx, |panel, cx| {
        panel
            .table()
            .expect("a grid")
            .read(cx)
            .delegate()
            .total_rows()
    })
}

fn scroll_to_last_row(panel: &Entity<BrowsePanel>, cx: &mut VisualTestContext) {
    let table = panel.read_with(cx, |panel, _| panel.table().expect("a grid").clone());
    let total = grid_rows(panel, cx) as usize;
    table.update(cx, |table, cx| table.scroll_to_row(total - 1, cx));
    cx.run_until_parked();
}

fn loaded_rows(workspace: &Entity<Workspace>, browse: BrowseId, cx: &mut VisualTestContext) -> u64 {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .state()
            .read(cx)
            .browse(browse)
            .expect("a browse")
            .row_count()
    })
}

fn active_browse(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<BrowseId> {
    workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).browses.active()
    })
}

fn has_selector(selector: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(selector).is_some()
}

#[gpui::test]
fn enter_on_a_table_opens_a_browse_tab_with_its_rows(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);

    let ids = browse_ids(&workspace, cx);
    assert_eq!(ids.len(), 1);
    let panel = panel(&workspace, ids[0], cx);
    assert_eq!(grid_rows(&panel, cx), 200);
    let (id_cell, email_cell, null_cell) = panel.read_with(cx, |panel, cx| {
        let delegate = panel.table().expect("a grid").read(cx).delegate();
        (
            delegate.cell_text(2, 0, cx),
            delegate.cell_text(2, 1, cx),
            delegate.cell_text(0, 2, cx),
        )
    });
    assert_eq!(id_cell, "3");
    assert_eq!(email_cell, "user3@example.com");
    assert_eq!(null_cell, "NULL");
    assert!(panel.update_in(cx, |panel, window, cx| panel.is_focused(window, cx)));
    assert_eq!(active_browse(&workspace, cx), Some(ids[0]));
    assert!(has_selector("browse-status", cx));
}

#[gpui::test]
fn enter_on_a_schema_opens_nothing(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    let before = labels(&workspace, cx);
    select(&workspace, "public", cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(labels(&workspace, cx), before);
    assert!(browse_ids(&workspace, cx).is_empty());
}

#[gpui::test]
fn opening_the_same_table_again_focuses_its_tab(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    open_with_enter(&workspace, "orders", cx);
    let ids = browse_ids(&workspace, cx);
    assert_eq!(ids.len(), 2);
    assert_eq!(active_browse(&workspace, cx), Some(ids[1]));

    open_with_enter(&workspace, "users", cx);
    assert_eq!(browse_ids(&workspace, cx), ids);
    assert_eq!(active_browse(&workspace, cx), Some(ids[0]));
    let focused = panel(&workspace, ids[0], cx)
        .update_in(cx, |panel, window, cx| panel.is_focused(window, cx));
    assert!(focused);
}

fn double_click(row: usize, cx: &mut VisualTestContext) {
    let selector: &'static str = Box::leak(format!("explorer-row-{row}").into_boxed_str());
    let position = cx
        .debug_bounds(selector)
        .expect("the row is painted")
        .center();
    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count,
        });
    }
    cx.run_until_parked();
}

#[gpui::test]
fn a_double_click_opens_the_table_and_a_second_one_focuses_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    let row = labels(&workspace, cx)
        .iter()
        .position(|shown| shown == "users")
        .expect("users is listed");
    double_click(row, cx);
    assert_eq!(browse_ids(&workspace, cx).len(), 1);

    double_click(row, cx);
    assert_eq!(browse_ids(&workspace, cx).len(), 1);
}

#[gpui::test]
fn the_palette_opens_the_selected_table(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    select(&workspace, "public", cx);
    let palette_enabled = |workspace: &Entity<Workspace>, cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("ctrl-shift-p");
        cx.run_until_parked();
        let palette = workspace
            .read_with(cx, |workspace, _| workspace.command_palette())
            .expect("the palette is open");
        palette.read_with(cx, |palette, _| palette.is_enabled(ActionId::OpenTable))
    };
    assert!(!palette_enabled(&workspace, cx));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    select(&workspace, "orders", cx);
    assert!(palette_enabled(&workspace, cx));
    cx.simulate_input("open table");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(browse_ids(&workspace, cx).len(), 1);
    let title = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        state.browses.iter().next().map(|browse| browse.title())
    });
    assert_eq!(title.as_deref(), Some("public.orders"));
}

#[gpui::test]
fn scrolling_to_the_end_loads_the_next_portions_until_the_table_ends(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    let browse = browse_ids(&workspace, cx)[0];
    let panel = panel(&workspace, browse, cx);

    scroll_to_last_row(&panel, cx);
    assert_eq!(loaded_rows(&workspace, browse, cx), 400);
    assert_eq!(grid_rows(&panel, cx), 400);

    scroll_to_last_row(&panel, cx);
    assert_eq!(loaded_rows(&workspace, browse, cx), 500);
    scroll_to_last_row(&panel, cx);
    assert_eq!(loaded_rows(&workspace, browse, cx), 500);
    let end = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        state
            .browse(browse)
            .and_then(|browse| browse.loaded)
            .map(|rows| rows.end)
    });
    assert_eq!(end, Some(BrowseEnd::EndOfTable));
}

#[gpui::test]
fn a_portion_in_flight_is_not_asked_for_twice_and_closing_ends_it_quietly(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    let table = TableName {
        schema: "public".to_string(),
        name: "sleep".to_string(),
    };
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.open_table(POSTGRES, table, window, cx);
    });
    cx.run_until_parked();
    let browse = browse_ids(&workspace, cx)[0];
    let panel = panel(&workspace, browse, cx);

    scroll_to_last_row(&panel, cx);
    let in_flight = workspace.read_with(cx, |workspace, cx| {
        workspace
            .state()
            .read(cx)
            .browse(browse)
            .and_then(|b| b.request)
    });
    assert!(in_flight.is_some());
    scroll_to_last_row(&panel, cx);
    scroll_to_last_row(&panel, cx);
    let still = workspace.read_with(cx, |workspace, cx| {
        workspace
            .state()
            .read(cx)
            .browse(browse)
            .and_then(|b| b.request)
    });
    assert_eq!(still, in_flight);
    assert_eq!(loaded_rows(&workspace, browse, cx), 200);

    cx.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    assert!(browse_ids(&workspace, cx).is_empty());
    let notice = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).notice.clone()
    });
    assert_eq!(notice, None);
}

#[gpui::test]
fn closing_the_tab_forgets_the_browse_and_the_table_opens_afresh(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    let first = browse_ids(&workspace, cx)[0];
    cx.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    assert!(browse_ids(&workspace, cx).is_empty());
    assert!(workspace.read_with(cx, |workspace, cx| {
        workspace.browse_panel(first, cx).is_none()
    }));

    open_with_enter(&workspace, "users", cx);
    let second = browse_ids(&workspace, cx)[0];
    assert_ne!(first, second);
    assert_eq!(grid_rows(&panel(&workspace, second, cx), cx), 200);
}

#[gpui::test]
fn a_view_says_why_it_is_read_only_and_a_keyless_table_says_it_has_no_key(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "active_users", cx);
    let view = browse_ids(&workspace, cx)[0];
    let reason = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        state
            .browse(view)
            .and_then(|browse| browse.read_only_reason())
    });
    assert_eq!(reason, Some("Read-only: this is a view."));
    assert!(has_selector("browse-read-only", cx));
    assert!(has_selector("browse-key", cx));

    open_with_enter(&workspace, "users", cx);
    assert!(!has_selector("browse-read-only", cx));
}

#[gpui::test]
fn key_columns_are_marked_in_the_header(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    let browse = browse_ids(&workspace, cx)[0];
    let names = panel(&workspace, browse, cx).read_with(cx, |panel, cx| {
        let delegate = panel.table().expect("a grid").read(cx).delegate();
        (0..3)
            .map(|index| delegate.column(index, cx).name.to_string())
            .collect::<Vec<_>>()
    });
    assert_eq!(names, vec!["◆ id", "email", "nickname"]);
}

#[gpui::test]
fn refreshing_reloads_from_the_first_portion(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    let browse = browse_ids(&workspace, cx)[0];
    let panel = panel(&workspace, browse, cx);
    scroll_to_last_row(&panel, cx);
    assert_eq!(grid_rows(&panel, cx), 400);

    panel.update(cx, |panel, cx| panel.refresh(cx));
    cx.run_until_parked();
    assert_eq!(loaded_rows(&workspace, browse, cx), 200);
    assert_eq!(grid_rows(&panel, cx), 200);
    let first_cell = panel.read_with(cx, |panel, cx| {
        panel
            .table()
            .expect("a grid")
            .read(cx)
            .delegate()
            .cell_text(0, 1, cx)
    });
    assert_eq!(first_cell, "user1@example.com");
}

#[gpui::test]
fn a_disconnected_browse_keeps_its_rows_and_stops_loading(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    let browse = browse_ids(&workspace, cx)[0];
    workspace.update(cx, |workspace, cx| workspace.disconnect(POSTGRES, cx));
    cx.run_until_parked();

    let panel = panel(&workspace, browse, cx);
    scroll_to_last_row(&panel, cx);
    assert_eq!(loaded_rows(&workspace, browse, cx), 200);
    assert_eq!(grid_rows(&panel, cx), 200);
    assert!(has_selector("browse-connect", cx));
    assert!(!has_selector("browse-refresh", cx));
}

#[gpui::test]
fn autosize_works_on_the_browse_grid(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    let browse = browse_ids(&workspace, cx)[0];
    let panel = panel(&workspace, browse, cx);
    panel.update_in(cx, |panel, window, cx| panel.autosize_columns(window, cx));
    cx.run_until_parked();
    assert!(panel.read_with(cx, |panel, _| panel.has_grid()));
}

fn center_tabs(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    workspace.read_with(cx, |workspace, cx| workspace.center_tab_count(cx))
}

#[gpui::test]
fn a_browse_is_one_dock_tab_however_often_it_is_opened(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    let before = center_tabs(&workspace, cx);

    open_with_enter(&workspace, "users", cx);
    open_with_enter(&workspace, "users", cx);

    assert_eq!(center_tabs(&workspace, cx), before + 1);
}

#[gpui::test]
fn a_browse_takes_the_bottom_dock_and_reports_its_connection(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);

    open_with_enter(&workspace, "users", cx);

    workspace.read_with(cx, |workspace, cx| {
        assert!(!workspace.bottom_dock_open(cx));
        assert_eq!(
            workspace.state().read(cx).status_text(),
            "Local Postgres · Connected"
        );
    });

    cx.dispatch_action(crate::actions::CloseActiveTab);
    cx.run_until_parked();

    workspace.read_with(cx, |workspace, cx| assert!(workspace.bottom_dock_open(cx)));
}
