//! Interaction tests of the structure views (docs/PROJECT.md 19.1 to 19.3, 19.10 D6): the real
//! UI over `FakeCore`, driven through the keymap.

use dbased_commands::{
    BrowseId, ColumnDetail, Command, ConnectionId, DetailSection, Details, Event, ObjectSummary,
    RelationKind, RequestId, RowEstimate, TableName, fake::FakeCore,
};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{
    Sent, browse_ids, commands, labels, launch, launch_on, open_public, open_with_enter, panel,
    run_script, select, settle,
};
use crate::{state::DetailView, workspace::Workspace};

const POSTGRES: ConnectionId = ConnectionId(1);

fn loads(sent: &Sent) -> Vec<(RequestId, DetailSection)> {
    commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::LoadDetails {
                request, section, ..
            } => Some((request, section)),
            _ => None,
        })
        .collect()
}

fn sections(sent: &Sent) -> Vec<DetailSection> {
    loads(sent)
        .into_iter()
        .map(|(_, section)| section)
        .collect()
}

fn opened_tables(sent: &Sent) -> usize {
    commands(sent)
        .iter()
        .filter(|command| matches!(command, Command::OpenBrowse { .. }))
        .count()
}

fn keys(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys);
    settle(cx);
}

fn has(selector: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn active(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> BrowseId {
    workspace
        .read_with(cx, |workspace, cx| {
            workspace.state().read(cx).browses.active()
        })
        .expect("a browse tab on screen")
}

fn view(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> DetailView {
    let browse = active(workspace, cx);
    let panel = panel(workspace, browse, cx);
    panel.read_with(cx, |panel, cx| panel.view(cx))
}

/// The texts of every cell of the list `index` of the view on screen.
fn list(
    workspace: &Entity<Workspace>,
    index: usize,
    cx: &mut VisualTestContext,
) -> Vec<Vec<String>> {
    let browse = active(workspace, cx);
    let panel = panel(workspace, browse, cx);
    let details = panel.read_with(cx, |panel, _| panel.details().clone());
    details.read_with(cx, |details, cx| {
        let tables = details.list_tables(cx);
        let delegate = tables[index].read(cx).delegate();
        (0..)
            .map_while(|row| {
                delegate.row(row).map(|row| {
                    let cells = row.cells.iter();
                    cells.map(|cell| cell.text.clone()).collect()
                })
            })
            .collect()
    })
}

fn select_cell(
    workspace: &Entity<Workspace>,
    index: usize,
    row: usize,
    column: usize,
    cx: &mut VisualTestContext,
) {
    let browse = active(workspace, cx);
    let panel = panel(workspace, browse, cx);
    let details = panel.read_with(cx, |panel, _| panel.details().clone());
    let table = details.read_with(cx, |details, cx| details.list_tables(cx)[index].clone());
    table.update_in(cx, |table, window, cx| {
        table.set_selected_cell(row, column, cx);
        gpui::Focusable::focus_handle(table, cx).focus(window, cx);
    });
    settle(cx);
}

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

/// Opens `public.users` with its rows.
fn users(cx: &mut TestAppContext) -> (Entity<Workspace>, Sent, &mut VisualTestContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    settle(cx);
    (workspace, sent, cx)
}

fn table(schema: &str, name: &str) -> TableName {
    TableName {
        schema: schema.to_string(),
        name: name.to_string(),
    }
}

/// A tab on a table whose details never arrive, to answer them by hand.
fn open_sleeping(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    workspace.update_in(cx, |workspace, window, cx| {
        let sleep = table("public", "sleep");
        workspace.open_table_on(POSTGRES, sleep, DetailView::Columns, window, cx);
    });
    settle(cx);
}

fn wide_columns(count: u32) -> Details {
    let column = |position: u32| ColumnDetail {
        position,
        name: format!("column_{position}"),
        type_name: "text".to_string(),
        nullable: true,
        default: None,
        primary_key: false,
        foreign_key: false,
        extras: Vec::new(),
        collation: None,
        comment: None,
    };
    Details::Columns {
        summary: ObjectSummary {
            kind: RelationKind::Table,
            comment: None,
            owner: None,
            engine: None,
            partitions: 0,
            size: None,
            rows: RowEstimate::Unknown,
        },
        columns: (1..=count).map(column).collect(),
    }
}

fn answer(
    workspace: &Entity<Workspace>,
    request: RequestId,
    details: Details,
    cx: &mut VisualTestContext,
) {
    workspace.update_in(cx, |workspace, window, cx| {
        let event = Event::DetailsLoaded { request, details };
        workspace.apply_events(vec![event], window, cx);
    });
    settle(cx);
}

fn stage_change(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let browse = active(workspace, cx);
    let panel = panel(workspace, browse, cx);
    let grid = panel.read_with(cx, |panel, _| panel.table().expect("a grid").clone());
    grid.update(cx, |grid, cx| grid.set_selected_cell(1, 2, cx));
    panel.update_in(cx, |panel, window, cx| panel.set_cell_null(window, cx));
    settle(cx);
}

#[gpui::test]
fn a_view_is_asked_once_and_data_keeps_its_place_and_changes(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = users(cx);
    stage_change(&workspace, cx);

    keys("alt-4", cx);
    assert_eq!(view(&workspace, cx), DetailView::Keys);
    assert_eq!(sections(&sent), vec![DetailSection::Keys]);
    assert_eq!(list(&workspace, 0, cx)[0][0], "Primary key");
    assert_eq!(list(&workspace, 1, cx)[0][0], "public.orders");

    keys("alt-1", cx);
    keys("alt-4", cx);
    keys("alt-1", cx);
    assert_eq!(sections(&sent).len(), 1);
    assert_eq!(opened_tables(&sent), 1);

    let browse = active(&workspace, cx);
    let panel = panel(&workspace, browse, cx);
    let (selected, focused) = panel.update_in(cx, |panel, window, cx| {
        let grid = panel.table().expect("a grid").read(cx);
        (grid.selected_cell(cx), panel.is_focused(window, cx))
    });
    assert_eq!(selected, Some((1, 2)));
    assert!(focused);
    let pending = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).staged_change_count(browse)
    });
    assert_eq!(pending, 1);
}

#[gpui::test]
fn each_key_shows_its_view_and_asks_only_for_it(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = users(cx);
    for (digit, expected) in [
        ("alt-2", DetailView::Columns),
        ("alt-3", DetailView::Indexes),
        ("alt-4", DetailView::Keys),
        ("alt-5", DetailView::Triggers),
        ("alt-6", DetailView::Ddl),
    ] {
        keys(digit, cx);
        assert_eq!(view(&workspace, cx), expected);
    }
    // @NOTE: the keys were asked for with the first rows, for their arrows.
    let asked = vec![
        DetailSection::Keys,
        DetailSection::Columns,
        DetailSection::Indexes,
        DetailSection::Triggers,
        DetailSection::Ddl,
    ];
    assert_eq!(sections(&sent), asked);
}

#[gpui::test]
fn the_views_are_words_in_the_toolbar_that_can_be_clicked(cx: &mut TestAppContext) {
    let (workspace, _, cx) = users(cx);
    for selector in [
        "view-data",
        "view-columns",
        "view-indexes",
        "view-keys",
        "view-triggers",
        "view-ddl",
    ] {
        assert!(has(selector, cx), "{selector}");
    }
    super::click("view-indexes", cx);
    assert_eq!(view(&workspace, cx), DetailView::Indexes);
    assert_eq!(list(&workspace, 0, cx)[0][0], "users_pkey");
    assert!(has("detail-reload", cx));
    assert!(!has("browse-apply", cx));
}

#[gpui::test]
fn alt_enter_opens_the_structure_and_reads_no_rows(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    select(&workspace, "users", cx);
    keys("alt-enter", cx);

    assert_eq!(view(&workspace, cx), DetailView::Columns);
    assert_eq!(opened_tables(&sent), 0);
    assert_eq!(list(&workspace, 0, cx)[1][1], "email");
    assert!(has("detail-summary", cx));

    keys("alt-1", cx);
    keys("alt-2", cx);
    keys("alt-1", cx);
    assert_eq!(opened_tables(&sent), 1);
    let browse = active(&workspace, cx);
    assert_eq!(super::grid_rows(&panel(&workspace, browse, cx), cx), 200);
}

#[gpui::test]
fn alt_enter_on_an_open_table_focuses_its_tab_on_columns(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = users(cx);
    let users = browse_ids(&workspace, cx)[0];
    open_with_enter(&workspace, "orders", cx);

    select(&workspace, "users", cx);
    keys("alt-enter", cx);

    assert_eq!(browse_ids(&workspace, cx).len(), 2);
    assert_eq!(active(&workspace, cx), users);
    assert_eq!(view(&workspace, cx), DetailView::Columns);
    let focused = panel(&workspace, users, cx)
        .update_in(cx, |panel, window, cx| panel.is_focused(window, cx));
    assert!(focused);
    assert_eq!(opened_tables(&sent), 2);

    // Enter goes back to the rows, as it always did.
    open_with_enter(&workspace, "users", cx);
    assert_eq!(view(&workspace, cx), DetailView::Data);
}

#[gpui::test]
fn a_change_of_the_database_reloads_the_shown_view_and_marks_the_others(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = users(cx);
    keys("alt-3", cx);
    keys("alt-2", cx);
    keys("ctrl-t", cx);
    run_script(&workspace, "create table audit (id int)", cx);
    assert_eq!(sections(&sent).len(), 3, "nothing is loaded out of sight");

    // Closing the query tab brings the browse tab back.
    keys("ctrl-w", cx);
    assert_eq!(view(&workspace, cx), DetailView::Columns);
    let after_return = sections(&sent);
    assert_eq!(after_return[3..], [DetailSection::Columns]);

    keys("alt-3", cx);
    keys("alt-4", cx);
    keys("alt-3", cx);
    let now = sections(&sent);
    assert_eq!(now[4..], [DetailSection::Indexes, DetailSection::Keys]);
    assert_eq!(opened_tables(&sent), 1, "Data is not reloaded");

    keys("f5", cx);
    assert_eq!(sections(&sent)[6..], [DetailSection::Indexes]);
}

#[gpui::test]
fn a_failed_reload_keeps_the_list_until_a_reload_works(cx: &mut TestAppContext) {
    let (workspace, _, cx) = users(cx);
    keys("alt-2", cx);
    keys("ctrl-t", cx);
    run_script(&workspace, "drop table users", cx);
    keys("ctrl-w", cx);

    assert!(has("detail-outdated", cx));
    assert_eq!(list(&workspace, 0, cx).len(), 3);

    keys("ctrl-t", cx);
    run_script(&workspace, "create table users (id int)", cx);
    keys("ctrl-w", cx);
    super::click("detail-reload", cx);

    assert!(!has("detail-outdated", cx));
    assert_eq!(list(&workspace, 0, cx).len(), 1);
}

#[gpui::test]
fn a_disconnected_tab_keeps_what_it_loaded_and_offers_to_connect(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = users(cx);
    keys("alt-3", cx);
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.disconnect(POSTGRES, window, cx);
    });
    settle(cx);

    keys("alt-3", cx);
    assert_eq!(list(&workspace, 0, cx).len(), 2);
    assert!(has("detail-connect", cx));
    assert!(!has("detail-reload", cx));
    keys("alt-5", cx);
    assert!(has("detail-not-connected", cx));
    assert!(has("detail-connect-offer", cx));
    assert_eq!(sections(&sent).len(), 2);

    super::click("detail-connect-offer", cx);
    assert_eq!(sections(&sent)[2..], [DetailSection::Triggers]);
    keys("alt-3", cx);
    assert_eq!(sections(&sent)[3..], [DetailSection::Indexes]);
}

#[gpui::test]
fn enter_on_a_foreign_key_opens_the_other_table_on_its_keys(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    select(&workspace, "orders", cx);
    keys("alt-enter", cx);
    keys("alt-4", cx);
    let orders = active(&workspace, cx);
    select_cell(&workspace, 0, 1, 0, cx);

    keys("enter", cx);

    assert_ne!(active(&workspace, cx), orders);
    assert_eq!(view(&workspace, cx), DetailView::Keys);
    let title = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let active = state.browses.active()?;
        Some(state.browse(active)?.title())
    });
    assert_eq!(title.as_deref(), Some("public.users"));
    assert_eq!(opened_tables(&sent), 0);
    // A row of "Referenced by" leads back.
    select_cell(&workspace, 1, 0, 0, cx);
    keys("enter", cx);
    assert_eq!(active(&workspace, cx), orders);
}

#[gpui::test]
fn tab_moves_between_the_two_lists_of_keys(cx: &mut TestAppContext) {
    let (workspace, _, cx) = users(cx);
    keys("alt-4", cx);
    let focused = workspace.update_in(cx, |workspace, window, cx| {
        let panel = workspace.active_browse(cx).expect("a tab");
        let details = panel.read(cx).details().clone();
        let tables = details.read(cx).list_tables(cx);
        let focus: Vec<bool> = tables
            .iter()
            .map(|table| gpui::Focusable::focus_handle(table.read(cx), cx).is_focused(window))
            .collect();
        focus
    });
    assert_eq!(focused, vec![true, false]);
    keys("down", cx);
    keys("tab", cx);
    keys("enter", cx);

    let title = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let active = state.browses.active()?;
        Some(state.browse(active)?.title())
    });
    assert_eq!(title.as_deref(), Some("public.orders"));
}

#[gpui::test]
fn a_late_answer_or_one_for_a_closed_tab_is_ignored(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    open_sleeping(&workspace, cx);
    assert!(has("detail-loading", cx));
    let first = loads(&sent)[0].0;
    keys("f5", cx);
    let second = loads(&sent)[1].0;
    assert_ne!(first, second);

    answer(&workspace, first, wide_columns(2), cx);
    assert!(has("detail-loading", cx));
    answer(&workspace, second, wide_columns(3), cx);
    assert_eq!(list(&workspace, 0, cx).len(), 3);

    keys("alt-3", cx);
    let orphan = loads(&sent)[2].0;
    keys("ctrl-w", cx);
    answer(&workspace, orphan, wide_columns(1), cx);
    assert!(browse_ids(&workspace, cx).is_empty());
    let notice = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).notice.clone()
    });
    assert_eq!(notice, None);
}

#[gpui::test]
fn a_thousand_columns_build_only_what_is_on_screen(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    open_sleeping(&workspace, cx);
    answer(&workspace, loads(&sent)[0].0, wide_columns(1000), cx);

    let browse = active(&workspace, cx);
    let details = panel(&workspace, browse, cx).read_with(cx, |panel, _| panel.details().clone());
    let grid = details.read_with(cx, |details, cx| details.list_tables(cx)[0].clone());
    let visible = grid.read_with(cx, |grid, _| grid.visible_range().rows().clone());
    assert!(visible.len() < 60, "{visible:?}");

    grid.update(cx, |grid, cx| grid.scroll_to_row(999, cx));
    settle(cx);
    let visible = grid.read_with(cx, |grid, _| grid.visible_range().rows().clone());
    assert_eq!(visible.end, 1000);
    assert!(visible.len() < 60, "{visible:?}");
}

#[gpui::test]
fn a_view_says_why_it_has_no_keys_and_still_shows_its_ddl(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    select(&workspace, "active_users", cx);
    keys("alt-enter", cx);
    keys("alt-4", cx);

    assert!(has("detail-message", cx));
    assert!(has("view-keys", cx));
    keys("alt-6", cx);
    assert_eq!(view(&workspace, cx), DetailView::Ddl);
    assert_eq!(sections(&sent).last(), Some(&DetailSection::Ddl));
}

#[gpui::test]
fn saving_on_columns_applies_nothing(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = users(cx);
    stage_change(&workspace, cx);
    keys("alt-2", cx);

    for shortcut in ["ctrl-s", "ctrl-shift-s", "alt-insert", "alt-delete"] {
        keys(shortcut, cx);
    }

    let changed = commands(&sent).iter().any(|command| {
        matches!(
            command,
            Command::ApplyChanges { .. } | Command::PreviewChanges { .. }
        )
    });
    assert!(!changed);
    let browse = active(&workspace, cx);
    let pending = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).staged_change_count(browse)
    });
    assert_eq!(pending, 1);
}

#[gpui::test]
fn a_cell_and_an_index_definition_can_be_copied(cx: &mut TestAppContext) {
    let (workspace, _, cx) = users(cx);
    keys("alt-3", cx);
    select_cell(&workspace, 0, 1, 1, cx);
    keys("ctrl-c", cx);
    assert_eq!(clipboard(cx).as_deref(), Some("nickname"));

    cx.dispatch_action(crate::actions::CopyDefinition);
    settle(cx);
    let definition = clipboard(cx).expect("a definition");
    assert!(definition.starts_with("CREATE INDEX users_nickname_idx"));
}

#[gpui::test]
fn the_views_are_off_outside_a_table_tab(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    keys("ctrl-t", cx);
    keys("alt-3", cx);
    assert!(browse_ids(&workspace, cx).is_empty());
    assert!(sections(&sent).is_empty());
    assert!(labels(&workspace, cx).len() > 1);
}

#[gpui::test]
fn sqlite_says_that_checks_are_only_in_the_ddl(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.connect(ConnectionId(3), cx);
        let _ = window;
    });
    settle(cx);
    workspace.update_in(cx, |workspace, window, cx| {
        let notes = table("main", "notes");
        workspace.open_table_on(ConnectionId(3), notes, DetailView::Keys, window, cx);
    });
    settle(cx);
    assert!(has("detail-limit", cx));
    assert_eq!(list(&workspace, 0, cx)[0][1], "not reported");
}

mod ddl;

mod layout;
mod said;

#[cfg(not(feature = "table-grid"))]
#[gpui::test]
fn a_long_list_keeps_its_scrollbar_beside_the_rows(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    open_sleeping(&workspace, cx);
    answer(&workspace, loads(&sent)[0].0, wide_columns(1000), cx);
    super::grid_scroll::rest(cx);

    let list = cx.debug_bounds("detail-list-0").expect("the list");
    let beside = gpui::Bounds::from_corners(
        gpui::point(list.right() - gpui::px(16.), list.top()),
        list.bottom_right(),
    );

    assert!(super::grid_scroll::has_thumb(beside, cx), "{beside:?}");
}
