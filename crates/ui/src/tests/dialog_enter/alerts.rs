//! The alerts that ask before losing something or weakening a connection.

use super::*;

const ALERTS: [(&str, &str); 7] = [
    ("delete connection", "DeleteConnection"),
    ("close table", "CloseBrowse"),
    ("quit", ""),
    ("history off", "SetHistoryKeeping"),
    ("clear history", "ClearHistory"),
    ("session off", "SetSessionSaving"),
    ("unencrypted", "TestConnection"),
];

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
            press_key("ctrl-w", cx);
            (workspace, sent, cx)
        }
        "quit" => {
            let ((workspace, sent, cx), _) = staged(cx, FakeCore::new());
            cx.simulate_close();
            settle(cx);
            (workspace, sent, cx)
        }
        "unencrypted" => {
            let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
            let dialog = open_dialog(&workspace, Some(ConnectionId(1)), cx);
            dialog.update_in(cx, |dialog, window, cx| {
                dialog.confirm_unencrypted(window, cx);
            });
            settle(cx);
            (workspace, sent, cx)
        }
        _ => {
            let (workspace, sent, cx) = launch_on(FakeCore::with_history(), cx);
            // @NOTE: session saving starts off here, and turning it off asks only when there
            // is text to lose.
            if which == "session off" {
                press_key("ctrl-,", cx);
                click("settings-restore-session", cx);
                press_key("escape", cx);
            }
            cx.simulate_input("select 8");
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
            press_key("ctrl-,", cx);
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

/// How many dialogs are under the alert, and stay when it goes.
fn under(which: &str) -> bool {
    !matches!(which, "delete connection" | "close table" | "quit")
}

#[gpui::test]
fn enter_on_the_cancel_of_an_alert_cancels(cx: &mut TestAppContext) {
    for (which, command) in ALERTS {
        let mut app = cx.new_app();
        let (names, open) = on("cancel", alert(&mut app, which));
        assert!(!sends(&names, command), "{which}: {names:?}");
        assert_eq!(open, under(which), "{which}");
    }
}

#[gpui::test]
fn a_new_alert_is_on_cancel(cx: &mut TestAppContext) {
    for (which, command) in ALERTS {
        let mut app = cx.new_app();
        let (_workspace, sent, cx) = alert(&mut app, which);
        assert!(has_focus("cancel", cx), "{which}");
        let names = pressed("enter", &sent, cx);
        assert!(!sends(&names, command), "{which}: {names:?}");
        assert_eq!(open_still(cx), under(which), "{which}");
    }
}

#[gpui::test]
fn enter_on_the_button_of_an_alert_confirms(cx: &mut TestAppContext) {
    for (which, command) in ALERTS {
        let mut app = cx.new_app();
        let (_workspace, sent, cx) = alert(&mut app, which);
        tab_to("ok", cx);
        let names = pressed("enter", &sent, cx);
        if command.is_empty() {
            assert!(cx.cx.windows().is_empty(), "{which}: the window closed");
        } else {
            assert!(sends(&names, command), "{which}: {names:?}");
        }
    }
}

/// The key that uses every column: it weakens how an edit finds its row.
#[gpui::test]
fn the_all_columns_alert_answers_only_from_its_buttons(cx: &mut TestAppContext) {
    for (button, turned_on) in [(Some("cancel"), false), (None, false), (Some("ok"), true)] {
        let mut app = cx.new_app();
        let (workspace, _sent, cx) = launch_on(FakeCore::new(), &mut app);
        let tree = workspace.read_with(cx, |workspace, cx| {
            workspace.explorer().read(cx).tree().clone()
        });
        tree.update_in(cx, |tree, window, cx| {
            tree.set_selected_index(Some(0), cx);
            tree.focus(window, cx);
        });
        press_key("right", cx);
        workspace.update_in(cx, |workspace, window, cx| {
            let table = dbased_commands::TableName {
                schema: "sales".to_string(),
                name: "invoices".to_string(),
            };
            workspace.open_table(ConnectionId(1), table, window, cx);
        });
        settle(cx);
        click("browse-all-columns", cx);
        if let Some(button) = button {
            tab_to(button, cx);
        }
        press_key("enter", cx);
        assert!(!dialog_open(cx), "{button:?}");
        let offered = cx.debug_bounds("browse-all-columns").is_some();
        assert_eq!(offered, !turned_on, "{button:?}");
    }
}
