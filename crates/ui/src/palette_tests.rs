//! Interaction tests for the command palette and its actions (docs/PROJECT.md 7.1,
//! layer 2), driven through the real keymap.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use dbased_commands::{ConnectionId, ConnectionState};
use gpui::{Entity, TestAppContext, VisualTestContext};
use gpui_component::{ActiveTheme as _, WindowExt as _, table::TableDelegate as _};

use crate::{
    command_palette::CommandPalette, editor_panel::EditorPanel, registry::ActionId, tests::launch,
    workspace::Workspace,
};

fn open_palette(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Entity<CommandPalette> {
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    assert!(dialog_open(cx), "the palette opens");
    workspace
        .read_with(cx, |workspace, _| workspace.command_palette())
        .expect("a palette")
}

fn run_from_palette(workspace: &Entity<Workspace>, query: &str, cx: &mut VisualTestContext) {
    open_palette(workspace, cx);
    cx.simulate_input(query);
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    settle(cx);
}

/// Lets a closing dialog finish its transition and hand focus back.
fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
}

fn dialog_open(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| window.has_active_dialog(cx))
}

fn visible(palette: &Entity<CommandPalette>, cx: &mut VisualTestContext) -> Vec<&'static str> {
    palette.read_with(cx, |palette, _| palette.visible_titles())
}

fn active_editor(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<EditorPanel> {
    workspace
        .read_with(cx, |workspace, cx| workspace.active_editor(cx))
        .expect("an editor")
}

fn editor_focused(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    let editor = active_editor(workspace, cx);
    editor.update_in(cx, |editor, window, cx| editor.is_focused(window, cx))
}

fn tab_count(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    workspace.read_with(cx, |workspace, cx| workspace.state().read(cx).tabs.len())
}

fn select_connection(workspace: &Entity<Workspace>, row: usize, cx: &mut VisualTestContext) {
    let tree = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).tree().clone()
    });
    tree.update(cx, |tree, cx| tree.set_selected_index(Some(row), cx));
    cx.run_until_parked();
}

fn select_label(workspace: &Entity<Workspace>, label: &str, cx: &mut VisualTestContext) {
    let labels = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).visible_labels(cx)
    });
    let row = labels
        .iter()
        .position(|visible| visible == label)
        .unwrap_or_else(|| panic!("no row {label:?} in {labels:?}"));
    select_connection(workspace, row, cx);
}

fn connection_state(
    workspace: &Entity<Workspace>,
    id: u64,
    cx: &mut VisualTestContext,
) -> Option<ConnectionState> {
    workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        state.connections.state_of(Some(ConnectionId(id)))
    })
}

fn type_and_run(workspace: &Entity<Workspace>, script: &str, cx: &mut VisualTestContext) {
    active_editor(workspace, cx).update_in(cx, |editor, window, cx| {
        editor.set_text(script, window, cx);
        editor.focus(window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-shift-enter");
    cx.run_until_parked();
}

#[gpui::test]
fn the_shortcut_opens_the_palette_listing_every_action(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let palette = open_palette(&workspace, cx);
    let titles = visible(&palette, cx);
    assert_eq!(titles.len(), 17);
    assert_eq!(titles.first(), Some(&"New tab"));
    assert!(!titles.contains(&"Command palette"));
}

#[gpui::test]
fn typing_filters_fuzzily(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let palette = open_palette(&workspace, cx);
    cx.simulate_input("tgth");
    cx.run_until_parked();
    assert_eq!(visible(&palette, cx), vec!["Toggle theme"]);
}

#[gpui::test]
fn enter_runs_the_best_match_and_closes(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_from_palette(&workspace, "newtab", cx);
    assert!(!dialog_open(cx));
    assert_eq!(tab_count(&workspace, cx), 2);
    assert!(editor_focused(&workspace, cx));
}

#[gpui::test]
fn arrows_move_the_highlight_before_confirming(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_palette(&workspace, cx);
    // @NOTE: "New tab" leads the unfiltered list and "Close tab" follows it.
    cx.simulate_keystrokes("down enter");
    settle(cx);
    assert_eq!(tab_count(&workspace, cx), 0);
}

#[gpui::test]
fn escape_closes_the_palette_and_returns_focus(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_palette(&workspace, cx);
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!dialog_open(cx));
    assert!(editor_focused(&workspace, cx));
    assert_eq!(tab_count(&workspace, cx), 1);
}

#[gpui::test]
fn the_palette_opens_with_no_tab_left(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    cx.simulate_keystrokes("ctrl-w");
    settle(cx);
    assert_eq!(tab_count(&workspace, cx), 0);
    let palette = open_palette(&workspace, cx);
    assert!(!palette.read_with(cx, |palette, _| palette.is_enabled(ActionId::RunAll)));
}

#[gpui::test]
fn actions_that_do_not_apply_are_disabled(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let palette = open_palette(&workspace, cx);
    let enabled = |id| palette.read_with(cx, |palette, _| palette.is_enabled(id));
    assert!(enabled(ActionId::RunCurrent));
    assert!(!enabled(ActionId::Cancel));
    assert!(!enabled(ActionId::EditConnection));
    assert!(!enabled(ActionId::FocusResults));
}

#[gpui::test]
fn run_all_from_the_palette_executes_the_script(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    active_editor(&workspace, cx).update_in(cx, |editor, window, cx| {
        editor.set_text("select 2; select 3", window, cx);
    });
    run_from_palette(&workspace, "run all", cx);
    let results = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        state.tabs.active().map(|tab| tab.results.len())
    });
    assert_eq!(results, Some(2));
}

#[gpui::test]
fn connect_and_disconnect_act_on_the_selected_connection(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    select_connection(&workspace, 1, cx);
    run_from_palette(&workspace, "connect selected", cx);
    assert_eq!(
        connection_state(&workspace, 2, cx),
        Some(ConnectionState::Connected)
    );
    run_from_palette(&workspace, "disconnect", cx);
    assert_eq!(
        connection_state(&workspace, 2, cx),
        Some(ConnectionState::Disconnected)
    );
}

#[gpui::test]
fn a_selected_routine_row_belongs_to_its_connection(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    for label in ["Local Postgres", "public", "Functions"] {
        select_label(&workspace, label, cx);
        let tree = workspace.read_with(cx, |workspace, cx| {
            workspace.explorer().read(cx).tree().clone()
        });
        tree.update_in(cx, |tree, window, cx| tree.focus(window, cx));
        cx.simulate_keystrokes("right");
        cx.run_until_parked();
    }
    select_label(&workspace, "order_total(order_id bigint)", cx);
    let selected = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).selected_connection(cx)
    });
    assert_eq!(selected, Some(ConnectionId(1)));
}

#[gpui::test]
fn edit_from_the_palette_opens_the_connection_dialog(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    select_connection(&workspace, 0, cx);
    run_from_palette(&workspace, "edit", cx);
    assert!(dialog_open(cx));
    let dialog = workspace
        .read_with(cx, |workspace, _| workspace.connection_dialog())
        .expect("a connection dialog");
    let name = dialog.read_with(cx, |dialog, cx| dialog.collect(cx).name);
    assert_eq!(name, "Local Postgres");
}

#[gpui::test]
fn refresh_metadata_reloads_the_expanded_nodes(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    select_connection(&workspace, 0, cx);
    let tree = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).tree().clone()
    });
    tree.update_in(cx, |tree, window, cx| tree.focus(window, cx));
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    let commands = workspace.update(cx, |workspace, cx| {
        workspace
            .state()
            .update(cx, |state, _| state.refresh_metadata(ConnectionId(1)))
    });
    assert_eq!(commands.len(), 1);
    // @NOTE: those commands are never sent, so only a second refresh can fill the tree.
    run_from_palette(&workspace, "refresh", cx);
    let labels = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).visible_labels(cx)
    });
    assert_eq!(
        labels,
        vec![
            "Local Postgres",
            "public",
            "sales",
            "Local MySQL",
            "Local SQLite"
        ]
    );
}

#[gpui::test]
fn toggle_theme_switches_between_light_and_dark(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let before = cx.update(|_, cx| cx.theme().is_dark());
    run_from_palette(&workspace, "theme", cx);
    assert_ne!(cx.update(|_, cx| cx.theme().is_dark()), before);
    run_from_palette(&workspace, "theme", cx);
    assert_eq!(cx.update(|_, cx| cx.theme().is_dark()), before);
}

#[gpui::test]
fn focus_shortcuts_move_between_explorer_editor_and_results(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    type_and_run(&workspace, "select 3", cx);
    let explorer = workspace.read_with(cx, |workspace, _| workspace.explorer().clone());

    cx.simulate_keystrokes("ctrl-shift-e down");
    cx.run_until_parked();
    assert!(!editor_focused(&workspace, cx));
    let selected = explorer.read_with(cx, |explorer, cx| explorer.selected_connection(cx));
    assert!(selected.is_some(), "arrow keys reach the tree");

    cx.simulate_keystrokes("ctrl-2");
    cx.run_until_parked();
    let panel = workspace
        .read_with(cx, |workspace, cx| {
            let tab = workspace.state().read(cx).tabs.active()?;
            workspace.result_panel(*tab.results.first()?, cx)
        })
        .expect("a result panel");
    assert!(panel.update_in(cx, |panel, window, cx| panel.is_focused(window, cx)));

    cx.simulate_keystrokes("ctrl-1");
    cx.run_until_parked();
    assert!(editor_focused(&workspace, cx));
}

#[gpui::test]
fn focus_results_works_for_a_result_without_a_grid(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    type_and_run(&workspace, "fail now", cx);
    run_from_palette(&workspace, "focus results", cx);
    // @NOTE: the shortcuts must keep working from there.
    open_palette(&workspace, cx);
}

#[gpui::test]
fn autosize_all_columns_fits_each_column_to_its_content(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    type_and_run(&workspace, "select 50", cx);
    settle(cx);
    let panel = workspace
        .read_with(cx, |workspace, cx| {
            let tab = workspace.state().read(cx).tabs.active()?;
            workspace.result_panel(*tab.results.first()?, cx)
        })
        .expect("a result panel");
    let table = panel
        .read_with(cx, |panel, _| panel.table().cloned())
        .expect("a grid");
    let widths = |cx: &mut VisualTestContext| -> Vec<f32> {
        table.read_with(cx, |table, cx| {
            let count = table.delegate().columns_count(cx);
            (0..count)
                .map(|index| f32::from(table.col_width(index).expect("a width")))
                .collect()
        })
    };
    let before = widths(cx);
    assert_eq!(
        before[0], 100.0,
        "the first column starts at its type guess"
    );

    run_from_palette(&workspace, "autosize all", cx);
    let fitted = widths(cx);
    assert_ne!(fitted, before);
    assert!(fitted[0] < before[0], "two digits need less than 100 px");
    assert!(fitted.iter().all(|width| *width >= 40.0));

    run_from_palette(&workspace, "autosize all", cx);
    assert_eq!(widths(cx), fitted, "fitting twice changes nothing");
}

#[gpui::test]
fn autosize_is_unavailable_without_a_grid(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let palette = open_palette(&workspace, cx);
    assert!(!palette.read_with(cx, |palette, _| {
        palette.is_enabled(ActionId::AutosizeColumns)
    }));
}
