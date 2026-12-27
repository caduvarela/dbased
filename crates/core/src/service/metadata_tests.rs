//! Metadata requested while a connection is still opening (docs/PROJECT.md 11.2).

use std::time::Duration;

use dbased_commands::{
    Command, ConnectionId, ErrorKind, Event, ExecuteTarget, MetadataNode, PasswordSource,
    PasswordUpdate, RequestId, TabId,
};
use secrecy::SecretString;

use super::test_support::{Harness, ScriptedConnector, failed_kind, settings, terminal_request};

const CONNECT_DELAY: Duration = Duration::from_millis(200);

fn slow_connector() -> ScriptedConnector {
    ScriptedConnector {
        connect_delay: CONNECT_DELAY,
        ..ScriptedConnector::default()
    }
}

fn connect(request: u64, id: ConnectionId) -> Command {
    Command::Connect {
        request: RequestId(request),
        id,
        password: PasswordSource::None,
        ssh_secret: PasswordSource::Saved,
    }
}

fn load(request: u64, connection: ConnectionId) -> Command {
    Command::LoadChildren {
        request: RequestId(request),
        connection,
        node: MetadataNode::Connection,
    }
}

fn terminals(events: &[Event], request: u64) -> Vec<&Event> {
    events
        .iter()
        .filter(|event| terminal_request(event) == Some(RequestId(request)))
        .collect()
}

/// Sends the commands, waits until every listed request ended, then shuts the Core down so a
/// second terminal event of any of them would be seen too.
async fn run_to_end(harness: Harness, commands: Vec<Command>, requests: &[u64]) -> Vec<Event> {
    for command in commands {
        harness.send(command).await;
    }
    let mut events = Vec::new();
    while !requests
        .iter()
        .all(|request| !terminals(&events, *request).is_empty())
    {
        events.push(harness.next_event().await);
    }
    events.extend(harness.shut_down().await);
    for request in requests {
        assert_eq!(terminals(&events, *request).len(), 1, "{events:?}");
    }
    events
}

#[tokio::test]
async fn children_requested_while_connecting_load_once_connected() {
    let harness = Harness::with_connector(slow_connector()).await;
    let id = harness.save(1, None, "db").await;

    let commands = vec![connect(2, id), load(3, id), load(4, id)];
    let events = run_to_end(harness, commands, &[2, 3, 4]).await;

    for request in [3, 4] {
        assert!(
            matches!(
                terminals(&events, request)[0],
                Event::ChildrenLoaded { items, .. } if items.len() == 2
            ),
            "{events:?}"
        );
    }
    let position = |request: u64| {
        events
            .iter()
            .position(|event| terminal_request(event) == Some(RequestId(request)))
    };
    assert!(position(2) < position(3), "{events:?}");
}

#[tokio::test]
async fn children_waiting_for_a_failing_connect_fail_once_with_its_error() {
    let connector = ScriptedConnector {
        required_password: Some("another"),
        ..slow_connector()
    };
    let harness = Harness::with_connector(connector).await;
    let id = harness.save(1, None, "db").await;

    let commands = vec![connect(2, id), load(3, id)];
    let events = run_to_end(harness, commands, &[2, 3]).await;

    assert_eq!(
        failed_kind(terminals(&events, 3)[0]),
        ErrorKind::Authentication
    );
}

#[tokio::test]
async fn children_requested_while_an_execute_connects_wait_for_it() {
    let harness = Harness::with_connector(slow_connector()).await;
    let id = harness.save(1, None, "db").await;
    harness
        .send(Command::OpenTab {
            tab: TabId(1),
            connection: id,
        })
        .await;
    // @NOTE: the saved-password source of an auto-connect needs a stored secret.
    harness
        .request(
            Command::SaveConnection {
                request: RequestId(4),
                id: Some(id),
                settings: settings("db"),
                password: PasswordUpdate::Save(SecretString::from("secret")),
                ssh_secret: PasswordUpdate::Keep,
                folder: None,
            },
            RequestId(4),
        )
        .await;

    let execute = Command::Execute {
        parameters: dbased_commands::Parameters::AsWritten,
        request: RequestId(2),
        tab: TabId(1),
        script: "select 1".into(),
        target: ExecuteTarget::All,
        confirmed: false,
    };
    let events = run_to_end(harness, vec![execute, load(3, id)], &[2, 3]).await;

    assert!(matches!(
        terminals(&events, 3)[0],
        Event::ChildrenLoaded { .. }
    ));
}

#[tokio::test]
async fn deleting_a_connecting_connection_fails_its_waiting_children() {
    let harness = Harness::with_connector(slow_connector()).await;
    let id = harness.save(1, None, "db").await;
    let delete = Command::DeleteConnection {
        request: RequestId(4),
        id,
    };

    let commands = vec![connect(2, id), load(3, id), delete];
    let events = run_to_end(harness, commands, &[2, 3, 4]).await;

    assert_eq!(
        failed_kind(terminals(&events, 3)[0]),
        ErrorKind::UnknownConnection
    );
}

#[tokio::test]
async fn shutting_down_while_connecting_fails_the_waiting_children() {
    let harness = Harness::with_connector(slow_connector()).await;
    let id = harness.save(1, None, "db").await;
    harness.send(connect(2, id)).await;
    harness.send(load(3, id)).await;

    let events = harness.shut_down().await;

    assert_eq!(terminals(&events, 3).len(), 1, "{events:?}");
    assert_eq!(failed_kind(terminals(&events, 3)[0]), ErrorKind::Connection);
}

#[tokio::test]
async fn a_panicking_connect_fails_the_waiting_children() {
    let connector = ScriptedConnector {
        panic_on_connect: true,
        ..slow_connector()
    };
    let harness = Harness::with_connector(connector).await;
    let id = harness.save(1, None, "db").await;

    let commands = vec![connect(2, id), load(3, id)];
    let events = run_to_end(harness, commands, &[2, 3]).await;

    assert_eq!(failed_kind(terminals(&events, 3)[0]), ErrorKind::Internal);
}
