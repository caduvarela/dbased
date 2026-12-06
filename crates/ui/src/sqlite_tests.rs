//! Interaction tests for SQLite connections (docs/PROJECT.md 12.13 step 6, 7.1 layer 2) over
//! `FakeCore`, which never touches a file.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use dbased_commands::{ConnectionId, ConnectionState, DatabaseKind, Endpoint, Event, FileEndpoint};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};
use gpui_component::WindowExt as _;

use crate::{
    connection_dialog::{ConnectionDialog, Field},
    state::CreateFileStatus,
    tests::launch,
    workspace::Workspace,
};

const FAKE_SQLITE: ConnectionId = ConnectionId(3);
const SERVER_FIELDS: [&str; 6] = [
    "field-Host",
    "field-Port",
    "field-Database",
    "field-User",
    "field-Password",
    "field-TLS",
];

fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
}

fn open_dialog(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Entity<ConnectionDialog> {
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.open_connection_dialog(None, window, cx);
    });
    settle(cx);
    workspace
        .read_with(cx, |workspace, _| workspace.connection_dialog())
        .expect("the dialog is open")
}

fn open_sqlite_dialog(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Entity<ConnectionDialog> {
    let dialog = open_dialog(workspace, cx);
    dialog.update_in(cx, |dialog, window, cx| {
        dialog.set_kind(DatabaseKind::Sqlite, window, cx);
    });
    set_text(&dialog, Field::Name, "Shop", cx);
    dialog
}

fn set_text(
    dialog: &Entity<ConnectionDialog>,
    field: Field,
    text: &str,
    cx: &mut VisualTestContext,
) {
    let input = dialog.read_with(cx, |dialog, _| dialog.input(field).clone());
    input.update_in(cx, |input, window, cx| input.set_value(text, window, cx));
    dialog.update(cx, |_, cx| cx.notify());
    settle(cx);
}

fn path_of(dialog: &Entity<ConnectionDialog>, cx: &mut VisualTestContext) -> String {
    dialog.read_with(cx, |dialog, cx| dialog.collect(cx).path)
}

fn click(selector: &'static str, cx: &mut VisualTestContext) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    settle(cx);
}

fn dialog_open(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| window.has_active_dialog(cx))
}

fn labels(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).visible_labels(cx)
    })
}

#[gpui::test]
fn switching_the_driver_to_sqlite_hides_the_server_fields(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_dialog(&workspace, cx);
    for selector in SERVER_FIELDS {
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
    }
    assert!(cx.debug_bounds("field-Path").is_none());

    dialog.update_in(cx, |dialog, window, cx| {
        dialog.set_kind(DatabaseKind::Sqlite, window, cx);
    });
    settle(cx);

    for selector in SERVER_FIELDS {
        assert!(cx.debug_bounds(selector).is_none(), "{selector}");
    }
    for selector in ["field-Path", "browse-database", "create-database"] {
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
    }
}

#[gpui::test]
fn an_invalid_path_is_reported_under_the_field_and_sends_nothing(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_sqlite_dialog(&workspace, cx);
    dialog.update_in(cx, |dialog, window, cx| dialog.submit(window, cx));
    settle(cx);
    let shown = |dialog: &Entity<ConnectionDialog>, cx: &mut VisualTestContext| {
        dialog.read_with(cx, |dialog, cx| dialog.path_message(cx))
    };
    assert_eq!(shown(&dialog, cx), Some("Path is required"));

    set_text(&dialog, Field::Path, "shop.sqlite", cx);
    assert_eq!(shown(&dialog, cx), Some("Path must be absolute"));
    set_text(&dialog, Field::Path, "/data/shop.sqlite", cx);
    assert_eq!(shown(&dialog, cx), None);

    assert!(dialog_open(cx));
    let count = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).connections.items().len()
    });
    assert_eq!(count, 3);
}

#[gpui::test]
fn saving_sends_a_file_endpoint_and_the_explorer_marks_it_read_only(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_sqlite_dialog(&workspace, cx);
    set_text(&dialog, Field::Path, "/data/shop.sqlite", cx);
    dialog.update(cx, |dialog, cx| dialog.set_read_only(true, cx));
    dialog.update_in(cx, |dialog, window, cx| dialog.submit(window, cx));
    settle(cx);

    assert!(!dialog_open(cx));
    let saved = workspace.read_with(cx, |workspace, cx| {
        workspace
            .state()
            .read(cx)
            .connections
            .get(ConnectionId(4))
            .cloned()
    });
    let saved = saved.expect("the new connection");
    assert_eq!(
        saved.settings.endpoint,
        Endpoint::File(FileEndpoint {
            path: "/data/shop.sqlite".into(),
            read_only: true,
        })
    );
    assert!(!saved.password_saved);
    let (new, fake) = workspace.read_with(cx, |workspace, cx| {
        let explorer = workspace.explorer().read(cx);
        let owned = |label: &str| {
            explorer
                .annotations(label, cx)
                .map(|(detail, badge)| (detail, badge.map(str::to_string)))
        };
        (owned("Shop"), owned("Local SQLite"))
    });
    assert_eq!(
        new,
        Some((
            Some("SQLite · shop.sqlite".to_string()),
            Some("read-only".to_string())
        ))
    );
    assert_eq!(
        fake,
        Some((Some("SQLite · local.sqlite".to_string()), None))
    );
}

#[gpui::test]
fn connecting_to_sqlite_never_opens_the_password_prompt(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    workspace.update(cx, |workspace, cx| workspace.connect(FAKE_SQLITE, cx));
    settle(cx);

    assert!(!dialog_open(cx));
    let (prompting, state) = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        (
            state.flow.password_prompt.is_some(),
            state.connections.state_of(Some(FAKE_SQLITE)),
        )
    });
    assert!(!prompting);
    assert_eq!(state, Some(ConnectionState::Connected));
}

#[gpui::test]
fn expanding_a_sqlite_connection_opens_main(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let tree = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).tree().clone()
    });
    tree.update_in(cx, |tree, window, cx| {
        tree.set_selected_index(Some(2), cx);
        tree.focus(window, cx);
    });
    cx.simulate_keystrokes("right");
    settle(cx);

    let labels = labels(&workspace, cx);
    let main = labels
        .iter()
        .position(|label| label == "main")
        .expect("the main schema");
    assert!(
        labels
            .iter()
            .skip(main + 1)
            .any(|label| label == "Functions"),
        "main shows its content: {labels:?}"
    );
}

#[gpui::test]
fn browse_fills_the_path_from_the_open_prompt(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_sqlite_dialog(&workspace, cx);
    click("browse-database", cx);
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec!["/data/picked.sqlite".into()]));
    settle(cx);
    assert_eq!(path_of(&dialog, cx), "/data/picked.sqlite");
}

#[gpui::test]
fn create_new_file_asks_the_core_and_uses_the_new_path(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_sqlite_dialog(&workspace, cx);
    set_text(&dialog, Field::Path, "/data/old.sqlite", cx);
    click("create-database", cx);
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|directory| Some(directory.join("fresh.sqlite")));
    settle(cx);
    assert_eq!(path_of(&dialog, cx), "/data/fresh.sqlite");
    assert!(
        dialog_open(cx),
        "creating a file does not save the connection"
    );
}

#[gpui::test]
fn a_file_that_cannot_be_created_keeps_the_path_and_says_why(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_sqlite_dialog(&workspace, cx);
    click("create-database", cx);
    // The fake's own database already exists.
    cx.simulate_new_path_selection(|_| Some("/dbased-fake/local.sqlite".into()));
    settle(cx);
    assert_eq!(path_of(&dialog, cx), "");
    let status = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).flow.create_file.clone()
    });
    assert!(
        matches!(&status, CreateFileStatus::Failed(message) if message.contains("untouched")),
        "{status:?}"
    );
}

#[gpui::test]
fn a_rolled_back_transaction_is_announced_in_the_result_tab(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = workspace
        .read_with(cx, |workspace, cx| workspace.active_editor(cx))
        .expect("an editor");
    editor.update_in(cx, |editor, window, cx| {
        editor.set_text("select 3", window, cx);
        editor.focus(window, cx);
    });
    cx.simulate_keystrokes("ctrl-shift-enter");
    settle(cx);
    assert!(cx.debug_bounds("rolled-back-notice").is_none());

    let state = workspace.read_with(cx, |workspace, _| workspace.state().clone());
    state.update(cx, |state, cx| {
        let result = *state
            .tabs
            .active()
            .and_then(|tab| tab.results.first())
            .expect("a result");
        let mut outcome = state
            .result(result)
            .and_then(|model| model.outcome.clone())
            .expect("a finished result");
        outcome.transaction_rolled_back = true;
        state.apply(Event::ResultFinished { result, outcome });
        let notice = state.rollback_notice(result).expect("a notice");
        assert!(notice.contains("rolled back the open transaction"));
        cx.notify();
    });
    settle(cx);

    assert!(cx.debug_bounds("rolled-back-notice").is_some());
}
