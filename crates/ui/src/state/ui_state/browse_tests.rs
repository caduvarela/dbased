use dbased_commands::{
    BrowseEnd, BrowseId, Command, ConnectionId, ErrorInfo, ErrorKind, Event, RequestId, TableName,
};

use super::tests::Harness;
use crate::state::NodeKey;

const POSTGRES: ConnectionId = ConnectionId(1);

fn table(schema: &str, name: &str) -> TableName {
    TableName {
        schema: schema.to_string(),
        name: name.to_string(),
    }
}

/// Connects Postgres by expanding it, the way the explorer does.
fn connected() -> Harness {
    let mut harness = Harness::new();
    let commands = harness.state.toggle_node(&NodeKey::Connection(POSTGRES));
    harness.run(commands);
    harness
}

fn open(harness: &mut Harness, schema: &str, name: &str) -> BrowseId {
    let (id, commands) = harness
        .state
        .open_browse(POSTGRES, table(schema, name))
        .expect("the browse opens");
    harness.run(commands);
    id
}

fn failure(request: RequestId, kind: ErrorKind) -> Event {
    Event::RequestFailed {
        request,
        error: ErrorInfo {
            kind,
            message: "boom".to_string(),
            database: None,
            identity: None,
        },
    }
}

#[test]
fn opening_a_table_loads_the_first_portion() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");
    let browse = harness.state.browse(id).expect("browse");
    assert_eq!(browse.title(), "public.users");
    assert_eq!(browse.row_count(), 200);
    assert!(!browse.is_busy());
    assert_eq!(
        browse.loaded.map(|rows| rows.end),
        Some(BrowseEnd::MoreAvailable)
    );
    assert_eq!(harness.state.browses.active(), Some(id));
}

#[test]
fn opening_it_again_focuses_the_same_browse_without_a_command() {
    let mut harness = connected();
    let first = open(&mut harness, "public", "users");
    let (second, commands) = harness
        .state
        .open_browse(POSTGRES, table("public", "users"))
        .expect("found");
    assert_eq!(first, second);
    assert!(commands.is_empty());
    assert_eq!(harness.state.browses.iter().count(), 1);
}

#[test]
fn another_table_gets_its_own_browse() {
    let mut harness = connected();
    let users = open(&mut harness, "public", "users");
    let orders = open(&mut harness, "public", "orders");
    assert_ne!(users, orders);
    assert_eq!(harness.state.browses.active(), Some(orders));
}

#[test]
fn a_closed_connection_cannot_open_a_table() {
    let mut harness = Harness::new();
    let opened = harness
        .state
        .open_browse(POSTGRES, table("public", "users"));
    assert!(opened.is_none());
    assert_eq!(
        harness.state.notice.as_deref(),
        Some("Connect first to open a table.")
    );
}

#[test]
fn loading_more_appends_portions_until_the_table_ends() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");
    for expected in [400, 500] {
        let commands = harness.state.load_more_browse(id);
        assert_eq!(commands.len(), 1);
        harness.run(commands);
        assert_eq!(
            harness.state.browse(id).expect("browse").row_count(),
            expected
        );
    }
    let browse = harness.state.browse(id).expect("browse");
    assert_eq!(
        browse.loaded.map(|rows| rows.end),
        Some(BrowseEnd::EndOfTable)
    );
    assert!(harness.state.load_more_browse(id).is_empty());
}

#[test]
fn only_one_portion_is_asked_for_at_a_time() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "sleep");
    let commands = harness.state.load_more_browse(id);
    assert!(matches!(commands.as_slice(), [Command::BrowseMore { .. }]));
    harness.run(commands);
    assert!(harness.state.browse(id).expect("browse").is_busy());
    assert!(!harness.state.browse_wants_more(id));
    assert!(harness.state.load_more_browse(id).is_empty());
}

#[test]
fn a_busy_answer_frees_the_browse_without_a_notice() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "sleep");
    let commands = harness.state.load_more_browse(id);
    let Some(Command::BrowseMore { request, .. }) = commands.first().cloned() else {
        panic!("a BrowseMore is sent");
    };
    harness.state.apply(failure(request, ErrorKind::BrowseBusy));
    let browse = harness.state.browse(id).expect("browse");
    assert!(!browse.is_busy());
    assert_eq!(browse.failure, None);
    assert_eq!(harness.state.notice, None);
    assert!(harness.state.browse_wants_more(id));
}

#[test]
fn a_failure_is_shown_in_the_status_and_as_a_notice() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");
    let commands = harness.state.load_more_browse(id);
    let Some(Command::BrowseMore { request, .. }) = commands.first().cloned() else {
        panic!("a BrowseMore is sent");
    };
    harness.state.apply(failure(request, ErrorKind::Connection));
    let browse = harness.state.browse(id).expect("browse");
    assert_eq!(browse.status_line(), "Could not load more rows: boom");
    assert_eq!(harness.state.notice.as_deref(), Some("public.users: boom"));
    // @NOTE: The rows already loaded stay, and a later scroll tries again.
    assert_eq!(browse.row_count(), 200);
    assert!(harness.state.browse_wants_more(id));
}

#[test]
fn a_table_that_did_not_open_is_asked_for_again() {
    let mut harness = connected();
    let (id, commands) = harness
        .state
        .open_browse(POSTGRES, table("public", "nowhere"))
        .expect("tracked");
    harness.run(commands);
    let browse = harness.state.browse(id).expect("browse");
    assert!(browse.failure.is_some());
    assert!(browse.info.is_none());

    let (again, commands) = harness
        .state
        .open_browse(POSTGRES, table("public", "nowhere"))
        .expect("tracked");
    assert_eq!(again, id);
    assert!(matches!(commands.as_slice(), [Command::OpenBrowse { .. }]));
}

#[test]
fn closing_sends_close_browse_and_forgets_the_answer_still_due() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "sleep");
    let commands = harness.state.load_more_browse(id);
    harness.run(commands);
    let commands = harness.state.close_browse(id);
    assert!(matches!(commands.as_slice(), [Command::CloseBrowse { browse }] if *browse == id));
    harness.run(commands);
    // @NOTE: The Core ended the sleeping request as failed; that must not become a notice.
    assert_eq!(harness.state.notice, None);
    assert!(harness.state.browse(id).is_none());
    assert!(harness.state.close_browse(id).is_empty());
}

#[test]
fn refreshing_reloads_from_the_start() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");
    let commands = harness.state.load_more_browse(id);
    harness.run(commands);
    assert_eq!(harness.state.browse(id).expect("browse").row_count(), 400);

    let commands = harness.state.refresh_browse(id);
    assert!(matches!(commands.as_slice(), [Command::OpenBrowse { .. }]));
    assert!(harness.state.refresh_browse(id).is_empty());
    harness.run(commands);
    assert_eq!(harness.state.browse(id).expect("browse").row_count(), 200);
}

#[test]
fn deleting_the_connection_closes_its_browses() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");
    let commands = harness.state.delete_connection(POSTGRES);
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, Command::CloseBrowse { browse } if *browse == id))
    );
    assert!(harness.state.browse(id).is_none());
}

#[test]
fn a_disconnect_keeps_the_rows_but_stops_asking_for_more() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");
    let commands = harness.state.disconnect(POSTGRES);
    harness.run(commands);
    let browse = harness.state.browse(id).expect("browse");
    assert_eq!(browse.row_count(), 200);
    assert!(!harness.state.browse_wants_more(id));
    assert!(harness.state.load_more_browse(id).is_empty());
}

#[test]
fn a_core_side_close_removes_the_browse() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");
    harness.state.apply(Event::BrowseClosed { browse: id });
    assert!(harness.state.browse(id).is_none());
}

#[test]
fn a_stale_browse_keeps_its_rows_and_takes_no_edit() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");

    harness.state.apply(Event::BrowseStale { browse: id });

    let browse = harness.state.browse(id).expect("browse");
    assert_eq!(browse.row_count(), 200);
    assert!(!harness.state.browse_can_edit(id));
    assert!(!harness.state.browse_wants_more(id));
    let reason = harness
        .state
        .browse(id)
        .and_then(|browse| browse.read_only_reason());
    assert!(reason.is_some_and(|reason| reason.contains("Refresh")));

    let commands = harness.state.refresh_browse(id);
    harness.run(commands);
    assert!(harness.state.browse_can_edit(id));
}

#[test]
fn an_unknown_outcome_keeps_the_staged_edits_until_a_refresh() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");
    harness.state.stage_loaded_cell(
        id,
        0,
        &[],
        1,
        dbased_commands::EditValue::Text("lost".to_string()),
    );

    let commands = harness.state.apply_browse_changes(id);
    harness.run(commands);

    assert_eq!(harness.state.staged_change_count(id), 1);
    assert!(harness.state.apply_browse_changes(id).is_empty());
    let browse = harness.state.browse(id).expect("browse");
    assert!(browse.status_line().contains("unknown"));

    let commands = harness.state.refresh_browse(id);
    harness.run(commands);
    assert_eq!(harness.state.staged_change_count(id), 0);
    assert!(harness.state.browse_can_edit(id));
}

#[test]
fn an_insert_that_wrote_no_row_is_not_called_a_conflict() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");
    let row = harness.state.add_browse_row(id).expect("a new row");
    harness.state.stage_new_cell(
        id,
        row,
        1,
        dbased_commands::EditValue::Text("conflict".to_string()),
    );

    let commands = harness.state.apply_browse_changes(id);
    harness.run(commands);

    let status = harness.state.browse(id).expect("browse").status_line();
    assert!(status.contains("did not insert"), "{status}");
}
