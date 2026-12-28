//! A server slow to answer a cancel: the tab says it waits, and offers to give up.

use std::time::Duration;

use dbased_commands::{
    COMMAND_CAPACITY, Command, CoreLink, EVENT_CAPACITY, bridge, fake::FakeCore,
};
use gpui::{TestAppContext, VisualTestContext};

use super::{Sent, click, commands, launch_over, run_script};
use crate::actions::CancelExecution;

/// A core that never answers a cancel.
async fn serve_deaf(mut core: FakeCore, link: CoreLink, sent: Sent) {
    for event in core.initial_events() {
        if link.events.send(event).await.is_err() {
            return;
        }
    }
    while let Ok(command) = link.commands.recv().await {
        if let Ok(mut sent) = sent.lock() {
            sent.push(command.clone());
        }
        let events = match command {
            Command::Cancel { .. } | Command::GiveUpCancel { .. } => Vec::new(),
            command => core.handle(command),
        };
        for event in events {
            if link.events.send(event).await.is_err() {
                return;
            }
        }
    }
}

fn shown(selector: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn pass(time: Duration, cx: &mut VisualTestContext) {
    cx.executor().advance_clock(time);
    cx.run_until_parked();
}

#[gpui::test]
fn a_cancel_left_unanswered_says_so_and_can_be_given_up(cx: &mut TestAppContext) {
    let (ui_link, core_link) = bridge(COMMAND_CAPACITY, EVENT_CAPACITY);
    let sent = Sent::default();
    cx.executor()
        .spawn(serve_deaf(FakeCore::new(), core_link, sent.clone()))
        .detach();
    let (workspace, cx) = launch_over(ui_link, cx);
    run_script(&workspace, "sleep", cx);

    cx.dispatch_action(CancelExecution);
    cx.run_until_parked();
    assert!(!shown("cancel-wait", cx), "a quick answer needs no words");
    pass(Duration::from_secs(1), cx);
    assert!(shown("cancel-wait", cx));

    click("cancel-give-up", cx);
    let given_up = commands(&sent)
        .into_iter()
        .any(|command| matches!(command, Command::GiveUpCancel { .. }));
    assert!(given_up);
}
