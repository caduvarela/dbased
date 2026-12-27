//! `CopyRows` through the running Core: one terminal event per request.

use std::time::Duration;

use dbased_commands::{
    Command, CopyFormat, CopyOutcome, CopySelection, ErrorKind, Event, ExecuteTarget, RequestId,
    ResultId,
};

use crate::service::execution_tests::{Fixture, TAB};
use crate::service::test_support::{failed_kind, terminal_request};

fn result(request: u64) -> ResultId {
    ResultId {
        request: RequestId(request),
        statement: 0,
    }
}

fn copy(request: u64, of: u64, rows: std::ops::Range<u64>, format: CopyFormat) -> Command {
    Command::CopyRows {
        request: RequestId(request),
        result: result(of),
        selection: CopySelection {
            rows: std::iter::once(rows).collect(),
            columns: vec![0],
            staged: Vec::new(),
        },
        format,
    }
}

async fn with_rows(count: u64) -> Fixture {
    let fixture = Fixture::connected().await;
    let request = RequestId(1);
    let command = Command::Execute {
        parameters: dbased_commands::Parameters::AsWritten,
        request,
        tab: TAB,
        script: format!("rows {count}"),
        target: ExecuteTarget::All,
        confirmed: false,
    };
    fixture.harness.request(command, request).await;
    fixture
}

fn copied(event: Option<&Event>) -> &CopyOutcome {
    match event {
        Some(Event::RowsCopied { outcome, .. }) => outcome,
        other => panic!("expected RowsCopied, got {other:?}"),
    }
}

async fn answer(fixture: &Fixture, command: Command, request: u64) -> Event {
    let events = fixture.harness.request(command, RequestId(request)).await;
    events.into_iter().last().unwrap()
}

#[tokio::test]
async fn a_copy_of_a_result_is_answered_once_with_its_text() {
    let fixture = with_rows(3).await;
    let event = answer(&fixture, copy(2, 1, 0..3, CopyFormat::Text), 2).await;
    let CopyOutcome::Ready(text) = copied(Some(&event)) else {
        panic!("expected a text, got {event:?}");
    };
    assert_eq!(text.rows, 3);
    assert_eq!(text.text.lines().count(), 3);
}

#[tokio::test]
async fn unknown_and_released_results_and_bad_selections_fail() {
    let fixture = with_rows(3).await;
    let event = answer(&fixture, copy(2, 99, 0..1, CopyFormat::Text), 2).await;
    assert_eq!(failed_kind(&event), ErrorKind::UnknownResult);
    let event = answer(&fixture, copy(3, 1, 0..4, CopyFormat::Text), 3).await;
    assert_eq!(failed_kind(&event), ErrorKind::InvalidSelection);
    // A driver without SQL forms.
    let event = answer(&fixture, copy(4, 1, 0..1, CopyFormat::SqlInList), 4).await;
    assert_eq!(failed_kind(&event), ErrorKind::Unsupported);
    fixture
        .harness
        .send(Command::ReleaseResult { result: result(1) })
        .await;
    let event = answer(&fixture, copy(5, 1, 0..1, CopyFormat::Text), 5).await;
    assert_eq!(failed_kind(&event), ErrorKind::UnknownResult);
}

/// Every copy ends exactly once, whatever cancels it and whether it had finished by then.
#[tokio::test]
async fn copies_cancelled_by_newer_ones_and_by_a_release_still_end_once() {
    let fixture = with_rows(5_000).await;
    let harness = &fixture.harness;
    for request in 2..6 {
        harness
            .send(copy(request, 1, 0..5_000, CopyFormat::Json))
            .await;
    }
    harness
        .send(Command::CancelCopy {
            request: RequestId(5),
        })
        .await;
    harness.send(copy(6, 1, 0..5_000, CopyFormat::Csv)).await;
    harness
        .send(Command::ReleaseResult { result: result(1) })
        .await;
    let mut ended = Vec::new();
    while ended.len() < 5 {
        let event = harness.next_event().await;
        if let Some(request) = terminal_request(&event) {
            assert!(matches!(event, Event::RowsCopied { .. }), "{event:?}");
            ended.push(request.0);
        }
    }
    ended.sort_unstable();
    assert_eq!(ended, [2, 3, 4, 5, 6]);
    let late = tokio::time::timeout(Duration::from_millis(200), harness.events.recv()).await;
    assert!(late.is_err(), "{late:?}");
}
