//! The connection form and the dialogs it opens, and the folder name.

use super::*;

/// The connection dialog after a test through an SSH server, with what it asked.
fn through_ssh<'a>(cx: &'a mut TestAppContext, host: &str) -> Launched<'a> {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    let dialog = super::ssh::tunnelled(&workspace, host, cx);
    super::ssh::test(&dialog, cx);
    (workspace, sent, cx)
}

fn connection_form(cx: &mut TestAppContext, id: Option<ConnectionId>) -> Launched<'_> {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_dialog(&workspace, id, cx);
    (workspace, sent, cx)
}

fn password_asked(cx: &mut TestAppContext) -> Launched<'_> {
    through_ssh(cx, SSH_SECRET_HOST)
}

fn saved_form(cx: &mut TestAppContext) -> Launched<'_> {
    connection_form(cx, Some(ConnectionId(1)))
}

/// The SSH tab of a form that signs in with a key file.
fn key_login(cx: &mut TestAppContext) -> Launched<'_> {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    let dialog = super::ssh::tunnelled(&workspace, "bastion", cx);
    set_text(&dialog, Field::SshUser, "ana", cx);
    dialog.update(cx, |dialog, cx| {
        dialog.set_ssh_login(LoginChoice::KeyFile, cx);
    });
    set_text(&dialog, Field::KeyFile, "~/.ssh/work", cx);
    click("tab-ssh", cx);
    (workspace, sent, cx)
}

/// The question over the connection dialog is gone and nothing was trusted or forgotten.
fn refused(names: Vec<String>, cx: &mut VisualTestContext) {
    assert!(
        !sends(&names, "TrustHostKey") && !sends(&names, "ForgetHostKey"),
        "{names:?}"
    );
    assert!(cx.debug_bounds("accept-question").is_none());
    assert!(dialog_open(cx), "the connection dialog stays");
}

#[gpui::test]
fn a_host_key_is_trusted_only_from_its_button(cx: &mut TestAppContext) {
    for button in [None, Some("dismiss-question")] {
        let mut app = cx.new_app();
        let (_workspace, sent, cx) = through_ssh(&mut app, SSH_UNKNOWN_KEY_HOST);
        if let Some(button) = button {
            tab_to(button, cx);
        }
        let names = pressed("enter", &sent, cx);
        refused(names, cx);
    }
    // @NOTE: reaching the button with Tab and pressing Enter is an explicit yes.
    for typed in ["enter", "space"] {
        let mut app = cx.new_app();
        let asked = through_ssh(&mut app, SSH_UNKNOWN_KEY_HOST);
        answers("accept-question", typed, "TrustHostKey", asked);
    }
}

#[gpui::test]
fn a_saved_key_is_forgotten_only_after_both_buttons(cx: &mut TestAppContext) {
    for typed in ["enter", "space"] {
        let mut app = cx.new_app();
        let (_workspace, sent, cx) = through_ssh(&mut app, SSH_CHANGED_KEY_HOST);
        tab_to("accept-question", cx);
        assert_eq!(pressed(typed, &sent, cx), Vec::<String>::new(), "{typed}");
        tab_to("accept-question", cx);
        assert!(
            sends(&pressed(typed, &sent, cx), "ForgetHostKey"),
            "{typed}"
        );
    }
}

#[gpui::test]
fn a_key_the_system_holds_offers_a_command_to_copy(cx: &mut TestAppContext) {
    let mut app = cx.new_app();
    let (_workspace, sent, cx) = through_ssh(&mut app, SSH_CHANGED_SYSTEM_KEY_HOST);
    tab_to("copy-command", cx);
    assert_eq!(pressed("space", &sent, cx), Vec::<String>::new());
    assert!(cx.read_from_clipboard().is_some());
    let names = pressed("enter", &sent, cx);
    refused(names, cx);
}

#[gpui::test]
fn the_password_question_backs_out_from_cancel_and_answers_from_its_field(cx: &mut TestAppContext) {
    let (names, open) = on(
        "cancel-password",
        "enter",
        password_asked(&mut cx.new_app()),
    );
    assert!(!sends(&names, "TestConnection") && open, "{names:?}");
    let mut app = cx.new_app();
    let (_workspace, sent, cx2) = password_asked(&mut app);
    assert!(sends(&pressed("enter", &sent, cx2), "TestConnection"));
    answers(
        "connect-password",
        "enter",
        "TestConnection",
        password_asked(&mut cx.new_app()),
    );
}

#[gpui::test]
fn the_folder_name_backs_out_from_cancel_and_saves_from_its_field(cx: &mut TestAppContext) {
    for (button, saves) in [(Some("close-folder"), false), (None, true)] {
        let mut app = cx.new_app();
        let (workspace, sent, cx) = launch_on(FakeCore::new(), &mut app);
        run_action(&workspace, "New folder", cx);
        cx.simulate_input("Reports");
        settle(cx);
        if let Some(button) = button {
            tab_to(button, cx);
        }
        let names = pressed("enter", &sent, cx);
        assert_eq!(!names.is_empty(), saves, "{names:?}");
        assert!(!dialog_open(cx));
    }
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

#[gpui::test]
fn the_connection_form_backs_out_from_cancel_and_saves_from_a_field(cx: &mut TestAppContext) {
    for id in [None, Some(ConnectionId(1))] {
        backs_out("cancel-connection", connection_form(&mut cx.new_app(), id));
    }
    let mut app = cx.new_app();
    let (_workspace, sent, cx2) = saved_form(&mut app);
    assert!(sends(&pressed("enter", &sent, cx2), "SaveConnection"));
    answers(
        "save-connection",
        "enter",
        "SaveConnection",
        saved_form(&mut cx.new_app()),
    );
}

#[gpui::test]
fn the_picking_buttons_of_the_form_open_with_space_and_enter_saves(cx: &mut TestAppContext) {
    let mut app = cx.new_app();
    let (_workspace, _sent, cx2) = key_login(&mut app);
    tab_to("browse-key-file", cx2);
    key("space", cx2);
    assert!(cx2.did_prompt_for_paths());
    answers(
        "browse-key-file",
        "enter",
        "SaveConnection",
        key_login(&mut cx.new_app()),
    );
}
