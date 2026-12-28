//! Waiting for a server to answer a cancel, and giving up on it (docs/PROJECT.md 3.2).

use std::sync::atomic::Ordering;
use std::time::Duration;

use dbased_commands::{
    Command, Event, ExecuteTarget, ExecutionStatus, RequestId, SessionResetReason, SessionState,
};

use super::execution_tests::{Fixture, TAB};
use super::test_support::terminal_request;

const REQUEST: RequestId = RequestId(1);

async fn running(script: &str) -> Fixture {
    let fixture = Fixture::connected().await;
    fixture
        .send_execute(1, TAB, script, ExecuteTarget::All)
        .await;
    while fixture.log.started.load(Ordering::SeqCst) == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    fixture
}

async fn send(fixture: &Fixture, command: Command) {
    fixture.harness.send(command).await;
}

fn give_up() -> Command {
    Command::GiveUpCancel {
        tab: TAB,
        request: REQUEST,
    }
}

#[tokio::test]
async fn giving_up_after_a_cancel_closes_the_session() {
    let fixture = running("stubborn").await;
    let cancel = Command::Cancel {
        tab: TAB,
        request: REQUEST,
    };

    send(&fixture, cancel).await;
    send(&fixture, give_up()).await;
    let events = fixture.harness.until_terminal(REQUEST).await;

    let reset = SessionState::Reset {
        reason: SessionResetReason::HealthCheckFailed,
    };
    let was_reset = events
        .iter()
        .any(|event| matches!(event, Event::SessionStateChanged { state, .. } if *state == reset));
    assert!(was_reset, "{events:?}");
    assert!(matches!(
        events.last(),
        Some(Event::ExecutionFinished {
            status: ExecutionStatus::Cancelled { .. },
            ..
        })
    ));
    let patience = fixture.log.patience.lock().unwrap().clone();
    assert_eq!(patience.in_transaction(), Duration::from_secs(60));
}

#[tokio::test]
async fn giving_up_on_a_statement_nobody_cancelled_does_nothing() {
    let fixture = running("stubborn").await;

    send(&fixture, give_up()).await;
    send(
        &fixture,
        Command::Cancel {
            tab: TAB,
            request: REQUEST,
        },
    )
    .await;
    let waiting = tokio::time::timeout(Duration::from_millis(300), async {
        loop {
            let event = fixture.harness.next_event().await;
            if terminal_request(&event) == Some(REQUEST) {
                break;
            }
        }
    })
    .await;
    assert!(waiting.is_err(), "the early give up counted");

    send(&fixture, give_up()).await;
    fixture.harness.until_terminal(REQUEST).await;
}
