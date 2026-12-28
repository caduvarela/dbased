//! Enter in every dialog: on a focused button it does what that button does, and it never
//! runs a dangerous action from anywhere but that action's own button.

use std::time::Duration;

use dbased_commands::ConnectionId;
use gpui::Entity;

use super::*;
use crate::{browse_panel::BrowsePanel, export_dialog, state::ResultOrigin};

mod alerts;
mod forms;
mod questions;
mod stacked;

type Launched<'a> = (Entity<Workspace>, Sent, &'a mut VisualTestContext);

fn has_focus(button: &str, cx: &mut VisualTestContext) -> bool {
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
fn tab_to(button: &str, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        if has_focus(button, cx) {
            return;
        }
        press_key("tab", cx);
    }
    panic!("Tab never reaches {button}");
}

/// The names of the commands `typed` sends.
fn pressed(typed: &'static str, sent: &Sent, cx: &mut VisualTestContext) -> Vec<String> {
    let from = commands(sent).len();
    press_key(typed, cx);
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

fn open_still(cx: &mut VisualTestContext) -> bool {
    !cx.cx.windows().is_empty() && dialog_open(cx)
}

/// Enter on `button`: what it sent, and whether a dialog is still up.
fn on(button: &str, launched: Launched<'_>) -> (Vec<String>, bool) {
    let (_workspace, sent, cx) = launched;
    tab_to(button, cx);
    let names = pressed("enter", &sent, cx);
    let open = open_still(cx);
    (names, open)
}

/// Enter with the focus where the dialog put it.
fn fresh(launched: Launched<'_>) -> (Vec<String>, bool) {
    let (_workspace, sent, cx) = launched;
    let names = pressed("enter", &sent, cx);
    let open = open_still(cx);
    (names, open)
}

fn sends(names: &[String], command: &str) -> bool {
    names.iter().any(|name| name == command)
}

/// Enter on `button` closes the only dialog without sending `refused`.
fn backs_out(button: &str, refused: &str, launched: Launched<'_>) {
    let (names, open) = on(button, launched);
    assert!(
        !sends(&names, refused) && !open,
        "Enter on {button}: {names:?}, open {open}"
    );
}

/// Enter on `button` leaves the question up and sends nothing.
fn does_nothing(button: &str, launched: Launched<'_>) {
    let (names, open) = on(button, launched);
    assert_eq!((names, open), (Vec::new(), true), "Enter on {button}");
}

fn answers(button: &str, command: &str, launched: Launched<'_>) {
    let (names, _) = on(button, launched);
    assert!(sends(&names, command), "Enter on {button}: {names:?}");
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
    press_key("f2", cx);
    cx.simulate_input("!");
    press_key("enter", cx);
    ((workspace, sent, cx), users)
}

fn exporting<'a>(cx: &'a mut TestAppContext, sql: &str) -> Launched<'a> {
    let (workspace, sent, cx) = launch_on(FakeCore::with_production(), cx);
    run_script(&workspace, "select 1", cx);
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
        values: Default::default(),
    };
    cx.update(|window, cx| export_dialog::open(state, sink, origin, None, window, cx));
    cx.executor().advance_clock(Duration::from_secs(1));
    settle(cx);
    (workspace, sent, cx)
}
