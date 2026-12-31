//! Row totals: the estimate of a table and the exact count on request (docs/PROJECT.md 26.2).

use dbased_commands::{Command, ConnectionId, RequestId, TableName};
use gpui::TestAppContext;

use super::portions::{launch_portioned, shown};
use super::{Sent, browse_ids, click, commands, open_public, open_with_enter, run_script, settle};

fn counts(sent: &Sent) -> Vec<RequestId> {
    commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::CountRows { request, .. } => Some(request),
            _ => None,
        })
        .collect()
}

fn cancelled_counts(sent: &Sent) -> Vec<RequestId> {
    commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::CancelCount { request } => Some(request),
            _ => None,
        })
        .collect()
}

#[gpui::test]
fn a_click_on_the_rows_counts_them(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_portioned(cx);
    run_script(&workspace, "select 4312", cx);
    assert_eq!(counts(&sent), []);

    click("count-rows", cx);

    assert!(shown("result-status:1,000 of 4,312 rows", cx));
    assert_eq!(counts(&sent).len(), 1);
    click("load-more", cx);
    assert!(shown("result-status:2,000 of 4,312 rows", cx));
}

#[gpui::test]
fn a_statement_that_writes_is_not_offered_a_count(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_portioned(cx);
    run_script(&workspace, "select 3", cx);
    assert!(!shown("count-rows", cx));
}

#[gpui::test]
fn a_count_is_cancelled_by_a_second_click(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_portioned(cx);
    run_script(&workspace, "select 4312 slow", cx);
    click("count-rows", cx);
    assert!(shown("cancel-count", cx));

    click("cancel-count", cx);

    assert!(!shown("cancel-count", cx));
    assert!(shown("count-rows", cx));
    assert_eq!(cancelled_counts(&sent), counts(&sent));
}

#[gpui::test]
fn running_again_or_closing_the_tab_cancels_its_count(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_portioned(cx);
    run_script(&workspace, "select 4312 slow", cx);
    click("count-rows", cx);

    run_script(&workspace, "select 2500 slow", cx);
    assert_eq!(cancelled_counts(&sent), counts(&sent));

    click("count-rows", cx);
    cx.simulate_keystrokes("ctrl-1");
    cx.simulate_keystrokes("ctrl-w");
    settle(cx);
    // @NOTE: closing a tab with text asks first.
    if super::dialog_open(cx) {
        cx.simulate_keystrokes("enter");
        settle(cx);
    }
    assert_eq!(cancelled_counts(&sent), counts(&sent));
    assert_eq!(counts(&sent).len(), 2);
}

#[gpui::test]
fn a_table_shows_an_estimate_and_counts_on_request(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_portioned(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    settle(cx);
    assert!(shown("browse-total:Total: about 500", cx));
    assert_eq!(counts(&sent), []);

    click("count-table", cx);

    assert!(shown("browse-total:Total: 500", cx));
    assert_eq!(browse_ids(&workspace, cx).len(), 1);
}

#[gpui::test]
fn applying_changes_drops_the_count_of_a_table(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_portioned(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    settle(cx);
    click("count-table", cx);
    cx.simulate_keystrokes("ctrl-2");
    cx.simulate_keystrokes("right");
    cx.simulate_keystrokes("f2");
    settle(cx);
    cx.simulate_input("!");
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("ctrl-s");
    settle(cx);

    assert!(shown("browse-total:Total: about 500", cx));
}

#[gpui::test]
fn the_count_of_a_table_is_cancelled_when_its_tab_closes(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_portioned(cx);
    open_public(&workspace, cx);
    let table = TableName {
        schema: "public".to_string(),
        name: "sleep".to_string(),
    };
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.open_table(ConnectionId(1), table, window, cx);
    });
    settle(cx);
    click("count-table", cx);
    assert!(shown("cancel-count-table", cx));

    cx.simulate_keystrokes("ctrl-w");
    settle(cx);

    assert_eq!(counts(&sent).len(), 1);
    assert_eq!(cancelled_counts(&sent), counts(&sent));
}
