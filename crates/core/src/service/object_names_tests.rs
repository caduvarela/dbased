//! `LoadObjectNames` through the service (docs/PROJECT.md 14.6).

use std::time::Duration;

use dbased_commands::{
    Command, ConnectionId, ErrorInfo, ErrorKind, Event, ObjectKind, ObjectName, ObjectNames,
    PasswordSource, RequestId, SchemaObjects,
};

use super::test_support::{Harness, ScriptedConnector, ScriptedNames, failed_kind};

fn load(request: u64, connection: ConnectionId) -> Command {
    Command::LoadObjectNames {
        request: RequestId(request),
        connection,
    }
}

async fn connected(names: ScriptedNames) -> (Harness, ConnectionId) {
    let harness = Harness::with_connector(ScriptedConnector {
        names,
        ..ScriptedConnector::default()
    })
    .await;
    let id = harness.save(1, None, "db").await;
    harness.connect(2, id, PasswordSource::None).await;
    (harness, id)
}

async fn answer(harness: &Harness, id: ConnectionId) -> Event {
    let mut events = harness.request(load(3, id), RequestId(3)).await;
    events.pop().unwrap()
}

#[tokio::test]
async fn the_answer_of_the_driver_is_one_event() {
    // A truncated answer whose routines failed is still a success.
    let names = ObjectNames {
        schemas: vec![SchemaObjects {
            schema: "public".into(),
            objects: vec![ObjectName {
                kind: ObjectKind::Table,
                name: "orders".into(),
            }],
        }],
        truncated: true,
        routines_error: Some(ErrorInfo {
            kind: ErrorKind::Database,
            message: "permission denied".into(),
            database: None,
            identity: None,
        }),
        search_path: vec!["public".into()],
    };
    let scripted = ScriptedNames {
        answer: names.clone(),
        ..ScriptedNames::default()
    };
    let limits_asked = scripted.limits_asked.clone();
    let (harness, id) = connected(scripted).await;

    let event = answer(&harness, id).await;

    assert_eq!(
        event,
        Event::ObjectNamesLoaded {
            request: RequestId(3),
            connection: id,
            names,
        }
    );
    assert_eq!(
        *limits_asked.lock().unwrap(),
        [dbased_commands::Limits::default().count(dbased_commands::LimitKey::IndexedObjects)]
    );
    harness.shut_down().await;
}

#[tokio::test]
async fn a_failing_driver_fails_the_request() {
    let (harness, id) = connected(ScriptedNames {
        fail: true,
        ..ScriptedNames::default()
    })
    .await;

    assert_eq!(
        failed_kind(&answer(&harness, id).await),
        ErrorKind::Connection
    );
    harness.shut_down().await;
}

#[tokio::test]
async fn a_closed_or_unknown_connection_fails() {
    let harness = Harness::new().await;
    let id = harness.save(1, None, "db").await;

    assert_eq!(
        failed_kind(&answer(&harness, id).await),
        ErrorKind::Connection
    );
    assert_eq!(
        failed_kind(&answer(&harness, ConnectionId(99)).await),
        ErrorKind::UnknownConnection
    );
    harness.shut_down().await;
}

#[tokio::test]
async fn names_asked_while_connecting_do_not_wait() {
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
    harness.send(load(3, id)).await;

    let events = harness.until_terminal(RequestId(3)).await;

    assert_eq!(failed_kind(events.last().unwrap()), ErrorKind::Connection);
    harness.shut_down().await;
}
