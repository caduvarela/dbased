//! The alerts that ask before losing something.

use super::*;

/// An alert that asks before losing something.
fn alert<'a>(cx: &'a mut TestAppContext, which: &str) -> Launched<'a> {
    match which {
        "delete connection" => {
            let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
            workspace.update_in(cx, |workspace, window, cx| {
                workspace.confirm_delete(ConnectionId(1), window, cx);
            });
            settle(cx);
            (workspace, sent, cx)
        }
        "close table" => {
            let ((workspace, sent, cx), _) = staged(cx, FakeCore::new());
            key("ctrl-w", cx);
            (workspace, sent, cx)
        }
        "quit" => {
            let ((workspace, sent, cx), _) = staged(cx, FakeCore::new());
            cx.simulate_close();
            settle(cx);
            (workspace, sent, cx)
        }
        _ => {
            let (workspace, sent, cx) = launch_on(FakeCore::with_history(), cx);
            // @NOTE: session saving starts off here, and turning it off asks only when there
            // is text to lose.
            if which == "session off" {
                key("ctrl-,", cx);
                click("settings-restore-session", cx);
                key("escape", cx);
            }
            cx.simulate_input("select 8");
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
            key("ctrl-,", cx);
            click(
                match which {
                    "history off" => "settings-keep-history",
                    "clear history" => "settings-clear-history",
                    _ => "settings-restore-session",
                },
                cx,
            );
            (workspace, sent, cx)
        }
    }
}

const ALERTS: [(&str, &str); 6] = [
    ("delete connection", "DeleteConnection"),
    ("close table", "CloseBrowse"),
    ("quit", ""),
    ("history off", "SetHistoryKeeping"),
    ("clear history", "ClearHistory"),
    ("session off", "SetSessionSaving"),
];

#[gpui::test]
fn enter_on_the_cancel_of_an_alert_cancels(cx: &mut TestAppContext) {
    for (which, command) in ALERTS {
        let mut app = cx.new_app();
        let (_workspace, sent, cx) = alert(&mut app, which);
        tab_to("cancel", cx);
        let names = pressed("enter", &sent, cx);
        assert!(!cx.cx.windows().is_empty(), "{which}: the window is open");
        assert!(!sends(&names, command), "{which}: {names:?}");
    }
}

#[gpui::test]
fn a_new_alert_holds_the_focus_and_enter_confirms_as_does_its_button(cx: &mut TestAppContext) {
    for (which, command) in ALERTS {
        for button in [None, Some("ok")] {
            let mut app = cx.new_app();
            let (_workspace, sent, cx) = alert(&mut app, which);
            match button {
                Some(button) => tab_to(button, cx),
                None => {
                    assert!(!has_focus("cancel", cx) && !has_focus("ok", cx), "{which}");
                }
            }
            let names = pressed("enter", &sent, cx);
            if command.is_empty() {
                assert!(cx.cx.windows().is_empty(), "{which}: the window closed");
            } else {
                assert!(sends(&names, command), "{which}: {names:?}");
            }
        }
    }
}

#[gpui::test]
fn the_all_columns_alert_answers_from_the_focused_button(cx: &mut TestAppContext) {
    for (button, turned_on) in [("cancel", false), ("ok", true)] {
        let mut app = cx.new_app();
        let (workspace, _sent, cx) = launch_on(FakeCore::new(), &mut app);
        let tree = workspace.read_with(cx, |workspace, cx| {
            workspace.explorer().read(cx).tree().clone()
        });
        tree.update_in(cx, |tree, window, cx| {
            tree.set_selected_index(Some(0), cx);
            tree.focus(window, cx);
        });
        key("right", cx);
        workspace.update_in(cx, |workspace, window, cx| {
            let table = dbased_commands::TableName {
                schema: "sales".to_string(),
                name: "invoices".to_string(),
            };
            workspace.open_table(ConnectionId(1), table, window, cx);
        });
        settle(cx);
        click("browse-all-columns", cx);
        tab_to(button, cx);
        key("enter", cx);
        assert!(!dialog_open(cx), "{button}");
        let offered = cx.debug_bounds("browse-all-columns").is_some();
        assert_eq!(offered, !turned_on, "{button}");
    }
}
