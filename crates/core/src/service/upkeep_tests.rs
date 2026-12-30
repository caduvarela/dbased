//! A tab's session between runs, over scripted sessions: closed when it holds nothing, and
//! found gone before anything is sent (docs/PROJECT.md Part 31).

use std::sync::atomic::Ordering;
use std::time::Duration;

use dbased_commands::{
    Command, ErrorKind, Event, LimitKey, RequestId, SessionState, TransactionMode,
};

use super::execution_tests::{Fixture, TAB};
use super::test_support::failed_kind;

const MINUTE: Duration = Duration::from_secs(60);

/// Lets `time` pass for the Core at once.
async fn pass(time: Duration) {
    tokio::time::pause();
    tokio::time::advance(time).await;
    tokio::time::resume();
}

fn replaced(events: &[Event]) -> usize {
    let is_notice = |event: &&Event| matches!(event, Event::SessionReplaced { tab } if *tab == TAB);
    events.iter().filter(is_notice).count()
}

fn lost_changes(events: &[Event]) -> Option<u32> {
    events.iter().find_map(|event| match event {
        Event::ChangesLost { statements, .. } => Some(*statements),
        _ => None,
    })
}

async fn smart(fixture: &Fixture) {
    let mode = Some(TransactionMode::Smart);
    let command = Command::SetTransactionMode { tab: TAB, mode };
    fixture.harness.send(command).await;
}

fn opens(fixture: &Fixture) -> usize {
    fixture.log().opens.load(Ordering::SeqCst)
}

fn closes(fixture: &Fixture) -> usize {
    fixture.log().closes.load(Ordering::SeqCst)
}

#[tokio::test]
async fn a_session_that_holds_nothing_is_closed_after_a_while_without_a_word() {
    let fixture = Fixture::connected().await;
    fixture.run_all(1, "select 1").await;
    pass(4 * MINUTE).await;
    assert_eq!(closes(&fixture), 0);

    pass(2 * MINUTE).await;
    let event = fixture.harness.next_event().await;

    let state = SessionState::NotOpen;
    assert_eq!(event, Event::SessionStateChanged { tab: TAB, state });
    assert_eq!(closes(&fixture), 1);
    let again = fixture.run_all(2, "select 2").await;
    assert_eq!(replaced(&again), 0, "{again:?}");
    assert_eq!(opens(&fixture), 2);
}

#[tokio::test]
async fn a_session_with_something_of_the_user_in_it_is_never_closed_for_being_idle() {
    for script in ["set x = 1", "create temporary table t (n int)"] {
        let fixture = Fixture::connected().await;
        fixture.run_all(1, script).await;
        pass(600 * MINUTE).await;
        fixture.run_all(2, "select 1").await;
        assert_eq!((opens(&fixture), closes(&fixture)), (1, 0), "{script}");
    }
}

#[tokio::test]
async fn an_open_transaction_is_never_closed_for_being_idle() {
    let fixture = Fixture::connected().await;
    smart(&fixture).await;
    fixture.run_all(1, "insert 1").await;
    pass(600 * MINUTE).await;
    let events = fixture.run_all(2, "select 1").await;

    assert_eq!((opens(&fixture), closes(&fixture)), (1, 0));
    assert_eq!(lost_changes(&events), None);
}

#[tokio::test]
async fn zero_minutes_keeps_every_session() {
    let fixture = Fixture::connected().await;
    let limits = Command::SetLimits {
        request: RequestId(50),
        changes: vec![(LimitKey::IdleMinutes, 0)],
    };
    fixture.harness.request(limits, RequestId(50)).await;
    fixture.run_all(1, "select 1").await;
    pass(600 * MINUTE).await;
    fixture.run_all(2, "select 1").await;

    assert_eq!((opens(&fixture), closes(&fixture)), (1, 0));
}

#[tokio::test]
async fn a_session_found_gone_is_replaced_and_the_script_runs_once() {
    let fixture = Fixture::connected().await;
    fixture.run_all(1, "select 1").await;
    pass(MINUTE).await;
    fixture.log().gone.store(true, Ordering::SeqCst);

    let events = fixture.run_all(2, "insert 2").await;

    assert_eq!(replaced(&events), 1, "{events:?}");
    assert_eq!(fixture.executed(), ["select 1", "insert 2"]);
    assert_eq!((opens(&fixture), closes(&fixture)), (2, 1));
}

#[tokio::test]
async fn a_session_just_used_is_not_asked() {
    let fixture = Fixture::connected().await;
    fixture.run_all(1, "select 1").await;
    fixture.run_all(2, "select 1").await;
    assert_eq!(fixture.log().questions.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn nothing_runs_over_a_lost_transaction() {
    let fixture = Fixture::connected().await;
    smart(&fixture).await;
    fixture.run_all(1, "insert 1").await;
    pass(MINUTE).await;
    fixture.log().gone.store(true, Ordering::SeqCst);

    let events = fixture.run_all(2, "select 2").await;

    assert_eq!(lost_changes(&events), Some(1), "{events:?}");
    assert_eq!(
        failed_kind(events.last().unwrap()),
        ErrorKind::TransactionLost
    );
    assert_eq!(replaced(&events), 0);
    assert_eq!(fixture.executed(), ["insert 1"]);
}

#[tokio::test]
async fn a_write_does_not_run_without_the_settings_it_was_typed_under() {
    let fixture = Fixture::connected().await;
    fixture.run_all(1, "set search_path = other").await;
    pass(MINUTE).await;
    fixture.log().gone.store(true, Ordering::SeqCst);

    let events = fixture.run_all(2, "delete from orders").await;
    assert_eq!(
        failed_kind(events.last().unwrap()),
        ErrorKind::SessionSettingsLost
    );
    assert_eq!(fixture.executed(), ["set search_path = other"]);

    let again = fixture.run_all(3, "delete from orders").await;
    assert_eq!(replaced(&again), 0);
    assert_eq!(fixture.executed().len(), 2);
}

#[tokio::test]
async fn a_read_runs_without_the_settings_and_says_so() {
    let fixture = Fixture::connected().await;
    fixture.run_all(1, "set search_path = other").await;
    pass(MINUTE).await;
    fixture.log().gone.store(true, Ordering::SeqCst);

    let events = fixture.run_all(2, "select 2").await;

    assert_eq!(replaced(&events), 1, "{events:?}");
    assert_eq!(fixture.executed().len(), 2);
}
