//! `LoadDetails` through the service (docs/PROJECT.md Part 19).

use std::time::Duration;

use dbased_commands::{
    Command, ConnectionId, DetailObject, DetailSection, DetailUnavailable, Details, ErrorKind,
    Event, PasswordSource, RequestId, TableName,
};

use super::test_support::{Harness, ScriptedConnector, failed_kind, terminal_request};

fn table() -> DetailObject {
    DetailObject::Relation(TableName {
        schema: "public".into(),
        name: "orders".into(),
    })
}

fn routine() -> DetailObject {
    DetailObject::Routine {
        schema: "public".into(),
        name: "total".into(),
        arguments: "order_id bigint".into(),
        procedure: false,
    }
}

fn load(
    request: u64,
    connection: ConnectionId,
    object: DetailObject,
    section: DetailSection,
) -> Command {
    Command::LoadDetails {
        request: RequestId(request),
        connection,
        object,
        section,
    }
}

async fn connected(details: Option<Details>) -> (Harness, ConnectionId) {
    let harness = Harness::with_connector(ScriptedConnector {
        details,
        ..ScriptedConnector::default()
    })
    .await;
    let id = harness.save(1, None, "db").await;
    harness.connect(2, id, PasswordSource::None).await;
    (harness, id)
}

/// Shuts the Core down so that a second terminal event would be seen too.
async fn only_answer(harness: Harness, command: Command, request: u64) -> Event {
    let mut events = harness.request(command, RequestId(request)).await;
    events.extend(harness.shut_down().await);
    events.retain(|event| terminal_request(event) == Some(RequestId(request)));
    assert_eq!(events.len(), 1, "{events:?}");
    events.remove(0)
}

#[tokio::test]
async fn the_answer_of_the_driver_is_one_event() {
    let details = Details::Indexes(Vec::new());
    let (harness, id) = connected(Some(details.clone())).await;

    let command = load(3, id, table(), DetailSection::Indexes);
    let event = only_answer(harness, command, 3).await;

    assert_eq!(
        event,
        Event::DetailsLoaded {
            request: RequestId(3),
            details,
        }
    );
}

#[tokio::test]
async fn a_driver_without_details_fails_the_request() {
    let (harness, id) = connected(None).await;

    let command = load(3, id, table(), DetailSection::Ddl);
    let event = only_answer(harness, command, 3).await;

    assert_eq!(failed_kind(&event), ErrorKind::NotImplemented);
}

#[tokio::test]
async fn the_lists_of_a_routine_are_not_applicable() {
    let (harness, id) = connected(None).await;

    let command = load(3, id, routine(), DetailSection::Keys);
    let event = only_answer(harness, command, 3).await;

    assert_eq!(
        event,
        Event::DetailsLoaded {
            request: RequestId(3),
            details: Details::Unavailable(DetailUnavailable::NotApplicable),
        }
    );
}

#[tokio::test]
async fn a_closed_connection_fails() {
    let harness = Harness::new().await;
    let id = harness.save(1, None, "db").await;

    let command = load(3, id, table(), DetailSection::Columns);
    let event = only_answer(harness, command, 3).await;

    assert_eq!(failed_kind(&event), ErrorKind::Connection);
}

#[tokio::test]
async fn an_unknown_connection_fails() {
    let harness = Harness::new().await;

    let command = load(3, ConnectionId(99), table(), DetailSection::Columns);
    let event = only_answer(harness, command, 3).await;

    assert_eq!(failed_kind(&event), ErrorKind::UnknownConnection);
}

#[tokio::test]
async fn details_asked_while_connecting_do_not_wait() {
    let harness = Harness::with_connector(ScriptedConnector {
        connect_delay: Duration::from_millis(200),
        ..ScriptedConnector::default()
    })
    .await;
    let id = harness.save(1, None, "db").await;
    harness
        .send(Command::Connect {
            request: RequestId(2),
            id,
            password: PasswordSource::None,
            ssh_secret: PasswordSource::Saved,
        })
        .await;
    harness
        .send(load(3, id, table(), DetailSection::Columns))
        .await;

    let events = harness.until_terminal(RequestId(3)).await;

    assert_eq!(failed_kind(events.last().unwrap()), ErrorKind::Connection);
    harness.shut_down().await;
}
