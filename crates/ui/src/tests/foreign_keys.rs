//! Following foreign keys (docs/PROJECT.md 33.1), over `FakeCore`.

use dbased_commands::{
    BrowseId, Command, KeyDetail, KeyKind, ReferentialAction, TableName, Value, fake::FakeCore,
};
#[cfg(not(feature = "table-grid"))]
use gpui::Modifiers;
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{
    Sent, browse_ids, commands, dialog_open, grid_rows, launch_on, open_public, open_with_enter,
    panel, press_key, run_script, settle,
};
use crate::{browse_panel::BrowsePanel, workspace::Workspace};

pub(super) const USER_ID: usize = 1;

fn public(name: &str) -> TableName {
    TableName {
        schema: "public".into(),
        name: name.into(),
    }
}

fn foreign(columns: &[&str], target: &str, target_columns: &[&str]) -> KeyDetail {
    let owned = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
    KeyDetail {
        kind: KeyKind::Foreign {
            target: public(target),
            target_columns: owned(target_columns),
            on_update: ReferentialAction::NoAction,
            on_delete: ReferentialAction::NoAction,
        },
        name: None,
        columns: owned(columns),
        states: Vec::new(),
    }
}

/// `public.orders` in a tab, its first 450 rows and its keys in.
pub(super) fn open_orders(
    core: FakeCore,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Sent, BrowseId, &mut VisualTestContext) {
    let (workspace, sent, cx) = launch_on(core, cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "orders", cx);
    settle(cx);
    let browse = browse_ids(&workspace, cx)[0];
    (workspace, sent, browse, cx)
}

fn current(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> BrowseId {
    workspace.read_with(cx, |workspace, cx| {
        let browses = &workspace.state().read(cx).browses;
        browses.active().expect("a browse tab")
    })
}

pub(super) fn select_cell(
    panel: &Entity<BrowsePanel>,
    row: usize,
    column: usize,
    cx: &mut VisualTestContext,
) {
    panel.update_in(cx, |panel, window, cx| {
        panel.focus(window, cx);
        let table = panel.table().expect("a grid").clone();
        table.update(cx, |table, cx| {
            table.set_selected_cell(row, column, cx);
        });
    });
    settle(cx);
}

fn filters(sent: &Sent) -> Vec<Vec<(String, Value)>> {
    commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::OpenBrowse {
                filter: Some(filter),
                ..
            } => Some(
                filter
                    .conditions
                    .into_iter()
                    .map(|condition| (condition.column, condition.value))
                    .collect(),
            ),
            _ => None,
        })
        .collect()
}

pub(super) fn on_screen(selector: &str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(Box::leak(selector.to_string().into_boxed_str()))
        .is_some()
}

#[gpui::test]
fn f12_opens_the_referenced_row_in_the_same_tab(cx: &mut TestAppContext) {
    let (workspace, sent, browse, cx) = open_orders(FakeCore::new(), cx);
    let orders = panel(&workspace, browse, cx);
    select_cell(&orders, 2, USER_ID, cx);

    press_key("f12", cx);

    let target = current(&workspace, cx);
    assert_ne!(target, browse);
    assert_eq!(filters(&sent), [vec![("id".to_string(), Value::Int(3))]]);
    assert_eq!(grid_rows(&orders, cx), 1);
    assert!(on_screen("filter-strip:users · id = 3", cx));
    let tabs = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).browses.tabs().count()
    });
    assert_eq!(tabs, 1);
}

#[gpui::test]
fn going_back_keeps_the_selection_and_asks_nothing(cx: &mut TestAppContext) {
    let (workspace, sent, browse, cx) = open_orders(FakeCore::new(), cx);
    let orders = panel(&workspace, browse, cx);
    select_cell(&orders, 150, USER_ID, cx);
    press_key("f12", cx);
    let asked = commands(&sent).len();

    press_key("alt-left", cx);

    assert_eq!(current(&workspace, cx), browse);
    let selected = orders.read_with(cx, |panel, cx| {
        panel.table().expect("a grid").read(cx).selected_cell(cx)
    });
    assert_eq!(selected, Some((150, USER_ID)));
    let since: Vec<_> = commands(&sent).split_off(asked);
    assert!(
        !since
            .iter()
            .any(|command| matches!(command, Command::OpenBrowse { .. })),
        "{since:?}"
    );
    press_key("alt-right", cx);
    assert_eq!(grid_rows(&orders, cx), 1);
}

#[gpui::test]
fn ctrl_c_on_a_key_cell_copies_and_opens_nothing(cx: &mut TestAppContext) {
    let (workspace, sent, browse, cx) = open_orders(FakeCore::new(), cx);
    let orders = panel(&workspace, browse, cx);
    select_cell(&orders, 2, USER_ID, cx);

    press_key("ctrl-c", cx);

    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("3"));
    assert!(filters(&sent).is_empty());
}

#[gpui::test]
fn several_keys_offer_a_list_and_enter_takes_the_first(cx: &mut TestAppContext) {
    let mut core = FakeCore::new();
    core.add_key(public("orders"), foreign(&["user_id"], "sleep", &["id"]));
    let (workspace, sent, browse, cx) = open_orders(core, cx);
    let orders = panel(&workspace, browse, cx);
    select_cell(&orders, 0, USER_ID, cx);

    press_key("f12", cx);
    assert!(filters(&sent).is_empty());
    // @NOTE: the test platform draws no frame by itself.
    for _ in 0..2 {
        cx.update(|window, cx| window.simulate_next_frame(cx));
        settle(cx);
    }
    press_key("enter", cx);

    assert_eq!(filters(&sent), [vec![("id".to_string(), Value::Int(1))]]);
    assert!(on_screen("filter-strip:users · id = 1", cx));
}

#[gpui::test]
fn a_two_column_key_filters_by_both(cx: &mut TestAppContext) {
    let mut core = FakeCore::new();
    let key = foreign(&["id", "user_id"], "orders", &["id", "user_id"]);
    core.add_key(public("orders"), key);
    let (workspace, sent, browse, cx) = open_orders(core, cx);
    let orders = panel(&workspace, browse, cx);
    select_cell(&orders, 4, 0, cx);

    press_key("f12", cx);

    let expected = vec![
        ("id".to_string(), Value::Int(5)),
        ("user_id".to_string(), Value::Int(5)),
    ];
    assert_eq!(filters(&sent), [expected]);
    assert_eq!(grid_rows(&orders, cx), 1);
}

#[gpui::test]
fn a_cell_of_no_key_leads_nowhere(cx: &mut TestAppContext) {
    let (workspace, sent, browse, cx) = open_orders(FakeCore::new(), cx);
    let orders = panel(&workspace, browse, cx);
    select_cell(&orders, 2, 0, cx);

    press_key("f12", cx);

    assert!(filters(&sent).is_empty());
}

#[gpui::test]
fn a_waiting_read_can_be_cancelled(cx: &mut TestAppContext) {
    let mut core = FakeCore::new();
    core.add_key(public("orders"), foreign(&["id"], "sleep", &["id"]));
    let (workspace, sent, browse, cx) = open_orders(core, cx);
    let orders = panel(&workspace, browse, cx);
    select_cell(&orders, 0, 0, cx);
    press_key("f12", cx);
    let target = current(&workspace, cx);

    super::click("filter-cancel", cx);

    assert!(
        commands(&sent)
            .iter()
            .any(|command| matches!(command, Command::CancelBrowse { .. }))
    );
    let failure = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        state.browse(target).and_then(|model| model.failure.clone())
    });
    assert_eq!(failure.as_deref(), Some("The read was cancelled."));
}

#[gpui::test]
fn show_all_rows_is_a_step_that_back_undoes(cx: &mut TestAppContext) {
    let (workspace, _, browse, cx) = open_orders(FakeCore::new(), cx);
    let orders = panel(&workspace, browse, cx);
    select_cell(&orders, 2, USER_ID, cx);
    press_key("f12", cx);

    super::click("filter-show-all", cx);
    assert!(grid_rows(&orders, cx) > 1);
    press_key("alt-left", cx);

    assert_eq!(grid_rows(&orders, cx), 1);
}

#[gpui::test]
fn closing_the_tab_closes_every_step(cx: &mut TestAppContext) {
    let (workspace, sent, browse, cx) = open_orders(FakeCore::new(), cx);
    let orders = panel(&workspace, browse, cx);
    select_cell(&orders, 2, USER_ID, cx);
    press_key("f12", cx);
    let target = current(&workspace, cx);

    press_key("ctrl-w", cx);

    let closed: Vec<BrowseId> = commands(&sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::CloseBrowse { browse } => Some(browse),
            _ => None,
        })
        .collect();
    assert!(
        closed.contains(&browse) && closed.contains(&target),
        "{closed:?}"
    );
    assert!(browse_ids(&workspace, cx).is_empty());
}

#[gpui::test]
fn staged_changes_send_the_jump_to_a_new_tab(cx: &mut TestAppContext) {
    let (workspace, _, browse, cx) = open_orders(FakeCore::new(), cx);
    let orders = panel(&workspace, browse, cx);
    select_cell(&orders, 2, 2, cx);
    press_key("enter", cx);
    press_key("9", cx);
    press_key("enter", cx);
    select_cell(&orders, 2, USER_ID, cx);

    press_key("f12", cx);

    let (tabs, staged) = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        (
            state.browses.tabs().count(),
            state.staged_change_count(browse),
        )
    });
    assert_eq!((tabs, staged), (2, 1));
}

#[gpui::test]
fn exporting_a_filtered_table_asks_for_its_browse(cx: &mut TestAppContext) {
    let (workspace, sent, browse, cx) = open_orders(FakeCore::new(), cx);
    let orders = panel(&workspace, browse, cx);
    select_cell(&orders, 2, USER_ID, cx);
    press_key("f12", cx);
    let target = current(&workspace, cx);

    press_key("ctrl-shift-x", cx);
    assert!(dialog_open(cx), "the export dialog opens");
    press_key("enter", cx);

    let exported = commands(&sent)
        .into_iter()
        .find_map(|command| match command {
            Command::ExportBrowse { browse, .. } => Some(browse),
            _ => None,
        });
    assert_eq!(exported, Some(target));
}

#[gpui::test]
fn a_result_opens_the_referenced_row_in_a_new_tab(cx: &mut TestAppContext) {
    let mut core = FakeCore::new();
    core.set_column_origins(vec![Some(dbased_commands::ColumnOrigin {
        table: public("orders"),
        column: "user_id".into(),
        table_named_once: true,
    })]);
    let (workspace, sent, cx) = launch_on(core, cx);
    run_script(&workspace, "select 3", cx);
    let result = super::export::first_result(&workspace, cx);
    result.update_in(cx, |panel, window, cx| {
        panel.focus(window, cx);
        let table = panel.table().expect("a grid").clone();
        table.update(cx, |table, cx| table.set_selected_cell(1, 0, cx));
    });
    settle(cx);

    press_key("f12", cx);

    assert_eq!(filters(&sent).len(), 1);
    assert_eq!(browse_ids(&workspace, cx).len(), 1);
}

// @NOTE: the library's table draws no arrow.
#[cfg(not(feature = "table-grid"))]
#[gpui::test]
fn the_arrow_area_follows_and_the_rest_of_the_cell_selects(cx: &mut TestAppContext) {
    let (workspace, sent, browse, cx) = open_orders(FakeCore::new(), cx);
    let orders = panel(&workspace, browse, cx);
    select_cell(&orders, 2, USER_ID, cx);
    let corner = orders.read_with(cx, |panel, cx| {
        let table = panel.table().expect("a grid").read(cx);
        (
            table.cell_corner(2, USER_ID, cx).expect("a cell"),
            table.col_width(USER_ID, cx).expect("a column"),
        )
    });
    let (corner, width) = corner;
    let inside = gpui::point(corner.x + gpui::px(4.), corner.y - gpui::px(4.));
    let arrow = gpui::point(corner.x + width - gpui::px(8.), corner.y - gpui::px(4.));

    cx.simulate_click(inside, Modifiers::none());
    settle(cx);
    assert!(filters(&sent).is_empty());
    let secondary = cx.update(|_, cx| Modifiers::secondary_key(cx));
    cx.simulate_click(inside, secondary);
    settle(cx);
    assert_eq!(filters(&sent).len(), 1);
    press_key("alt-left", cx);
    cx.simulate_click(arrow, Modifiers::none());
    settle(cx);

    assert_eq!(filters(&sent).len(), 2);
}

fn foreign_in(schema: &str, columns: &[&str], target: &str) -> KeyDetail {
    let mut key = foreign(columns, target, &["id"]);
    if let KeyKind::Foreign { target, .. } = &mut key.kind {
        target.schema = schema.into();
    }
    key
}

#[cfg(not(feature = "table-grid"))]
mod pointer {
    use dbased_commands::LimitKey;
    use gpui::{MouseButton, Pixels, Point, point};

    use super::*;
    use crate::tests::grid::{Grid, cell_center, grid};

    fn arrow_of(grid: &Grid, row: usize, column: usize, cx: &mut VisualTestContext) -> bool {
        grid.read_with(cx, |grid, cx| grid.delegate(cx).has_arrow(row, column, cx))
    }

    fn row_number(grid: &Grid, row: usize, cx: &mut VisualTestContext) -> Point<Pixels> {
        let left = grid.read_with(cx, |grid, cx| grid.viewport(cx).left());
        let width = grid.read_with(cx, |grid, cx| grid.gutter_width(cx));
        point(left + width / 2., cell_center(grid, row, 0, cx).y)
    }

    fn right_click(position: Point<Pixels>, cx: &mut VisualTestContext) {
        cx.simulate_mouse_down(position, MouseButton::Right, Modifiers::none());
        settle(cx);
        cx.simulate_mouse_up(position, MouseButton::Right, Modifiers::none());
        settle(cx);
    }

    /// Takes the first entry of the submenu the menu starts with.
    pub(super) fn take_first_reference(cx: &mut VisualTestContext) {
        for key in ["down", "right", "enter"] {
            press_key(key, cx);
        }
    }

    #[gpui::test]
    fn null_has_no_arrow(cx: &mut TestAppContext) {
        let mut core = FakeCore::new();
        core.add_key(public("users"), foreign(&["nickname"], "orders", &["id"]));
        let (workspace, sent, cx) = launch_on(core, cx);
        open_public(&workspace, cx);
        open_with_enter(&workspace, "users", cx);
        settle(cx);
        let browse = browse_ids(&workspace, cx)[0];
        let users = panel(&workspace, browse, cx);
        let grid = grid(&users, cx);
        assert!(!arrow_of(&grid, 0, 2, cx), "the first nickname is NULL");
        assert!(arrow_of(&grid, 1, 2, cx));

        select_cell(&users, 0, 2, cx);
        press_key("f12", cx);

        assert!(filters(&sent).is_empty());
    }

    #[gpui::test]
    fn a_ctrl_press_dragged_away_selects_and_does_not_jump(cx: &mut TestAppContext) {
        let (workspace, sent, browse, cx) = open_orders(FakeCore::new(), cx);
        let orders = panel(&workspace, browse, cx);
        let grid = grid(&orders, cx);
        let from = cell_center(&grid, 1, USER_ID, cx);
        let to = cell_center(&grid, 3, USER_ID, cx);
        let secondary = cx.update(|_, cx| Modifiers::secondary_key(cx));

        cx.simulate_mouse_down(from, MouseButton::Left, secondary);
        cx.simulate_mouse_move(to, Some(MouseButton::Left), secondary);
        // @NOTE: back over the cell it left, which is no longer a click on it.
        cx.simulate_mouse_move(from, Some(MouseButton::Left), secondary);
        cx.simulate_mouse_move(to, Some(MouseButton::Left), secondary);
        cx.simulate_mouse_up(to, MouseButton::Left, secondary);
        settle(cx);

        assert!(filters(&sent).is_empty());
        let rows = grid.read_with(cx, |grid, cx| {
            let extent = grid.delegate(cx).extent(cx);
            grid.selection(cx).row_ranges(extent)
        });
        assert_eq!(rows, std::iter::once(1..4).collect::<Vec<_>>());
    }

    #[gpui::test]
    fn a_row_number_offers_what_refers_to_the_row(cx: &mut TestAppContext) {
        let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
        open_public(&workspace, cx);
        open_with_enter(&workspace, "users", cx);
        settle(cx);
        let browse = browse_ids(&workspace, cx)[0];
        let grid = grid(&panel(&workspace, browse, cx), cx);

        right_click(row_number(&grid, 2, cx), cx);
        take_first_reference(cx);

        assert_eq!(
            filters(&sent),
            [vec![("user_id".to_string(), Value::Int(3))]]
        );
        assert_eq!(browse_ids(&workspace, cx).len(), 2);
    }

    #[gpui::test]
    fn the_back_limit_drops_the_oldest_step(cx: &mut TestAppContext) {
        let mut core = FakeCore::new();
        core.add_key(public("users"), foreign(&["id"], "orders", &["id"]));
        let (workspace, sent, browse, cx) = open_orders(core, cx);
        workspace.update_in(cx, |workspace, _, cx| {
            workspace.state().update(cx, |state, _| {
                state.limits.set(LimitKey::BackSteps, 1);
            });
        });
        let tab = panel(&workspace, browse, cx);
        select_cell(&tab, 2, USER_ID, cx);
        press_key("f12", cx);
        let second = current(&workspace, cx);
        select_cell(&tab, 0, 0, cx);

        press_key("f12", cx);

        let third = current(&workspace, cx);
        assert!(commands(&sent).iter().any(
            |command| matches!(command, Command::CloseBrowse { browse: closed } if *closed == browse)
        ));
        assert_eq!(browse_ids(&workspace, cx), [second, third]);
        press_key("alt-left", cx);
        press_key("alt-left", cx);
        assert_eq!(current(&workspace, cx), second);
    }
}

/// The result of `script`, its columns coming from `origins`, with one cell selected.
fn result_of_origins<'a>(
    mut core: FakeCore,
    script: &str,
    origins: &[(&'static str, &'static str, bool)],
    column: usize,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, Sent, &'a mut VisualTestContext) {
    let origins = origins.iter().map(|(table, column, once)| {
        Some(dbased_commands::ColumnOrigin {
            table: public(table),
            column: column.to_string(),
            table_named_once: *once,
        })
    });
    core.set_column_origins(origins.collect());
    let (workspace, sent, cx) = launch_on(core, cx);
    run_script(&workspace, script, cx);
    let result = super::export::first_result(&workspace, cx);
    result.update_in(cx, |panel, window, cx| {
        panel.focus(window, cx);
        let table = panel.table().expect("a grid").clone();
        table.update(cx, |table, cx| table.set_selected_cell(1, column, cx));
    });
    settle(cx);
    (workspace, sent, cx)
}

fn composite_key() -> KeyDetail {
    foreign(&["id", "user_id"], "orders", &["id", "user_id"])
}

#[gpui::test]
fn a_composite_key_of_a_result_filters_by_both(cx: &mut TestAppContext) {
    let mut core = FakeCore::new();
    core.add_key(public("orders"), composite_key());
    let origins = [("orders", "id", true), ("orders", "user_id", true)];
    let (_, sent, cx) = result_of_origins(core, "select 3 2", &origins, 0, cx);

    press_key("f12", cx);

    let opened = filters(&sent);
    let columns: Vec<&str> = opened[0].iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(columns, ["id", "user_id"]);
}

#[gpui::test]
fn a_table_named_twice_has_no_composite_key(cx: &mut TestAppContext) {
    let mut core = FakeCore::new();
    core.add_key(public("orders"), composite_key());
    let origins = [("orders", "id", false), ("orders", "user_id", false)];
    let (_, sent, cx) = result_of_origins(core, "select 3 2", &origins, 0, cx);

    press_key("f12", cx);

    assert!(filters(&sent).is_empty());
}

#[gpui::test]
fn several_keys_of_a_result_offer_a_list(cx: &mut TestAppContext) {
    let mut core = FakeCore::new();
    core.add_key(
        public("orders"),
        foreign_in("sales", &["user_id"], "invoices"),
    );
    let origins = [("orders", "user_id", true)];
    let (_, sent, cx) = result_of_origins(core, "select 3", &origins, 0, cx);

    press_key("f12", cx);
    assert!(filters(&sent).is_empty());
    for _ in 0..2 {
        cx.update(|window, cx| window.simulate_next_frame(cx));
        settle(cx);
    }
    press_key("down", cx);
    press_key("enter", cx);

    let schemas: Vec<String> = commands(&sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::OpenBrowse { table, .. } => Some(table.schema),
            _ => None,
        })
        .collect();
    assert_eq!(schemas, ["sales"]);
}

#[gpui::test]
fn a_target_in_another_schema_is_opened_and_named(cx: &mut TestAppContext) {
    let mut core = FakeCore::new();
    core.add_key(public("orders"), foreign_in("sales", &["id"], "invoices"));
    let (workspace, _, browse, cx) = open_orders(core, cx);
    let orders = panel(&workspace, browse, cx);
    select_cell(&orders, 0, 0, cx);

    press_key("f12", cx);

    let target = current(&workspace, cx);
    let schema = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        state.browse(target).map(|model| model.table.schema.clone())
    });
    assert_eq!(schema.as_deref(), Some("sales"));
    assert!(on_screen("filter-strip:invoices · id = 1", cx));
}

#[cfg(not(feature = "table-grid"))]
#[gpui::test]
fn a_result_cell_offers_what_refers_to_it(cx: &mut TestAppContext) {
    let origins = [("users", "id", true)];
    let (workspace, sent, cx) = result_of_origins(FakeCore::new(), "select 3", &origins, 0, cx);
    let result = super::export::first_result(&workspace, cx);
    let grid = result.read_with(cx, |panel, _| panel.table().expect("a grid").clone());
    let cell = crate::tests::grid::cell_center(&grid, 1, 0, cx);

    cx.simulate_mouse_down(cell, gpui::MouseButton::Right, Modifiers::none());
    settle(cx);
    pointer::take_first_reference(cx);

    let opened = filters(&sent);
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0][0].0, "user_id");
}
