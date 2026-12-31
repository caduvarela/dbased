//! The connection form, the password prompt, the folder dialogs, the settings and the
//! export dialog.

use super::{super::connection::forget_password_of_second, *};
use crate::connection_dialog::Field;

fn connection_form(cx: &mut TestAppContext, id: Option<ConnectionId>) -> Launched<'_> {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_dialog(&workspace, id, cx);
    (workspace, sent, cx)
}

fn saved_form(cx: &mut TestAppContext) -> Launched<'_> {
    connection_form(cx, Some(ConnectionId(1)))
}

fn password_asked(cx: &mut TestAppContext) -> Launched<'_> {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    forget_password_of_second(&workspace, cx);
    workspace.update(cx, |workspace, cx| workspace.connect(ConnectionId(2), cx));
    settle(cx);
    (workspace, sent, cx)
}

fn run_action(workspace: &Entity<Workspace>, title: &str, cx: &mut VisualTestContext) {
    let spec = crate::registry::ACTIONS
        .iter()
        .find(|spec| spec.title() == title);
    let action = spec.expect("an action").action();
    let focus = workspace.read_with(cx, |workspace, cx| {
        gpui::Focusable::focus_handle(workspace, cx)
    });
    cx.update(|window, cx| focus.dispatch_action(action.as_ref(), window, cx));
    settle(cx);
}

fn new_folder(cx: &mut TestAppContext) -> Launched<'_> {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    run_action(&workspace, "New folder", cx);
    cx.simulate_input("Reports");
    settle(cx);
    (workspace, sent, cx)
}

fn moving(cx: &mut TestAppContext) -> Launched<'_> {
    let (workspace, sent, cx) = launch_on(FakeCore::with_folders(), cx);
    select(&workspace, "Local SQLite", cx);
    run_action(&workspace, "Move to folder…", cx);
    press_key("up", cx);
    (workspace, sent, cx)
}

#[gpui::test]
fn the_connection_form_backs_out_from_cancel_and_close(cx: &mut TestAppContext) {
    for id in [None, Some(ConnectionId(1))] {
        for button in ["cancel-connection", "close"] {
            backs_out(
                button,
                "SaveConnection",
                connection_form(&mut cx.new_app(), id),
            );
        }
    }
}

#[gpui::test]
fn the_connection_form_saves_from_a_field_and_from_save(cx: &mut TestAppContext) {
    let (names, _) = fresh(saved_form(&mut cx.new_app()));
    assert!(sends(&names, "SaveConnection"), "{names:?}");
    answers(
        "save-connection",
        "SaveConnection",
        saved_form(&mut cx.new_app()),
    );
}

#[gpui::test]
fn the_other_buttons_of_the_form_do_their_own_thing(cx: &mut TestAppContext) {
    let (names, open) = on("test-connection", saved_form(&mut cx.new_app()));
    assert_eq!((names, open), (vec!["TestConnection".to_string()], true));

    let mut app = cx.new_app();
    let (workspace, sent, cx) = launch_on(FakeCore::new(), &mut app);
    let dialog = open_dialog(&workspace, None, cx);
    set_text(&dialog, Field::Name, "New", cx);
    set_text(&dialog, Field::User, "ana", cx);
    let before = dialog.read_with(cx, |dialog, cx| dialog.collect(cx).save_password);
    tab_to("save-password", cx);
    assert_eq!(pressed("enter", &sent, cx), Vec::<String>::new());
    let after = dialog.read_with(cx, |dialog, cx| dialog.collect(cx).save_password);
    assert_ne!(before, after, "Enter ticks the box it is on");
    assert!(dialog_open(cx));
}

#[gpui::test]
fn the_password_prompt_answers_from_its_field_and_buttons(cx: &mut TestAppContext) {
    for button in ["cancel-password", "close"] {
        backs_out(button, "Connect", password_asked(&mut cx.new_app()));
    }
    for button in [None, Some("connect-password")] {
        let mut app = cx.new_app();
        let launched = password_asked(&mut app);
        let (names, open) = match button {
            Some(button) => on(button, launched),
            None => fresh(launched),
        };
        assert!(sends(&names, "Connect") && !open, "{button:?}: {names:?}");
    }
}

#[gpui::test]
fn the_folder_name_saves_only_from_its_field_and_save(cx: &mut TestAppContext) {
    for button in ["close-folder", "close"] {
        backs_out(button, "SaveFolder", new_folder(&mut cx.new_app()));
    }
    for button in [None, Some("save-folder")] {
        let mut app = cx.new_app();
        let launched = new_folder(&mut app);
        let (names, open) = match button {
            Some(button) => on(button, launched),
            None => fresh(launched),
        };
        assert!(
            sends(&names, "SaveFolder") && !open,
            "{button:?}: {names:?}"
        );
    }
}

#[gpui::test]
fn the_move_dialog_picks_from_its_list_and_closes_from_close(cx: &mut TestAppContext) {
    backs_out("close", "MoveConnection", moving(&mut cx.new_app()));
    let (names, open) = fresh(moving(&mut cx.new_app()));
    assert!(sends(&names, "MoveConnection") && !open, "{names:?}");
}

#[gpui::test]
fn a_button_of_the_settings_does_not_close_them(cx: &mut TestAppContext) {
    let mut app = cx.new_app();
    let (_workspace, sent, cx2) = launch_on(FakeCore::new(), &mut app);
    press_key("ctrl-,", cx2);
    tab_to("settings-limits", cx2);
    pressed("enter", &sent, cx2);
    assert!(dialog_open(cx2), "the limits page is shown");

    let mut app = cx.new_app();
    let (_workspace, sent, cx2) = launch_on(FakeCore::new(), &mut app);
    press_key("ctrl-,", cx2);
    tab_to("close", cx2);
    pressed("enter", &sent, cx2);
    assert!(!dialog_open(cx2));
}

#[gpui::test]
fn the_export_dialog_exports_only_from_a_field_or_export(cx: &mut TestAppContext) {
    for button in ["close-export", "close"] {
        backs_out(button, "Export", exporting(&mut cx.new_app(), "select 1"));
    }
    let (names, _) = fresh(exporting(&mut cx.new_app(), "select 1"));
    assert!(sends(&names, "Export"), "{names:?}");
    answers(
        "start-export",
        "Export",
        exporting(&mut cx.new_app(), "select 1"),
    );

    let mut app = cx.new_app();
    let (_workspace, sent, cx2) = exporting(&mut app, "select 1");
    tab_to("browse-export", cx2);
    assert_eq!(pressed("enter", &sent, cx2), Vec::<String>::new());
    assert!(cx2.did_prompt_for_new_path() && dialog_open(cx2));
}

/// The export dialog after its first press, asking about the statement.
fn export_asked(cx: &mut TestAppContext) -> Launched<'_> {
    let (workspace, sent, cx) = exporting(cx, "delete from users returning *");
    click("start-export", cx);
    (workspace, sent, cx)
}

#[gpui::test]
fn an_export_that_writes_is_accepted_by_no_enter(cx: &mut TestAppContext) {
    for button in ["close-export", "close"] {
        backs_out(button, "Export", export_asked(&mut cx.new_app()));
    }
    does_nothing("confirm-export", export_asked(&mut cx.new_app()));
}

/// The first press moves the focus to Cancel; releasing that Enter must not press it.
#[gpui::test]
fn the_question_of_an_export_outlives_the_enter_that_asked_it(cx: &mut TestAppContext) {
    let (_workspace, sent, cx) = exporting(cx, "delete from users returning *");
    assert_eq!(pressed("enter", &sent, cx), Vec::<String>::new());
    assert!(cx.debug_bounds("confirm-export").is_some(), "still asking");
    assert!(has_focus("close-export", cx));
}

#[gpui::test]
fn the_settings_close_with_escape_only(cx: &mut TestAppContext) {
    let (_workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    press_key("ctrl-,", cx);
    pressed("enter", &sent, cx);
    assert!(dialog_open(cx));
    press_key("escape", cx);
    assert!(!dialog_open(cx));
}

#[gpui::test]
fn the_about_box_closes_from_its_button(cx: &mut TestAppContext) {
    let mut app = cx.new_app();
    let (workspace, sent, cx) = launch_on(FakeCore::new(), &mut app);
    run_action(&workspace, crate::i18n::text("action.about"), cx);
    assert!(has_focus("ok", cx));
    pressed("enter", &sent, cx);
    assert!(!dialog_open(cx));
}
