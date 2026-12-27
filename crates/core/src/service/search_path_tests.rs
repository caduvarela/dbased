//! `SearchPathChanged` after executions that may have moved the session's path
//! (docs/PROJECT.md 15.3).

use std::sync::atomic::Ordering;

use dbased_commands::{Command, Event, ExecuteTarget, RequestId, SessionResetReason, SessionState};

use super::execution_tests::{Fixture, TAB};

/// Runs a whole script and returns every event up to its `ExecutionFinished`.
async fn run(fixture: &Fixture, request: u64, script: &str) -> Vec<Event> {
    fixture
        .harness
        .request(
            Command::Execute {
                parameters: dbased_commands::Parameters::AsWritten,
                request: RequestId(request),
                tab: TAB,
                script: script.to_owned(),
                target: ExecuteTarget::All,
                confirmed: false,
            },
            RequestId(request),
        )
        .await
}

fn paths(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::SearchPathChanged { schemas, .. } => Some(schemas.join(",")),
            _ => None,
        })
        .collect()
}

fn reads(fixture: &Fixture) -> usize {
    fixture.log().search_path_reads.load(Ordering::SeqCst)
}

#[tokio::test]
async fn a_script_reads_the_path_once_before_it_finishes() {
    let fixture = Fixture::connected().await;
    let events = run(&fixture, 1, "set search_path to a; set search_path to b").await;

    assert_eq!(paths(&events), ["read1"]);
    let [.., changed, finished] = events.as_slice() else {
        panic!("{events:?}");
    };
    assert!(matches!(changed, Event::SearchPathChanged { .. }));
    assert!(matches!(finished, Event::ExecutionFinished { .. }));
}

#[tokio::test]
async fn other_statements_ask_nothing() {
    let fixture = Fixture::connected().await;

    let events = run(&fixture, 1, "begin; select 1; set x = 1; commit").await;

    assert!(paths(&events).is_empty());
    assert_eq!(reads(&fixture), 0);
}

#[tokio::test]
async fn an_aborted_transaction_is_read_after_the_rollback() {
    let fixture = Fixture::connected().await;

    let aborted = run(&fixture, 1, "set search_path to a; aborted").await;
    assert!(paths(&aborted).is_empty());
    assert_eq!(reads(&fixture), 0);

    let rolled_back = run(&fixture, 2, "rollback").await;
    assert_eq!(paths(&rolled_back), ["read1"]);
}

#[tokio::test]
async fn a_session_that_cannot_answer_is_reset() {
    let fixture = Fixture::connected().await;

    let events = run(&fixture, 1, "set search_path to lose_path").await;

    assert!(paths(&events).is_empty());
    let reset = SessionState::Reset {
        reason: SessionResetReason::HealthCheckFailed,
    };
    assert!(
        events.contains(&Event::SessionStateChanged {
            tab: TAB,
            state: reset
        }),
        "{events:?}"
    );
    assert!(matches!(
        events.last(),
        Some(Event::ExecutionFinished { .. })
    ));
}
