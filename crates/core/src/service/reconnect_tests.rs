//! What is asked for on a connection whose tunnel dropped (docs/PROJECT.md 28.6, Part 31).

use std::sync::atomic::Ordering;

use dbased_commands::{Command, ConnectionState, ErrorKind, Event, MetadataNode, RequestId};

use super::test_support::failed_kind;
use super::tunnel_tests::{Dropped, losses, open_with_a_transaction};

async fn dropped() -> Dropped {
    let dropped = open_with_a_transaction().await;
    dropped.cable.send_replace(true);
    let mut seen = Vec::new();
    while losses(&seen) == 0 {
        seen.push(dropped.harness.next_event().await);
    }
    dropped
}

fn children(dropped: &Dropped, request: u64) -> Command {
    Command::LoadChildren {
        request: RequestId(request),
        connection: dropped.id,
        node: MetadataNode::Connection,
    }
}

fn connects(dropped: &Dropped) -> usize {
    dropped.harness.connector.connects.load(Ordering::SeqCst)
}

#[tokio::test]
async fn expanding_after_a_drop_reconnects_once_for_all_that_waits() {
    let dropped = dropped().await;
    dropped.cable.send_replace(false);

    dropped.harness.send(children(&dropped, 10)).await;
    dropped.harness.send(children(&dropped, 11)).await;
    let mut loaded = Vec::new();
    while loaded.len() < 2 {
        if let Event::ChildrenLoaded { request, .. } = dropped.harness.next_event().await {
            loaded.push(request.0);
        }
    }

    loaded.sort_unstable();
    assert_eq!(loaded, [10, 11]);
    assert_eq!(connects(&dropped), 2);
}

#[tokio::test]
async fn what_the_app_asks_by_itself_does_not_reconnect() {
    let dropped = dropped().await;
    dropped.cable.send_replace(false);
    let names = Command::LoadObjectNames {
        request: RequestId(10),
        connection: dropped.id,
    };

    let events = dropped.harness.request(names, RequestId(10)).await;

    assert!(matches!(events.last(), Some(Event::RequestFailed { .. })));
    assert_eq!(connects(&dropped), 1);
}

#[tokio::test]
async fn a_disconnect_ends_the_wish_to_reconnect() {
    let dropped = dropped().await;
    let disconnect = Command::Disconnect {
        request: RequestId(9),
        id: dropped.id,
    };
    dropped.harness.request(disconnect, RequestId(9)).await;

    let events = dropped
        .harness
        .request(children(&dropped, 10), RequestId(10))
        .await;

    let failed = failed_kind(events.last().unwrap());
    assert_ne!(failed, ErrorKind::PasswordRequired);
    assert_eq!(connects(&dropped), 1);
}

#[tokio::test]
async fn a_reconnect_that_fails_ends_what_waited_for_it() {
    let dropped = dropped().await;
    dropped
        .harness
        .connector
        .refuse
        .store(true, Ordering::SeqCst);

    let events = dropped
        .harness
        .request(children(&dropped, 10), RequestId(10))
        .await;

    assert!(events.contains(&Event::ConnectionStateChanged {
        id: dropped.id,
        state: ConnectionState::Connecting,
    }));
    failed_kind(events.last().unwrap());
}
