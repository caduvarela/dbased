use std::sync::Arc;

use dbased_commands::{
    Command, ConnectionId, ConnectionState, ErrorInfo, ErrorKind, Event, ObjectNames, RequestId,
};

use super::{UiState, tests::Harness};
use crate::state::name_index::NameIndex;

const POSTGRES: ConnectionId = ConnectionId(1);

fn connected() -> Harness {
    let mut harness = Harness::new();
    let commands = harness.state.connect(POSTGRES);
    harness.run(commands);
    harness
}

fn request_of(command: Option<Command>) -> RequestId {
    match command {
        Some(Command::LoadObjectNames { request, .. }) => request,
        other => panic!("expected a load of names, got {other:?}"),
    }
}

fn install(state: &mut UiState, request: RequestId) -> bool {
    let index = Arc::new(NameIndex::build(ObjectNames::default()));
    state.install_name_index(POSTGRES, request, index)
}

fn failure(request: RequestId) -> Event {
    Event::RequestFailed {
        request,
        error: ErrorInfo {
            kind: ErrorKind::Database,
            message: "no".to_string(),
            database: None,
            identity: None,
        },
    }
}

#[test]
fn a_disconnected_connection_is_not_loaded() {
    let mut harness = Harness::new();

    assert!(harness.state.load_object_names(POSTGRES).is_none());
}

#[test]
fn one_load_is_in_flight_and_a_fresh_index_needs_none() {
    let mut state = connected().state;
    let request = request_of(state.load_object_names(POSTGRES));
    assert!(state.load_object_names(POSTGRES).is_none());

    assert!(install(&mut state, request));

    assert!(state.names.index(POSTGRES).is_some());
    assert!(state.load_object_names(POSTGRES).is_none());
}

#[test]
fn an_invalidation_keeps_the_index_and_asks_again() {
    let mut state = connected().state;
    let request = request_of(state.load_object_names(POSTGRES));
    install(&mut state, request);

    state.apply(Event::MetadataInvalidated {
        connection: POSTGRES,
    });

    assert!(state.names.index(POSTGRES).is_some());
    assert!(state.load_object_names(POSTGRES).is_some());
}

#[test]
fn an_answer_overtaken_by_an_invalidation_is_used_and_stays_stale() {
    let mut state = connected().state;
    let request = request_of(state.load_object_names(POSTGRES));
    state.apply(Event::MetadataInvalidated {
        connection: POSTGRES,
    });

    assert!(install(&mut state, request));

    assert!(state.names.index(POSTGRES).is_some());
    assert!(state.load_object_names(POSTGRES).is_some());
}

#[test]
fn a_failed_load_is_remembered_and_raises_no_notice() {
    let mut state = connected().state;
    let request = request_of(state.load_object_names(POSTGRES));

    state.apply(failure(request));

    assert!(state.names.error(POSTGRES).is_some());
    assert_eq!(state.notice, None);
    assert!(state.load_object_names(POSTGRES).is_some());
    assert!(state.names.error(POSTGRES).is_none());
}

#[test]
fn disconnecting_drops_the_index_and_ignores_the_late_answer() {
    let mut state = connected().state;
    let request = request_of(state.load_object_names(POSTGRES));

    state.apply(Event::ConnectionStateChanged {
        id: POSTGRES,
        state: ConnectionState::Disconnected,
    });

    assert!(!install(&mut state, request));
    assert!(state.names.index(POSTGRES).is_none());
}
