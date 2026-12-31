//! A verified connection to a server without TLS (docs/PROJECT.md 28.1): going on unencrypted
//! is offered wherever it is, and only the words about the risk change.

use dbased_commands::fake::identity::NO_TLS_DATABASE;
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{
    click, launch, set_text, settle,
    ssh::{filled, status, test, tunnelled},
};
use crate::{
    connection_dialog::Field,
    state::{Retry, TestStatus, is_this_computer},
    workspace::Workspace,
};

fn refusal_at(
    workspace: &Entity<Workspace>,
    host: &str,
    tunnel: bool,
    cx: &mut VisualTestContext,
) -> Option<Retry> {
    let dialog = if tunnel {
        tunnelled(workspace, "bastion", cx)
    } else {
        filled(workspace, cx)
    };
    set_text(&dialog, Field::Host, host, cx);
    set_text(&dialog, Field::Database, NO_TLS_DATABASE, cx);
    test(&dialog, cx);
    let retry = match status(workspace, cx) {
        TestStatus::Refused { message, retry, .. } => {
            let here = !tunnel && is_this_computer(host, false);
            assert_eq!(message.contains("impostor"), !here, "{host}: {message}");
            retry
        }
        other => panic!("{host}: {other:?}"),
    };
    assert_eq!(cx.debug_bounds("retry-offer").is_some(), retry.is_some());
    retry
}

#[gpui::test]
fn a_verified_connection_is_offered_it_wherever_the_server_is(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let cases = [
        ("localhost", false),
        ("127.0.0.1", true),
        ("db.example.com", false),
        ("192.168.0.10", false),
    ];
    for (host, tunnel) in cases {
        let offered = refusal_at(&workspace, host, tunnel, cx);
        assert_eq!(offered, Some(Retry::Unencrypted), "{host}");
        cx.simulate_keystrokes("escape");
        settle(cx);
    }
}

#[gpui::test]
fn going_unencrypted_asks_and_an_edit_takes_it_away(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    refusal_at(&workspace, "localhost", false, cx);
    let dialog = workspace
        .read_with(cx, |workspace, _| workspace.connection_dialog())
        .expect("the dialog");
    let mode =
        |cx: &mut VisualTestContext| dialog.read_with(cx, |dialog, cx| dialog.collect(cx).tls);

    click("retry-offer", cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(mode(cx), dbased_commands::TlsMode::VerifyFull);

    click("retry-offer", cx);
    set_text(&dialog, Field::Host, "db.example.com", cx);
    click("accept-question", cx);
    assert_eq!(
        mode(cx),
        dbased_commands::TlsMode::VerifyFull,
        "another host"
    );
}
