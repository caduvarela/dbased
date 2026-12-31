//! Verified servers (docs/PROJECT.md 28.1): what the dialog and the status bar say when a
//! server cannot be accepted, and what they never offer.

use dbased_commands::{
    Command, ConnectionId, Endpoint, TlsMode,
    fake::{
        FakeCore, NO_TLS_HOST,
        identity::{
            EXPIRED_HOST, NO_NAME_HOST, NOT_YET_VALID_HOST, SELF_SIGNED_HOST,
            UNKNOWN_AUTHORITY_HOST, WRONG_NAME_HOST,
        },
    },
};
use gpui::{Entity, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};

use super::{click, commands, dialog_open, launch, launch_on, open_dialog, set_text, settle};
use crate::{
    connection_dialog::{ConnectionDialog, DialogTab, Field},
    state::{Retry, TestStatus},
    workspace::Workspace,
};

fn filled(
    workspace: &Entity<Workspace>,
    host: &str,
    cx: &mut VisualTestContext,
) -> Entity<ConnectionDialog> {
    let dialog = open_dialog(workspace, None, cx);
    set_text(&dialog, Field::Name, "Reports", cx);
    set_text(&dialog, Field::User, "reader", cx);
    set_text(&dialog, Field::Password, "s3cret", cx);
    set_text(&dialog, Field::Host, host, cx);
    dialog
}

fn tested(
    workspace: &Entity<Workspace>,
    host: &str,
    cx: &mut VisualTestContext,
) -> Entity<ConnectionDialog> {
    let dialog = filled(workspace, host, cx);
    dialog.update_in(cx, |dialog, window, cx| dialog.test(window, cx));
    settle(cx);
    dialog
}

fn status(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> TestStatus {
    workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).flow.test.clone()
    })
}

fn refusal(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (String, Option<Retry>, bool) {
    match status(workspace, cx) {
        TestStatus::Refused {
            message,
            retry,
            choose_file,
        } => (message, retry, choose_file),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn mode(dialog: &Entity<ConnectionDialog>, cx: &mut VisualTestContext) -> TlsMode {
    dialog.read_with(cx, |dialog, cx| dialog.collect(cx).tls)
}

fn saved_mode(
    workspace: &Entity<Workspace>,
    id: ConnectionId,
    cx: &mut VisualTestContext,
) -> TlsMode {
    workspace.read_with(cx, |workspace, cx| {
        let summary = workspace.state().read(cx).connections.get(id).cloned();
        match summary.expect("saved").settings.endpoint {
            Endpoint::Server(server) => server.tls,
            Endpoint::File(_) => panic!("a server"),
        }
    })
}

#[gpui::test]
fn only_a_mode_that_demands_encryption_is_offered_to_go_without_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = filled(&workspace, NO_TLS_HOST, cx);
    let cases = [
        (TlsMode::VerifyFull, true),
        (TlsMode::Require, true),
        (TlsMode::Prefer, false),
        (TlsMode::Disable, false),
    ];
    for (tls, offered) in cases {
        dialog.update_in(cx, |dialog, window, cx| {
            dialog.set_tls(tls, cx);
            dialog.test(window, cx);
        });
        settle(cx);

        assert_eq!(cx.debug_bounds("retry-offer").is_some(), offered, "{tls:?}");
        if !offered {
            assert_eq!(status(&workspace, cx), TestStatus::Success, "{tls:?}");
        }
    }
}

#[gpui::test]
fn a_verified_test_goes_unencrypted_only_by_its_button(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = tested(&workspace, NO_TLS_HOST, cx);
    let (message, retry, choose_file) = refusal(&workspace, cx);
    assert!(message.contains("impostor"), "{message}");
    assert_eq!((retry, choose_file), (Some(Retry::Unencrypted), false));

    for key in ["escape", "enter"] {
        click("retry-offer", cx);
        assert!(cx.debug_bounds("connection-heading").is_some());
        cx.simulate_keystrokes(key);
        settle(cx);
        assert_eq!(mode(&dialog, cx), TlsMode::VerifyFull, "{key}");
    }

    click("retry-offer", cx);
    click("accept-question", cx);
    assert_eq!(mode(&dialog, cx), TlsMode::Prefer);
    assert_eq!(status(&workspace, cx), TestStatus::Success);
}

#[gpui::test]
fn each_certificate_failure_is_told_apart(cx: &mut TestAppContext) {
    let cases = [
        (UNKNOWN_AUTHORITY_HOST, "does not know who signed", true),
        (
            WRONG_NAME_HOST,
            "is for db.internal, not for wrong-name.test",
            false,
        ),
        (NO_NAME_HOST, "names no server", false),
        (EXPIRED_HOST, "expired on 2021-01-01", false),
        (NOT_YET_VALID_HOST, "valid from 2100-01-01", false),
        (SELF_SIGNED_HOST, "cannot be checked", false),
    ];
    let (workspace, cx) = launch(cx);
    let dialog = filled(&workspace, "", cx);
    for (host, expected, choosable) in cases {
        set_text(&dialog, Field::Host, host, cx);
        dialog.update_in(cx, |dialog, window, cx| dialog.test(window, cx));
        settle(cx);

        let (message, retry, choose_file) = refusal(&workspace, cx);
        assert!(message.contains(expected), "{host}: {message}");
        assert_eq!(retry, Some(Retry::Unchecked), "{host}");
        assert_eq!(choose_file, choosable, "{host}");
        assert!(cx.debug_bounds("retry-offer").is_some(), "{host}");
        assert_eq!(cx.debug_bounds("choose-certificate").is_some(), choosable);
    }
}

#[gpui::test]
fn skipping_the_check_asks_first_and_stays_encrypted(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = tested(&workspace, SELF_SIGNED_HOST, cx);

    click("retry-offer", cx);
    assert_eq!(mode(&dialog, cx), TlsMode::VerifyFull, "still asking");
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert_eq!(mode(&dialog, cx), TlsMode::VerifyFull);

    click("retry-offer", cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(
        mode(&dialog, cx),
        TlsMode::VerifyFull,
        "Cancel had the focus"
    );

    click("retry-offer", cx);
    click("accept-question", cx);
    assert_eq!(mode(&dialog, cx), TlsMode::Require);
    assert_eq!(status(&workspace, cx), TestStatus::Success);
}

#[gpui::test]
fn another_mode_takes_the_offer_away(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = tested(&workspace, SELF_SIGNED_HOST, cx);

    dialog.update(cx, |dialog, cx| dialog.set_tls(TlsMode::Require, cx));
    settle(cx);

    assert_eq!(status(&workspace, cx), TestStatus::Idle);
    assert!(cx.debug_bounds("retry-offer").is_none());
}

/// Presses `Tab` `stops` times from the first field.
fn tab_from_the_name(dialog: &Entity<ConnectionDialog>, stops: usize, cx: &mut VisualTestContext) {
    let name = dialog.read_with(cx, |dialog, _| dialog.input(Field::Name).clone());
    name.update_in(cx, |input, window, cx| input.focus(window, cx));
    settle(cx);
    for _ in 0..stops {
        cx.simulate_keystrokes("tab");
        settle(cx);
    }
}

/// A focused button is clicked when the key comes back up.
fn press(key: &'static str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(key);
    if let Ok(keystroke) = Keystroke::parse(key) {
        cx.simulate_event(KeyUpEvent { keystroke });
    }
    settle(cx);
}

fn close_top_dialog(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        use gpui_component::WindowExt as _;
        window.close_dialog(cx);
    });
    settle(cx);
}

#[gpui::test]
fn the_offer_is_reached_and_accepted_by_keyboard(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    // Past the other fields, the offer is the first stop that asks a question.
    for stops in 12..24 {
        let dialog = tested(&workspace, SELF_SIGNED_HOST, cx);
        tab_from_the_name(&dialog, stops, cx);
        press("space", cx);
        // @NOTE: with a question on top, closing one dialog leaves the connection's.
        close_top_dialog(cx);
        if !dialog_open(cx) {
            continue;
        }
        tab_from_the_name(&dialog, stops, cx);
        press("space", cx);
        // From Cancel to the accepting button.
        press("tab", cx);
        press("enter", cx);
        assert_eq!(mode(&dialog, cx), TlsMode::Require, "{stops} stops");
        assert_eq!(status(&workspace, cx), TestStatus::Success);
        return;
    }
    panic!("no focus stop opened the question");
}

#[gpui::test]
fn a_hidden_certificate_file_takes_no_focus(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = filled(&workspace, "localhost", cx);
    dialog.update(cx, |dialog, cx| dialog.set_tls(TlsMode::Require, cx));
    settle(cx);
    let name = dialog.read_with(cx, |dialog, _| dialog.input(Field::Name).clone());
    name.update_in(cx, |input, window, cx| input.focus(window, cx));

    for _ in 0..24 {
        cx.simulate_keystrokes("tab");
        settle(cx);
        cx.simulate_input("z");
    }
    settle(cx);

    let form = dialog.read_with(cx, |dialog, cx| dialog.collect(cx));
    assert!(form.host.contains('z'), "the keys did reach the fields");
    assert_eq!(form.ca_file, "");
}

#[gpui::test]
fn the_certificate_file_is_chosen_from_under_the_result(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = tested(&workspace, UNKNOWN_AUTHORITY_HOST, cx);
    dialog.update_in(cx, |dialog, window, cx| {
        dialog.show_tab(DialogTab::Environment, window, cx);
    });
    settle(cx);

    click("choose-certificate", cx);
    assert!(cx.did_prompt_for_paths());
    let file = std::env::temp_dir().join("authority.pem");
    let chosen = file.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    settle(cx);

    let form = dialog.read_with(cx, |dialog, cx| dialog.collect(cx));
    assert_eq!(form.ca_file, file.to_string_lossy());
    assert_eq!(
        dialog.read_with(cx, |dialog, _| dialog.tab()),
        DialogTab::Connection
    );
    assert_eq!(
        status(&workspace, cx),
        TestStatus::Idle,
        "the old answer is stale"
    );
}

#[gpui::test]
fn the_certificate_file_goes_with_the_test_and_the_save(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    let dialog = filled(&workspace, "localhost", cx);
    let file = std::env::temp_dir().join("authority.pem");
    set_text(&dialog, Field::CaFile, &file.to_string_lossy(), cx);

    dialog.update_in(cx, |dialog, window, cx| dialog.test(window, cx));
    settle(cx);
    dialog.update_in(cx, |dialog, window, cx| dialog.submit(window, cx));
    settle(cx);

    let files: Vec<_> = commands(&sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::TestConnection { settings, .. } | Command::SaveConnection { settings, .. } => {
                match settings.endpoint {
                    Endpoint::Server(server) => Some(server.ca_file),
                    Endpoint::File(_) => None,
                }
            }
            _ => None,
        })
        .collect();
    assert_eq!(files, [Some(file.clone()), Some(file)]);
}

#[gpui::test]
fn a_relative_certificate_path_brings_its_tab_forward(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = filled(&workspace, "localhost", cx);
    set_text(&dialog, Field::CaFile, "rds.pem", cx);
    dialog.update_in(cx, |dialog, window, cx| {
        dialog.show_tab(DialogTab::Environment, window, cx);
        dialog.submit(window, cx);
    });
    settle(cx);

    let errors = dialog.read_with(cx, |dialog, _| dialog.errors().cloned());
    assert!(errors.expect("errors").ca_file.is_some());
    assert_eq!(
        dialog.read_with(cx, |dialog, _| dialog.tab()),
        DialogTab::Connection
    );
}

#[gpui::test]
fn no_mode_moves_the_buttons(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_dialog(&workspace, None, cx);
    let mut places = Vec::new();
    for tls in [
        TlsMode::VerifyFull,
        TlsMode::Require,
        TlsMode::Prefer,
        TlsMode::Disable,
    ] {
        dialog.update(cx, |dialog, cx| dialog.set_tls(tls, cx));
        settle(cx);
        places.push(cx.debug_bounds("save-connection").expect("save").origin);
    }
    assert!(
        places.windows(2).all(|pair| pair[0] == pair[1]),
        "{places:?}"
    );
}

#[gpui::test]
fn a_saved_connection_keeps_its_mode(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let before = saved_mode(&workspace, ConnectionId(1), cx);
    assert_ne!(before, TlsMode::VerifyFull, "the fake's is an older one");

    let dialog = open_dialog(&workspace, Some(ConnectionId(1)), cx);

    assert_eq!(mode(&dialog, cx), before);
}

#[gpui::test]
fn the_notice_of_a_verified_connection_saves_and_connects_only_when_accepted(
    cx: &mut TestAppContext,
) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    let dialog = filled(&workspace, NO_TLS_HOST, cx);
    dialog.update_in(cx, |dialog, window, cx| dialog.submit(window, cx));
    settle(cx);
    let id = ConnectionId(4);
    workspace.update(cx, |workspace, cx| workspace.connect(id, cx));
    settle(cx);
    let before = commands(&sent).len();

    for key in ["escape", "enter"] {
        click("retry-connection", cx);
        cx.simulate_keystrokes(key);
        settle(cx);
        assert_eq!(commands(&sent).len(), before, "{key}");
        assert_eq!(saved_mode(&workspace, id, cx), TlsMode::VerifyFull);
    }

    click("retry-connection", cx);
    click("accept-question", cx);
    assert_eq!(saved_mode(&workspace, id, cx), TlsMode::Prefer);
    let after = commands(&sent).split_off(before);
    assert!(
        matches!(
            after.as_slice(),
            [Command::SaveConnection { .. }, Command::Connect { .. }, ..]
        ),
        "{after:?}"
    );
}

#[gpui::test]
fn the_notice_offers_to_skip_the_check_and_sets_encrypted(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = filled(&workspace, UNKNOWN_AUTHORITY_HOST, cx);
    dialog.update_in(cx, |dialog, window, cx| dialog.submit(window, cx));
    settle(cx);
    let id = ConnectionId(4);
    workspace.update(cx, |workspace, cx| workspace.connect(id, cx));
    settle(cx);

    let (notice, offer) = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        (state.notice.clone(), state.notice_offer)
    });
    assert_eq!(offer, Some((id, Retry::Unchecked)));
    assert!(notice.expect("a notice").contains("Edit the connection"));

    workspace.update_in(cx, |workspace, window, cx| {
        workspace.confirm_retry(id, Retry::Unchecked, window, cx);
    });
    settle(cx);
    assert_eq!(saved_mode(&workspace, id, cx), TlsMode::VerifyFull);
    click("accept-question", cx);
    assert_eq!(saved_mode(&workspace, id, cx), TlsMode::Require);
}
