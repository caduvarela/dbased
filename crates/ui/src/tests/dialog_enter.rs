//! Enter and Space on every button of every dialog: Enter backs out from a Cancel, never runs
//! a write from a button that does, and does the dialog's own answer from the other buttons.

use std::time::Duration;

use dbased_commands::{ConnectionId, fake::identity::*};
use gpui::{Entity, KeyUpEvent, Keystroke};

use super::*;
use crate::{
    browse_panel::BrowsePanel,
    connection_dialog::Field,
    export_dialog,
    state::{LoginChoice, ResultOrigin, Retry},
};

mod alerts;
mod forms;

type Launched<'a> = (Entity<Workspace>, Sent, &'a mut VisualTestContext);

/// A key pressed and released: a focused button is clicked on the release.
fn key(typed: &'static str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(typed);
    // @NOTE: Enter can close the last window.
    if cx.cx.windows().is_empty() {
        return;
    }
    if let Ok(keystroke) = Keystroke::parse(typed) {
        cx.simulate_event(KeyUpEvent { keystroke });
    }
    settle(cx);
}

fn has_focus(button: &'static str, cx: &mut VisualTestContext) -> bool {
    let id = format!("Name({button:?})]");
    cx.update(|window, _| {
        gpui_base::test_support::snapshots(window)
            .iter()
            .any(|node| {
                format!("{node:?}").contains("focused: Some(true)")
                    && format!("{:?}", node.path()).ends_with(&id)
            })
    })
}

/// Reaches a button with Tab, as a user would.
fn tab_to(button: &'static str, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        if has_focus(button, cx) {
            return;
        }
        key("tab", cx);
    }
    panic!("Tab never reaches {button}");
}

/// The names of the commands `typed` sends.
fn pressed(typed: &'static str, sent: &Sent, cx: &mut VisualTestContext) -> Vec<String> {
    let from = commands(sent).len();
    key(typed, cx);
    commands(sent)
        .iter()
        .skip(from)
        .map(|command| {
            let text = format!("{command:?}");
            let end = text.find([' ', '{', '(']).unwrap_or(text.len());
            text[..end].to_string()
        })
        .collect()
}

fn on(button: &'static str, typed: &'static str, launched: Launched<'_>) -> (Vec<String>, bool) {
    let (_workspace, sent, cx) = launched;
    tab_to(button, cx);
    let names = pressed(typed, &sent, cx);
    let open = !cx.cx.windows().is_empty() && dialog_open(cx);
    (names, open)
}

fn sends(names: &[String], command: &str) -> bool {
    names.iter().any(|name| name == command)
}

/// Enter on `button` closes the only dialog and sends nothing.
fn backs_out(button: &'static str, launched: Launched<'_>) {
    let (names, open) = on(button, "enter", launched);
    assert_eq!((names, open), (Vec::new(), false), "Enter on {button}");
}

/// Enter on `button` leaves the question up and sends nothing.
fn does_nothing(button: &'static str, launched: Launched<'_>) {
    let (names, open) = on(button, "enter", launched);
    assert_eq!((names, open), (Vec::new(), true), "Enter on {button}");
}

fn answers(button: &'static str, typed: &'static str, command: &str, launched: Launched<'_>) {
    let (names, _) = on(button, typed, launched);
    assert!(sends(&names, command), "{typed} on {button}: {names:?}");
}

fn production<'a>(cx: &'a mut TestAppContext, script: &str) -> Launched<'a> {
    let (workspace, sent, cx) = launch_on(FakeCore::with_production(), cx);
    run_script(&workspace, script, cx);
    (workspace, sent, cx)
}

fn exporting<'a>(cx: &'a mut TestAppContext, sql: &str) -> Launched<'a> {
    let (workspace, sent, cx) = production(cx, "select 1");
    let result = workspace.read_with(cx, |workspace, cx| {
        let tab = workspace.state().read(cx).tabs.active()?;
        workspace.result_panel(*tab.results.first()?, cx)
    });
    let (state, sink) = result
        .expect("a result")
        .read_with(cx, |panel, _| panel.export_context());
    let origin = ResultOrigin {
        connection: ConnectionId(1),
        tab: None,
        sql: sql.to_string(),
    };
    cx.update(|window, cx| export_dialog::open(state, sink, origin, None, window, cx));
    settle(cx);
    (workspace, sent, cx)
}

/// A grid with one staged edit.
fn staged(cx: &mut TestAppContext, core: FakeCore) -> (Launched<'_>, Entity<BrowsePanel>) {
    let (workspace, sent, cx) = launch_on(core, cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    let browse = browse_ids(&workspace, cx)[0];
    let users = panel(&workspace, browse, cx);
    let table = users.read_with(cx, |panel, _| panel.table().expect("a grid").clone());
    table.update(cx, |table, cx| table.set_selected_cell(0, 1, cx));
    users.update_in(cx, |panel, window, cx| panel.focus(window, cx));
    cx.run_until_parked();
    key("f2", cx);
    cx.simulate_input("!");
    key("enter", cx);
    ((workspace, sent, cx), users)
}

fn preview(cx: &mut TestAppContext, core: FakeCore) -> Launched<'_> {
    let (launched, users) = staged(cx, core);
    let (workspace, sent, cx) = launched;
    users.update_in(cx, |panel, window, cx| panel.preview_changes(window, cx));
    settle(cx);
    (workspace, sent, cx)
}

fn leaving(cx: &mut TestAppContext) -> Launched<'_> {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, "begin;\nupdate users set id = 1", cx);
    key("ctrl-w", cx);
    (workspace, sent, cx)
}

fn implicit_commit(cx: &mut TestAppContext) -> Launched<'_> {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    active_editor(&workspace, cx).update(cx, |_, cx| {
        cx.emit(crate::editor_panel::EditorPanelEvent::ConnectionPicked(
            ConnectionId(2),
        ));
    });
    settle(cx);
    cx.dispatch_action(crate::actions::UseTransactionSmart);
    settle(cx);
    run_script(&workspace, "update t; update t; update t", cx);
    run_script(&workspace, "drop table t", cx);
    (workspace, sent, cx)
}

fn weakening(cx: &mut TestAppContext, retry: Retry) -> Launched<'_> {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.confirm_retry(ConnectionId(1), retry, window, cx);
    });
    settle(cx);
    (workspace, sent, cx)
}

fn confirmed_preview(cx: &mut TestAppContext) -> Launched<'_> {
    preview(cx, FakeCore::with_production())
}

fn plain_preview(cx: &mut TestAppContext) -> Launched<'_> {
    preview(cx, FakeCore::new())
}

/// The export dialog after its first press, asking about the statement.
fn export_asked(cx: &mut TestAppContext) -> Launched<'_> {
    let (workspace, sent, cx) = exporting(cx, "delete from users returning *");
    click("start-export", cx);
    (workspace, sent, cx)
}

#[gpui::test]
fn the_write_question_runs_only_from_space_or_a_click(cx: &mut TestAppContext) {
    for script in [
        "delete from users",
        "delete from users;\nupdate users set id = 1",
    ] {
        backs_out("write-cancel", production(&mut cx.new_app(), script));
        does_nothing("write-run", production(&mut cx.new_app(), script));
        answers(
            "write-run",
            "space",
            "Execute",
            production(&mut cx.new_app(), script),
        );
    }
}

#[gpui::test]
fn the_export_dialog_backs_out_from_cancel_and_exports_from_a_field(cx: &mut TestAppContext) {
    backs_out("close-export", exporting(&mut cx.new_app(), "select 1"));
    // @NOTE: a new dialog's focus is in it: Enter exports what only reads.
    let mut app = cx.new_app();
    let (_workspace, sent, cx2) = exporting(&mut app, "select 1");
    assert!(sends(&pressed("enter", &sent, cx2), "Export"));
    answers(
        "browse-export",
        "enter",
        "Export",
        exporting(&mut cx.new_app(), "select 1"),
    );
    let mut app = cx.new_app();
    let (_workspace, _sent, cx2) = exporting(&mut app, "select 1");
    tab_to("browse-export", cx2);
    key("space", cx2);
    assert!(cx2.did_prompt_for_new_path());
}

#[gpui::test]
fn an_export_that_writes_needs_its_button(cx: &mut TestAppContext) {
    backs_out("close-export", export_asked(&mut cx.new_app()));
    does_nothing("confirm-export", export_asked(&mut cx.new_app()));
    answers(
        "confirm-export",
        "space",
        "Export",
        export_asked(&mut cx.new_app()),
    );
}

#[gpui::test]
fn the_preview_on_a_connection_that_confirms_applies_only_from_space(cx: &mut TestAppContext) {
    backs_out("preview-close", confirmed_preview(&mut cx.new_app()));
    does_nothing("preview-apply", confirmed_preview(&mut cx.new_app()));
    answers(
        "preview-apply",
        "space",
        "ApplyChanges",
        confirmed_preview(&mut cx.new_app()),
    );
    let (names, _) = on(
        "preview-copy",
        "enter",
        confirmed_preview(&mut cx.new_app()),
    );
    assert_eq!(names, Vec::<String>::new());
}

/// A connection that does not confirm writes: the preview has no buttons of its own but
/// Copy, and Enter is its Apply.
#[gpui::test]
fn the_plain_preview_applies_with_enter_and_copies_with_space(cx: &mut TestAppContext) {
    answers(
        "preview-copy",
        "enter",
        "ApplyChanges",
        plain_preview(&mut cx.new_app()),
    );
    let mut app = cx.new_app();
    let (_workspace, sent, cx) = plain_preview(&mut app);
    tab_to("preview-copy", cx);
    assert_eq!(pressed("space", &sent, cx), Vec::<String>::new());
    assert!(cx.read_from_clipboard().is_some() && dialog_open(cx));
}

#[gpui::test]
fn leaving_a_transaction_needs_space_on_a_button(cx: &mut TestAppContext) {
    backs_out("leave-cancel", leaving(&mut cx.new_app()));
    for button in ["leave-commit", "leave-rollback"] {
        does_nothing(button, leaving(&mut cx.new_app()));
        answers(
            button,
            "space",
            "EndTransaction",
            leaving(&mut cx.new_app()),
        );
    }
}

#[gpui::test]
fn an_implicit_commit_needs_space_on_its_button(cx: &mut TestAppContext) {
    backs_out("implicit-cancel", implicit_commit(&mut cx.new_app()));
    does_nothing("implicit-run", implicit_commit(&mut cx.new_app()));
    answers(
        "implicit-run",
        "space",
        "Execute",
        implicit_commit(&mut cx.new_app()),
    );
}

#[gpui::test]
fn a_weaker_connection_is_refused_by_every_enter_but_the_one_on_its_button(
    cx: &mut TestAppContext,
) {
    for retry in [Retry::Unencrypted, Retry::Unchecked] {
        backs_out("dismiss-question", weakening(&mut cx.new_app(), retry));
        let mut app = cx.new_app();
        let (_workspace, sent, cx) = weakening(&mut app, retry);
        assert_eq!(pressed("enter", &sent, cx), Vec::<String>::new());
        assert!(!dialog_open(cx), "a new question is refused");
    }
}
