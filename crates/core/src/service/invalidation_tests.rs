//! `MetadataInvalidated` after executions that may have changed the schema (docs/PROJECT.md 4.2).

use dbased_commands::{Command, ConnectionId, Event, ExecuteTarget, RequestId};

use super::execution_tests::Fixture;
use super::execution_tests::TAB;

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

fn invalidations(events: &[Event], connection: ConnectionId) -> usize {
    events
        .iter()
        .filter(|event| **event == Event::MetadataInvalidated { connection })
        .count()
}

#[tokio::test]
async fn ddl_invalidates_once_before_the_execution_finishes() {
    let fixture = Fixture::connected().await;
    let events = run(
        &fixture,
        1,
        "create table a (x int); create table b (x int)",
    )
    .await;

    assert_eq!(invalidations(&events, fixture.connection), 1, "{events:?}");
    let [.., invalidated, finished] = events.as_slice() else {
        panic!("{events:?}");
    };
    assert!(matches!(invalidated, Event::MetadataInvalidated { .. }));
    assert!(matches!(finished, Event::ExecutionFinished { .. }));
}

#[tokio::test]
async fn reads_and_plain_data_changes_do_not_invalidate() {
    let fixture = Fixture::connected().await;
    let events = run(
        &fixture,
        1,
        "select 1; insert into t values (1); update t set a = 1",
    )
    .await;
    assert_eq!(invalidations(&events, fixture.connection), 0, "{events:?}");
}

#[tokio::test]
async fn call_and_do_invalidate() {
    for script in ["call migrate()", "do $$ begin end $$"] {
        let fixture = Fixture::connected().await;
        let events = run(&fixture, 1, script).await;
        assert_eq!(invalidations(&events, fixture.connection), 1, "{script}");
    }
}

#[tokio::test]
async fn a_failed_statement_that_may_have_applied_still_invalidates() {
    let fixture = Fixture::connected().await;
    // @NOTE: the scripted session fails any statement starting with `fail`, unknown to the
    // classifier like any other text it does not recognise.
    let events = run(&fixture, 1, "select 1; fail 1").await;
    assert_eq!(invalidations(&events, fixture.connection), 1, "{events:?}");
}

#[tokio::test]
async fn a_commit_publishes_a_change_made_in_an_earlier_execution() {
    let fixture = Fixture::connected().await;
    let begin = run(&fixture, 1, "begin; create table t (x int)").await;
    assert_eq!(invalidations(&begin, fixture.connection), 1);

    let commit = run(&fixture, 2, "commit").await;
    assert_eq!(invalidations(&commit, fixture.connection), 1, "{commit:?}");

    let again = run(&fixture, 3, "commit").await;
    assert_eq!(invalidations(&again, fixture.connection), 0, "{again:?}");
}

#[tokio::test]
async fn a_rolled_back_change_is_not_published_by_a_later_commit() {
    let fixture = Fixture::connected().await;
    run(&fixture, 1, "begin; create table t (x int)").await;
    run(&fixture, 2, "rollback").await;
    let commit = run(&fixture, 3, "commit").await;
    assert_eq!(invalidations(&commit, fixture.connection), 0, "{commit:?}");
}
