//! A database server without TLS on this computer (docs/PROJECT.md 28.1): the one place where
//! going on unencrypted is offered to a verified connection.

use dbased_commands::fake::identity::NO_TLS_DATABASE;
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{
    click, launch, set_text, settle,
    ssh::{filled, status, test, tunnelled},
};
use crate::{
    connection_dialog::Field,
    state::{Retry, TestStatus},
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
            let told_of_impostor = message.contains("impostor");
            assert_eq!(told_of_impostor, retry.is_none(), "{host}: {message}");
            retry
        }
        other => panic!("{host}: {other:?}"),
    };
    assert_eq!(cx.debug_bounds("retry-offer").is_some(), retry.is_some());
    retry
}

#[gpui::test]
fn only_this_computer_without_a_tunnel_may_go_unencrypted(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    for host in ["localhost", "127.0.0.1", "::1"] {
        let here = refusal_at(&workspace, host, false, cx);
        assert_eq!(here, Some(Retry::UnencryptedHere), "{host}");
        cx.simulate_keystrokes("escape");
        settle(cx);
        let through = refusal_at(&workspace, host, true, cx);
        assert_eq!(through, None, "{host} through SSH");
        cx.simulate_keystrokes("escape");
        settle(cx);
    }
    for host in ["db.example.com", "192.168.0.10", "127.0.0.2"] {
        assert_eq!(refusal_at(&workspace, host, false, cx), None, "{host}");
        cx.simulate_keystrokes("escape");
        settle(cx);
    }
}

#[gpui::test]
fn going_unencrypted_here_asks_and_an_edit_takes_it_away(cx: &mut TestAppContext) {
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
