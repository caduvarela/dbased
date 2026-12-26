//! Interaction tests of editing in a browse tab (docs/PROJECT.md 13.9, 13.11 step 6, 7.1
//! layer 2): the real UI over `FakeCore`.

use dbased_commands::{BrowseId, ConnectionId, ConnectionState, EditValue, Event};
use gpui::{Entity, TestAppContext, VisualTestContext};
use gpui_component::{WindowExt as _, table::TableDelegate as _};

use super::{browse_ids, grid_rows, launch, open_public, open_with_enter, panel};
use crate::{browse_panel::BrowsePanel, state::RowRef, workspace::Workspace};

/// Opens `public.users` and returns its browse and panel.
fn users(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (BrowseId, Entity<BrowsePanel>) {
    open_public(workspace, cx);
    open_with_enter(workspace, "users", cx);
    let browse = browse_ids(workspace, cx)[0];
    (browse, panel(workspace, browse, cx))
}

/// Selects a cell of the grid and gives the grid the keyboard.
fn select_cell(panel: &Entity<BrowsePanel>, row: usize, column: usize, cx: &mut VisualTestContext) {
    let table = panel.read_with(cx, |panel, _| panel.table().expect("a grid").clone());
    table.update(cx, |table, cx| table.set_selected_cell(row, column, cx));
    panel.update_in(cx, |panel, window, cx| panel.focus(window, cx));
    cx.run_until_parked();
}

fn staged(
    workspace: &Entity<Workspace>,
    browse: BrowseId,
    row: RowRef,
    column: u32,
    cx: &mut VisualTestContext,
) -> Option<EditValue> {
    workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let model = state.browse(browse).expect("a browse");
        model.staging.value(row, column).cloned()
    })
}

fn pending(workspace: &Entity<Workspace>, browse: BrowseId, cx: &mut VisualTestContext) -> usize {
    workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).staged_change_count(browse)
    })
}

fn cell_text(
    panel: &Entity<BrowsePanel>,
    row: usize,
    column: usize,
    cx: &mut VisualTestContext,
) -> String {
    panel.read_with(cx, |panel, cx| {
        panel
            .table()
            .expect("a grid")
            .read(cx)
            .delegate()
            .cell_text(row, column, cx)
    })
}

fn email(row: u64) -> RowRef {
    RowRef::Loaded(row)
}

#[gpui::test]
fn typing_in_a_cell_and_pressing_enter_stages_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    select_cell(&panel, 0, 1, cx);

    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    assert!(panel.read_with(cx, |panel, _| panel.is_editing()));
    cx.simulate_input("!");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    assert!(!panel.read_with(cx, |panel, _| panel.is_editing()));
    assert_eq!(
        staged(&workspace, browse, email(0), 1, cx),
        Some(EditValue::Text("user1@example.com!".to_string()))
    );
    assert_eq!(cell_text(&panel, 0, 1, cx), "user1@example.com!");
    assert_eq!(pending(&workspace, browse, cx), 1);
}

#[gpui::test]
fn escape_cancels_the_edit_without_staging(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    select_cell(&panel, 0, 1, cx);

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(panel.read_with(cx, |panel, _| panel.is_editing()));
    cx.simulate_input("lost");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    assert!(!panel.read_with(cx, |panel, _| panel.is_editing()));
    assert_eq!(pending(&workspace, browse, cx), 0);
    assert_eq!(cell_text(&panel, 0, 1, cx), "user1@example.com");
}

#[gpui::test]
fn a_double_click_style_start_and_typing_over_a_cell_both_edit_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    select_cell(&panel, 2, 1, cx);

    panel.update_in(cx, |panel, window, cx| panel.start_edit(None, window, cx));
    cx.run_until_parked();
    assert!(panel.read_with(cx, |panel, _| panel.is_editing()));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    cx.simulate_keystrokes("z");
    cx.run_until_parked();
    assert!(panel.read_with(cx, |panel, _| panel.is_editing()));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(
        staged(&workspace, browse, email(2), 1, cx),
        Some(EditValue::Text("z".to_string()))
    );
}

#[gpui::test]
fn editing_a_cell_back_to_its_loaded_text_unstages_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    select_cell(&panel, 0, 1, cx);
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    cx.simulate_input("!");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(pending(&workspace, browse, cx), 1);

    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    cx.simulate_keystrokes("backspace");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(pending(&workspace, browse, cx), 0);
}

#[gpui::test]
fn set_null_stages_null_and_the_changes_bar_counts_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    select_cell(&panel, 1, 2, cx);
    panel.update_in(cx, |panel, window, cx| panel.set_cell_null(window, cx));
    cx.run_until_parked();
    assert_eq!(
        staged(&workspace, browse, RowRef::Loaded(1), 2, cx),
        Some(EditValue::Null)
    );
    assert_eq!(cell_text(&panel, 1, 2, cx), "NULL");
    assert!(cx.debug_bounds("browse-pending").is_some());
}

#[gpui::test]
fn ctrl_s_applies_the_changes_and_the_grid_shows_the_reloaded_rows(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    select_cell(&panel, 0, 1, cx);
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    cx.simulate_input("!");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();
    assert_eq!(pending(&workspace, browse, cx), 0);
    assert_eq!(cell_text(&panel, 0, 1, cx), "user1@example.com!");
    let status = workspace.read_with(cx, |workspace, cx| {
        workspace
            .state()
            .read(cx)
            .browse(browse)
            .map(|m| m.status_line())
    });
    assert_eq!(
        status.as_deref(),
        Some("Applied: 1 updated, 0 inserted, 0 deleted.")
    );
}

#[gpui::test]
fn ctrl_s_commits_a_field_still_open(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    select_cell(&panel, 0, 1, cx);
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    cx.simulate_input("?");
    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();
    assert_eq!(pending(&workspace, browse, cx), 0);
    assert_eq!(cell_text(&panel, 0, 1, cx), "user1@example.com?");
}

#[gpui::test]
fn a_conflict_marks_the_row_and_keeps_the_staging(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    select_cell(&panel, 3, 1, cx);
    cx.simulate_keystrokes("c");
    cx.run_until_parked();
    cx.simulate_input("onflict");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(pending(&workspace, browse, cx), 1);

    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();
    assert_eq!(pending(&workspace, browse, cx), 1);
    let (mark, status) = workspace.read_with(cx, |workspace, cx| {
        let model = workspace
            .state()
            .read(cx)
            .browse(browse)
            .expect("browse")
            .clone();
        (
            model.staging.mark_of(RowRef::Loaded(3)).map(str::to_string),
            model.status_line(),
        )
    });
    assert_eq!(
        mark.as_deref(),
        Some("The row was deleted or changed since it was loaded.")
    );
    assert!(status.starts_with("Nothing was applied."));
    assert_eq!(cell_text(&panel, 3, 1, cx), "conflict");
}

#[gpui::test]
fn a_new_row_sits_on_top_takes_values_and_is_inserted(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    let before = grid_rows(&panel, cx);
    panel.update_in(cx, |panel, window, cx| panel.add_row(window, cx));
    cx.run_until_parked();

    let table_rows = panel.read_with(cx, |panel, cx| {
        panel
            .table()
            .expect("a grid")
            .read(cx)
            .delegate()
            .rows_count(cx)
    });
    assert_eq!(table_rows as u64, before + 1);
    assert_eq!(cell_text(&panel, 0, 1, cx), "DEFAULT");
    assert_eq!(cell_text(&panel, 1, 1, cx), "user1@example.com");
    assert_eq!(pending(&workspace, browse, cx), 1);

    select_cell(&panel, 0, 1, cx);
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    cx.simulate_input("fresh@example.com");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(cell_text(&panel, 0, 1, cx), "fresh@example.com");

    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();
    assert_eq!(pending(&workspace, browse, cx), 0);
    assert_eq!(grid_rows(&panel, cx), before);
}

#[gpui::test]
fn deleting_a_row_marks_it_and_reverting_undoes_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    select_cell(&panel, 4, 1, cx);
    panel.update_in(cx, |panel, window, cx| panel.delete_row(window, cx));
    cx.run_until_parked();
    assert_eq!(pending(&workspace, browse, cx), 1);
    let deleted = workspace.read_with(cx, |workspace, cx| {
        workspace
            .state()
            .read(cx)
            .browse(browse)
            .map(|m| m.staging.is_deleted(4))
    });
    assert_eq!(deleted, Some(true));

    panel.update_in(cx, |panel, window, cx| panel.revert_row(window, cx));
    cx.run_until_parked();
    assert_eq!(pending(&workspace, browse, cx), 0);
}

#[gpui::test]
fn discard_all_empties_the_staging(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    select_cell(&panel, 4, 1, cx);
    panel.update_in(cx, |panel, window, cx| panel.delete_row(window, cx));
    panel.update_in(cx, |panel, window, cx| panel.add_row(window, cx));
    cx.run_until_parked();
    assert_eq!(pending(&workspace, browse, cx), 2);
    panel.update_in(cx, |panel, window, cx| panel.discard_changes(window, cx));
    cx.run_until_parked();
    assert_eq!(pending(&workspace, browse, cx), 0);
}

#[gpui::test]
fn a_view_and_a_generated_column_cannot_be_edited(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "active_users", cx);
    let browse = browse_ids(&workspace, cx)[0];
    let view = panel(&workspace, browse, cx);
    select_cell(&view, 0, 1, cx);
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    assert!(!view.read_with(cx, |panel, _| panel.is_editing()));
    view.update_in(cx, |panel, window, cx| panel.add_row(window, cx));
    assert_eq!(pending(&workspace, browse, cx), 0);
    assert!(cx.debug_bounds("browse-apply").is_none());

    open_with_enter(&workspace, "orders", cx);
    let orders = browse_ids(&workspace, cx)[1];
    let orders_panel = panel(&workspace, orders, cx);
    select_cell(&orders_panel, 0, 0, cx);
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    assert!(!orders_panel.read_with(cx, |panel, _| panel.is_editing()));
    let notice = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).notice.clone()
    });
    assert!(notice.is_some_and(|text| text.contains("always generated")));
}

#[gpui::test]
fn closing_with_staged_changes_asks_first(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    select_cell(&panel, 4, 1, cx);
    panel.update_in(cx, |panel, window, cx| panel.delete_row(window, cx));
    cx.run_until_parked();

    cx.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(browse_ids(&workspace, cx), vec![browse]);

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(browse_ids(&workspace, cx), vec![browse]);
    assert_eq!(pending(&workspace, browse, cx), 1);

    cx.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(browse_ids(&workspace, cx).is_empty());
}

#[gpui::test]
fn preview_shows_the_core_sql_and_apply_from_it_commits(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    select_cell(&panel, 4, 1, cx);
    panel.update_in(cx, |panel, window, cx| panel.delete_row(window, cx));
    panel.update_in(cx, |panel, window, cx| panel.preview_changes(window, cx));
    cx.run_until_parked();
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(cx.debug_bounds("preview-sql").is_some());
    let sql = workspace.read_with(cx, |workspace, cx| {
        workspace
            .state()
            .read(cx)
            .browse(browse)
            .and_then(|m| m.preview.clone())
    });
    assert!(sql.is_some());

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(pending(&workspace, browse, cx), 0);
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui::test]
fn a_keyless_table_offers_the_all_columns_opt_in(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let tree = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).tree().clone()
    });
    tree.update_in(cx, |tree, window, cx| {
        tree.set_selected_index(Some(0), cx);
        tree.focus(window, cx);
    });
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.open_table(
            dbased_commands::ConnectionId(1),
            dbased_commands::TableName {
                schema: "sales".to_string(),
                name: "invoices".to_string(),
            },
            window,
            cx,
        );
    });
    cx.run_until_parked();
    let browse = browse_ids(&workspace, cx)[0];
    assert!(cx.debug_bounds("browse-all-columns").is_some());
    assert!(cx.debug_bounds("browse-apply").is_none());
    workspace.read_with(cx, |workspace, cx| {
        assert!(!workspace.state().read(cx).browse_can_edit(browse));
    });

    workspace.update(cx, |workspace, cx| {
        workspace.state().update(cx, |state, cx| {
            state.enable_all_columns_key(browse);
            cx.notify();
        });
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("browse-all-columns").is_none());
    assert!(cx.debug_bounds("browse-apply").is_some());
}

fn is_editing(panel: &Entity<BrowsePanel>, cx: &mut VisualTestContext) -> bool {
    panel.read_with(cx, |panel, _| panel.is_editing())
}

fn scroll_to_row(panel: &Entity<BrowsePanel>, row: usize, cx: &mut VisualTestContext) {
    let table = panel.read_with(cx, |panel, _| panel.table().expect("a grid").clone());
    table.update(cx, |table, cx| table.scroll_to_row(row, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn scrolling_to_the_end_while_editing_keeps_the_text_and_loads_afterwards(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    select_cell(&panel, 0, 1, cx);
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    cx.simulate_input("!");

    scroll_to_row(&panel, 199, cx);
    assert!(is_editing(&panel, cx));
    assert_eq!(grid_rows(&panel, cx), 200);

    panel.update_in(cx, |panel, window, cx| panel.commit_edit(window, cx));
    cx.run_until_parked();
    assert_eq!(
        staged(&workspace, browse, email(0), 1, cx),
        Some(EditValue::Text("user1@example.com!".to_string()))
    );
    scroll_to_row(&panel, 199, cx);
    assert!(grid_rows(&panel, cx) > 200);
}

#[gpui::test]
fn losing_the_connection_while_editing_keeps_the_typed_text(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    select_cell(&panel, 0, 1, cx);
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    cx.simulate_input("!");

    workspace.update_in(cx, |workspace, window, cx| {
        let lost = Event::ConnectionStateChanged {
            id: ConnectionId(1),
            state: ConnectionState::Disconnected,
        };
        workspace.apply_events(vec![lost], window, cx);
    });
    cx.run_until_parked();
    assert!(is_editing(&panel, cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    assert_eq!(
        staged(&workspace, browse, email(0), 1, cx),
        Some(EditValue::Text("user1@example.com!".to_string()))
    );
}

#[gpui::test]
fn closing_the_tab_with_an_open_field_asks_about_its_text(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    select_cell(&panel, 0, 1, cx);
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    cx.simulate_input("!");

    cx.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();

    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(browse_ids(&workspace, cx), vec![browse]);
    assert_eq!(pending(&workspace, browse, cx), 1);
}

#[gpui::test]
fn reloading_with_an_open_field_asks_about_its_text(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    select_cell(&panel, 0, 1, cx);
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    cx.simulate_input("!");

    panel.update_in(cx, |panel, window, cx| panel.refresh_asking(window, cx));
    cx.run_until_parked();

    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(pending(&workspace, browse, cx), 1);
}

#[gpui::test]
fn deleting_the_only_new_row_twice_leaves_the_loaded_rows_alone(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    panel.update_in(cx, |panel, window, cx| panel.add_row(window, cx));
    cx.run_until_parked();

    panel.update_in(cx, |panel, window, cx| panel.delete_row(window, cx));
    panel.update_in(cx, |panel, window, cx| panel.delete_row(window, cx));
    cx.run_until_parked();

    assert_eq!(pending(&workspace, browse, cx), 0);
}

fn grid_has_keyboard(panel: &Entity<BrowsePanel>, cx: &mut VisualTestContext) -> bool {
    panel.update_in(cx, |panel, window, cx| panel.is_focused(window, cx))
}

/// Opens the e-mail of the first user and types `!` in it.
fn type_in_first_email(panel: &Entity<BrowsePanel>, cx: &mut VisualTestContext) {
    // @NOTE: only an active window reports that a field lost the keyboard.
    cx.update(|window, _| window.activate_window());
    select_cell(panel, 0, 1, cx);
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    cx.simulate_input("!");
}

#[gpui::test]
fn opening_the_search_box_over_an_open_field_keeps_what_was_typed(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    type_in_first_email(&panel, cx);

    cx.simulate_keystrokes("ctrl-k");
    cx.run_until_parked();
    assert!(!grid_has_keyboard(&panel, cx));
    cx.simulate_input("ord");
    cx.run_until_parked();
    assert_eq!(
        staged(&workspace, browse, email(0), 1, cx),
        Some(EditValue::Text("user1@example.com!".to_string()))
    );
    assert!(!is_editing(&panel, cx));

    // The first one empties the box.
    cx.simulate_keystrokes("escape escape");
    super::settle(cx);
    assert!(grid_has_keyboard(&panel, cx));
}

#[gpui::test]
fn the_editor_shortcut_leaves_the_keyboard_on_the_browse_tab(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (_, panel) = users(&workspace, cx);
    type_in_first_email(&panel, cx);

    cx.simulate_keystrokes("ctrl-1");
    cx.run_until_parked();

    assert!(!is_editing(&panel, cx));
    assert!(grid_has_keyboard(&panel, cx));
}

#[gpui::test]
fn the_menu_takes_the_keyboard_from_an_open_field(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (browse, panel) = users(&workspace, cx);
    type_in_first_email(&panel, cx);

    cx.simulate_keystrokes("f10");
    cx.run_until_parked();
    assert!(!grid_has_keyboard(&panel, cx));
    assert_eq!(pending(&workspace, browse, cx), 1);

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(grid_has_keyboard(&panel, cx));
}
