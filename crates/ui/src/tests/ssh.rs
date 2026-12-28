//! SSH tunnels in the UI (docs/PROJECT.md 28.3 to 28.7): the tab, the secrets, the server's
//! key, and that what the user wanted carries on after each answer.

use dbased_commands::{
    Command, ConnectionId, ConnectionState, Endpoint, PasswordSource, PasswordUpdate, SshLogin,
    fake::{
        FakeCore,
        identity::{
            SSH_CHANGED_KEY_HOST, SSH_CHANGED_SYSTEM_KEY_HOST, SSH_REVOKED_KEY_HOST,
            SSH_SECRET_HOST, SSH_STRICT_KEY_HOST, SSH_UNKNOWN_KEY_HOST,
        },
    },
};
use gpui::{Entity, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};

use super::{
    Sent, click, commands, connection_state, dialog_open, labels, launch, launch_on, open_dialog,
    set_text, settle,
};
use crate::{
    connection_dialog::{ConnectionDialog, DialogTab, Field},
    state::{LoginChoice, TestStatus},
    workspace::Workspace,
};

/// The id the fake gives the first connection saved.
const SAVED: ConnectionId = ConnectionId(4);

/// A focused button is clicked when the key comes back up.
fn press_enter(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("enter");
    if let Ok(keystroke) = Keystroke::parse("enter") {
        cx.simulate_event(KeyUpEvent { keystroke });
    }
    settle(cx);
}

pub(super) fn filled(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Entity<ConnectionDialog> {
    let dialog = open_dialog(workspace, None, cx);
    set_text(&dialog, Field::Name, "Reports", cx);
    set_text(&dialog, Field::User, "reader", cx);
    set_text(&dialog, Field::Password, "s3cret", cx);
    dialog
}

pub(super) fn tunnelled(
    workspace: &Entity<Workspace>,
    server: &str,
    cx: &mut VisualTestContext,
) -> Entity<ConnectionDialog> {
    let dialog = filled(workspace, cx);
    dialog.update(cx, |dialog, cx| dialog.set_ssh_enabled(true, cx));
    set_text(&dialog, Field::SshHost, server, cx);
    dialog
}

fn save(dialog: &Entity<ConnectionDialog>, cx: &mut VisualTestContext) {
    dialog.update_in(cx, |dialog, window, cx| dialog.submit(window, cx));
    settle(cx);
}

pub(super) fn test(dialog: &Entity<ConnectionDialog>, cx: &mut VisualTestContext) {
    dialog.update_in(cx, |dialog, window, cx| dialog.test(window, cx));
    settle(cx);
}

/// Saves a connection through `server` and connects it.
fn connect_through(workspace: &Entity<Workspace>, server: &str, cx: &mut VisualTestContext) {
    let dialog = tunnelled(workspace, server, cx);
    save(&dialog, cx);
    workspace.update(cx, |workspace, cx| workspace.connect(SAVED, cx));
    settle(cx);
}

pub(super) fn status(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> TestStatus {
    workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).flow.test.clone()
    })
}

fn is_connected(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    connection_state(workspace, SAVED.0, cx) == Some(ConnectionState::Connected)
}

fn count(sent: &Sent, matches: impl Fn(&Command) -> bool) -> usize {
    commands(sent)
        .iter()
        .filter(|command| matches(command))
        .count()
}

fn trusted(sent: &Sent) -> usize {
    count(sent, |command| {
        matches!(command, Command::TrustHostKey { .. })
    })
}

fn forgotten(sent: &Sent) -> usize {
    count(sent, |command| {
        matches!(command, Command::ForgetHostKey { .. })
    })
}

fn offers_to_accept(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("accept-question").is_some()
}

#[gpui::test]
fn a_connection_without_ssh_is_as_before_and_a_file_has_no_tab(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    let dialog = filled(&workspace, cx);
    assert!(cx.debug_bounds("field-Host").is_some());
    assert!(cx.debug_bounds("field-SSH server").is_none());
    assert!(cx.debug_bounds("tab-ssh").is_some());

    save(&dialog, cx);

    let direct = commands(&sent).into_iter().any(|command| {
        matches!(
            command,
            Command::SaveConnection { settings, ssh_secret: PasswordUpdate::Keep, .. }
                if matches!(&settings.endpoint, Endpoint::Server(server) if server.ssh.is_none())
        )
    });
    assert!(direct);

    let dialog = open_dialog(&workspace, None, cx);
    dialog.update_in(cx, |dialog, window, cx| {
        dialog.set_kind(dbased_commands::DatabaseKind::Sqlite, window, cx);
    });
    settle(cx);
    assert!(cx.debug_bounds("tab-ssh").is_none());
}

#[gpui::test]
fn the_tunnel_and_its_password_are_saved_and_forgotten(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    let dialog = tunnelled(&workspace, "bastion", cx);
    set_text(&dialog, Field::SshPort, "2222", cx);
    dialog.update(cx, |dialog, cx| {
        dialog.set_ssh_login(LoginChoice::Password, cx);
    });
    set_text(&dialog, Field::SshPassword, "hunter2", cx);
    save(&dialog, cx);

    let saved = commands(&sent)
        .into_iter()
        .find_map(|command| match command {
            Command::SaveConnection {
                settings,
                ssh_secret,
                ..
            } => Some((settings, ssh_secret)),
            _ => None,
        });
    let (settings, secret) = saved.expect("a save");
    let Endpoint::Server(server) = settings.endpoint else {
        panic!("a server");
    };
    let tunnel = server.ssh.expect("a tunnel");
    assert_eq!((tunnel.host.as_str(), tunnel.port), ("bastion", Some(2222)));
    assert_eq!((tunnel.user, tunnel.login), (None, SshLogin::Password));
    assert!(matches!(secret, PasswordUpdate::Save(_)));

    let dialog = open_dialog(&workspace, Some(SAVED), cx);
    let form = dialog.read_with(cx, |dialog, cx| dialog.collect(cx));
    assert!(matches!(form.ssh_secret_source(), PasswordSource::Saved));
    assert!(matches!(form.ssh_secret_update(), PasswordUpdate::Keep));
    dialog.update(cx, |dialog, cx| dialog.set_save_ssh_secret(false, cx));
    let form = dialog.read_with(cx, |dialog, cx| dialog.collect(cx));
    assert!(matches!(form.ssh_secret_source(), PasswordSource::None));
    assert!(matches!(form.ssh_secret_update(), PasswordUpdate::Forget));
}

#[gpui::test]
fn an_error_on_the_hidden_ssh_tab_brings_it_forward(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = tunnelled(&workspace, "", cx);

    save(&dialog, cx);

    assert_eq!(
        dialog.read_with(cx, |dialog, _| dialog.tab()),
        DialogTab::Ssh
    );
    assert!(dialog_open(cx));
}

#[gpui::test]
fn no_login_moves_the_buttons(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = tunnelled(&workspace, "bastion", cx);
    click("tab-ssh", cx);
    let mut places = Vec::new();
    for login in [
        LoginChoice::MyKeys,
        LoginChoice::KeyFile,
        LoginChoice::Password,
    ] {
        dialog.update(cx, |dialog, cx| dialog.set_ssh_login(login, cx));
        settle(cx);
        places.push(cx.debug_bounds("save-connection").expect("save").origin);
    }
    dialog.update(cx, |dialog, cx| dialog.set_ssh_enabled(false, cx));
    settle(cx);
    places.push(cx.debug_bounds("save-connection").expect("save").origin);
    assert!(
        places.windows(2).all(|pair| pair[0] == pair[1]),
        "{places:?}"
    );
}

#[gpui::test]
fn a_new_key_is_asked_about_and_enter_does_not_accept_it(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    connect_through(&workspace, SSH_UNKNOWN_KEY_HOST, cx);
    assert!(cx.debug_bounds("host-key").is_some());

    press_enter(cx);

    assert!(
        !dialog_open(cx),
        "Cancel had the focus, and Enter pressed it"
    );
    assert_eq!(trusted(&sent), 0);
    assert!(!is_connected(&workspace, cx));
}

#[gpui::test]
fn trusting_the_key_connects_with_what_was_typed(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    let dialog = tunnelled(&workspace, SSH_UNKNOWN_KEY_HOST, cx);
    dialog.update(cx, |dialog, cx| dialog.set_save_password(false, cx));
    save(&dialog, cx);
    workspace.update(cx, |workspace, cx| workspace.connect(SAVED, cx));
    settle(cx);
    let prompt = workspace
        .read_with(cx, |workspace, _| workspace.password_dialog())
        .expect("the database password is asked first");
    let input = prompt.read_with(cx, |prompt, _| prompt.input().clone());
    input.update_in(cx, |input, window, cx| input.set_value("typed", window, cx));
    cx.simulate_keystrokes("enter");
    settle(cx);

    click("accept-question", cx);

    assert_eq!(trusted(&sent), 1);
    assert!(is_connected(&workspace, cx));
    let last = commands(&sent).into_iter().rev().find_map(|command| {
        if let Command::Connect { password, .. } = command {
            return Some(password);
        }
        None
    });
    assert!(matches!(last, Some(PasswordSource::Typed(_))));
}

#[gpui::test]
fn a_strict_configuration_and_a_revoked_key_offer_nothing(cx: &mut TestAppContext) {
    for server in [SSH_STRICT_KEY_HOST, SSH_REVOKED_KEY_HOST] {
        let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
        connect_through(&workspace, server, cx);

        assert!(cx.debug_bounds("host-key").is_some(), "{server}");
        assert!(!offers_to_accept(cx), "{server}");
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(!dialog_open(cx), "{server}");
        assert_eq!(trusted(&sent) + forgotten(&sent), 0, "{server}");
    }
}

#[gpui::test]
fn an_old_key_of_ssh_is_removed_by_hand(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    connect_through(&workspace, SSH_CHANGED_SYSTEM_KEY_HOST, cx);

    assert!(cx.debug_bounds("remove-command").is_some());
    assert!(!offers_to_accept(cx));
}

#[gpui::test]
fn forgetting_a_key_asks_twice_and_then_asks_about_the_new_one(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    connect_through(&workspace, SSH_CHANGED_KEY_HOST, cx);
    assert!(cx.debug_bounds("remove-command").is_none());

    click("accept-question", cx);
    assert_eq!(forgotten(&sent), 0, "asked again first");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(forgotten(&sent), 0, "Cancel had the focus");

    workspace.update(cx, |workspace, cx| workspace.connect(SAVED, cx));
    settle(cx);
    click("accept-question", cx);
    click("accept-question", cx);
    assert_eq!(forgotten(&sent), 1);
    assert_eq!(trusted(&sent), 0);

    click("accept-question", cx);
    assert_eq!(trusted(&sent), 1);
    assert!(is_connected(&workspace, cx));
}

/// Types in the prompt on screen and submits it.
fn answer_secret(
    workspace: &Entity<Workspace>,
    secret: &str,
    keep: bool,
    cx: &mut VisualTestContext,
) {
    let prompt = workspace
        .read_with(cx, |workspace, _| workspace.password_dialog())
        .expect("a prompt");
    let input = prompt.read_with(cx, |prompt, _| prompt.input().clone());
    let secret = secret.to_string();
    input.update_in(cx, |input, window, cx| input.set_value(secret, window, cx));
    prompt.update(cx, |prompt, cx| prompt.set_save(keep, cx));
    cx.simulate_keystrokes("enter");
    settle(cx);
}

fn ssh_saves(sent: &Sent) -> usize {
    count(sent, |command| {
        matches!(
            command,
            Command::SaveConnection {
                ssh_secret: PasswordUpdate::Save(_),
                ..
            }
        )
    })
}

#[gpui::test]
fn a_passphrase_is_asked_and_used_for_this_time_or_saved(cx: &mut TestAppContext) {
    for keep in [false, true] {
        let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
        connect_through(&workspace, SSH_SECRET_HOST, cx);

        answer_secret(&workspace, "open sesame", keep, cx);

        assert!(is_connected(&workspace, cx));
        assert_eq!(ssh_saves(&sent), usize::from(keep));
    }
}

#[gpui::test]
fn expanding_carries_on_after_the_key_is_trusted(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = tunnelled(&workspace, SSH_UNKNOWN_KEY_HOST, cx);
    save(&dialog, cx);
    let tree = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).tree().clone()
    });
    let row = labels(&workspace, cx)
        .iter()
        .position(|label| label == "Reports")
        .expect("the new connection");
    tree.update_in(cx, |tree, window, cx| {
        tree.set_selected_index(Some(row), cx);
        tree.focus(window, cx);
    });
    cx.simulate_keystrokes("right");
    settle(cx);

    click("accept-question", cx);

    let shown = labels(&workspace, cx);
    assert!(is_connected(&workspace, cx));
    assert!(shown.len() > row + 1, "the expansion went on: {shown:?}");
}

#[gpui::test]
fn a_test_asks_about_the_key_and_runs_again(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    let dialog = tunnelled(&workspace, SSH_UNKNOWN_KEY_HOST, cx);
    test(&dialog, cx);
    assert_eq!(
        status(&workspace, cx),
        TestStatus::Idle,
        "only the question"
    );

    click("accept-question", cx);

    assert_eq!(trusted(&sent), 1);
    assert_eq!(status(&workspace, cx), TestStatus::Success);
    assert!(dialog_open(cx), "the connection dialog stays");
}

#[gpui::test]
fn a_test_takes_the_passphrase_and_the_save_keeps_it(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    let dialog = tunnelled(&workspace, SSH_SECRET_HOST, cx);
    test(&dialog, cx);

    answer_secret(&workspace, "open sesame", true, cx);

    assert_eq!(status(&workspace, cx), TestStatus::Success);
    assert_eq!(ssh_saves(&sent), 0, "nothing is saved before Save");
    save(&dialog, cx);
    assert_eq!(ssh_saves(&sent), 1);
}

#[gpui::test]
fn shift_tab_from_the_first_field_goes_round_to_the_buttons(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    filled(&workspace, cx);
    // Name, the tab strip, round to the close button, and Save before it.
    cx.simulate_keystrokes("shift-tab shift-tab shift-tab");
    settle(cx);
    // @NOTE: Space, because Enter in a field saves too and would prove nothing.
    cx.simulate_keystrokes("space");
    if let Ok(keystroke) = Keystroke::parse("space") {
        cx.simulate_event(KeyUpEvent { keystroke });
    }
    settle(cx);

    let saves = count(&sent, |command| {
        matches!(command, Command::SaveConnection { .. })
    });
    assert_eq!(saves, 1, "Save had the focus");
}

#[gpui::test]
fn a_key_file_is_a_full_path_or_one_in_the_home_directory(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = tunnelled(&workspace, "bastion", cx);
    set_text(&dialog, Field::SshUser, "ana", cx);
    dialog.update(cx, |dialog, cx| {
        dialog.set_ssh_login(LoginChoice::KeyFile, cx);
    });
    let full = std::env::temp_dir().join("work");
    let full = full.to_string_lossy().into_owned();
    for (path, accepted) in [
        ("", false),
        ("keys/work", false),
        ("~/.ssh/work", true),
        (full.as_str(), true),
    ] {
        set_text(&dialog, Field::KeyFile, path, cx);

        let form = dialog.read_with(cx, |dialog, cx| dialog.collect(cx));

        assert_eq!(form.errors().ssh.key_file.is_none(), accepted, "{path:?}");
    }
}

#[gpui::test]
fn the_key_file_is_chosen_with_the_file_prompt(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = tunnelled(&workspace, "bastion", cx);
    dialog.update(cx, |dialog, cx| {
        dialog.set_ssh_login(LoginChoice::KeyFile, cx);
    });
    click("tab-ssh", cx);

    click("browse-key-file", cx);
    assert!(cx.did_prompt_for_paths());
    let file = std::env::temp_dir().join("work");
    let chosen = file.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    settle(cx);

    let form = dialog.read_with(cx, |dialog, cx| dialog.collect(cx));
    assert_eq!(form.ssh.key_file, file.to_string_lossy());
}
