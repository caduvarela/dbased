//! Staging, preview and apply of a browse over `FakeCore` (docs/PROJECT.md 13.4 to 13.6).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use dbased_commands::{BrowseId, Command, ConnectionId, EditValue, RowChange, TableName};

use super::tests::Harness;
use crate::state::{NodeKey, RowRef, original_row};

const POSTGRES: ConnectionId = ConnectionId(1);

fn connected() -> Harness {
    let mut harness = Harness::new();
    let commands = harness.state.toggle_node(&NodeKey::Connection(POSTGRES));
    harness.run(commands);
    harness
}

fn open(harness: &mut Harness, schema: &str, name: &str) -> BrowseId {
    let table = TableName {
        schema: schema.to_string(),
        name: name.to_string(),
    };
    let (id, commands) = harness
        .state
        .open_browse(POSTGRES, table)
        .expect("the browse opens");
    harness.run(commands);
    id
}

fn text(value: &str) -> EditValue {
    EditValue::Text(value.to_string())
}

/// What `public.users` row 0 holds, as the grid would have fetched it.
fn first_user() -> Vec<Option<EditValue>> {
    original_row(&[
        dbased_commands::Value::Int(1),
        dbased_commands::Value::Text("user1@example.com".to_string()),
        dbased_commands::Value::Null,
    ])
}

fn stage_email(harness: &mut Harness, id: BrowseId, row: u64, value: &str) {
    harness
        .state
        .stage_loaded_cell(id, row, &first_user(), 1, text(value));
}

fn staged(harness: &Harness, id: BrowseId) -> usize {
    harness.state.staged_change_count(id)
}

#[test]
fn a_table_with_a_key_takes_edits_and_a_view_does_not() {
    let mut harness = connected();
    let users = open(&mut harness, "public", "users");
    let view = open(&mut harness, "public", "active_users");
    assert!(harness.state.browse_can_edit(users));
    assert!(!harness.state.browse_can_edit(view));

    harness
        .state
        .stage_loaded_cell(view, 0, &first_user(), 1, text("x"));
    assert_eq!(staged(&harness, view), 0);
}

#[test]
fn a_keyless_table_waits_for_the_all_columns_opt_in() {
    let mut harness = connected();
    let invoices = open(&mut harness, "sales", "invoices");
    assert!(!harness.state.browse_can_edit(invoices));
    assert!(
        harness
            .state
            .browse(invoices)
            .expect("browse")
            .offers_all_columns_key()
    );

    harness.state.enable_all_columns_key(invoices);
    assert!(harness.state.browse_can_edit(invoices));
    let (set, _) = {
        let browse = harness.state.browse(invoices).expect("browse");
        browse.staging.change_set(browse.key_mode())
    };
    assert_eq!(set.key, dbased_commands::KeyMode::AllColumns);
}

#[test]
fn the_opt_in_is_not_offered_to_a_table_with_a_key_or_a_view() {
    let mut harness = connected();
    let users = open(&mut harness, "public", "users");
    let view = open(&mut harness, "public", "active_users");
    harness.state.enable_all_columns_key(users);
    harness.state.enable_all_columns_key(view);
    assert!(!harness.state.browse(users).expect("browse").all_columns_key);
    assert!(!harness.state.browse(view).expect("browse").all_columns_key);
}

#[test]
fn a_generated_column_takes_no_edit() {
    let mut harness = connected();
    let orders = open(&mut harness, "public", "orders");
    harness
        .state
        .stage_loaded_cell(orders, 0, &first_user(), 0, text("9"));
    assert_eq!(staged(&harness, orders), 0);
    harness
        .state
        .stage_loaded_cell(orders, 0, &first_user(), 1, text("9"));
    assert_eq!(staged(&harness, orders), 1);
}

#[test]
fn applying_sends_the_canonical_change_set_and_reloads_on_commit() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");
    stage_email(&mut harness, id, 3, "new@example.com");
    harness.state.delete_browse_row(id, RowRef::Loaded(1));
    let row = harness.state.add_browse_row(id).expect("a new row");
    harness
        .state
        .stage_new_cell(id, row, 1, text("added@example.com"));

    let commands = harness.state.apply_browse_changes(id);
    let [Command::ApplyChanges { changes, .. }] = commands.as_slice() else {
        panic!("one ApplyChanges, got {commands:?}");
    };
    assert!(matches!(changes.changes[0], RowChange::Delete { row: 1 }));
    assert!(matches!(
        changes.changes[1],
        RowChange::Update { row: 3, .. }
    ));
    assert!(matches!(changes.changes[2], RowChange::Insert { .. }));
    assert!(harness.state.browse(id).expect("browse").is_applying());
    assert!(!harness.state.browse_can_edit(id));

    harness.run(commands);
    let browse = harness.state.browse(id).expect("browse");
    assert!(browse.staging.is_empty());
    assert!(!browse.is_busy());
    assert_eq!(browse.reloads, 1);
    assert_eq!(
        browse.status_line(),
        "Applied: 1 updated, 1 inserted, 1 deleted."
    );
}

#[test]
fn a_conflict_marks_the_row_keeps_the_staging_and_a_revert_clears_it() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");
    stage_email(&mut harness, id, 2, "fine@example.com");
    stage_email(&mut harness, id, 5, "conflict");

    let commands = harness.state.apply_browse_changes(id);
    harness.run(commands);
    let browse = harness.state.browse(id).expect("browse");
    assert_eq!(browse.staging.counts().updated, 2);
    assert_eq!(browse.reloads, 0);
    assert_eq!(
        browse.staging.mark_of(RowRef::Loaded(5)),
        Some("The row was deleted or changed since it was loaded.")
    );
    assert_eq!(browse.staging.mark_of(RowRef::Loaded(2)), None);
    assert!(browse.status_line().starts_with("Nothing was applied."));

    harness.state.revert_browse_row(id, RowRef::Loaded(5));
    let browse = harness.state.browse(id).expect("browse");
    assert_eq!(browse.staging.mark_of(RowRef::Loaded(5)), None);
    assert_eq!(browse.staging.counts().updated, 1);
}

#[test]
fn a_row_matching_several_rows_and_a_database_error_name_their_change() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");
    stage_email(&mut harness, id, 4, "duplicate");
    let commands = harness.state.apply_browse_changes(id);
    harness.run(commands);
    let browse = harness.state.browse(id).expect("browse");
    let message = browse.staging.mark_of(RowRef::Loaded(4)).expect("marked");
    assert!(message.starts_with("2 rows match"), "{message}");

    harness.state.revert_browse_row(id, RowRef::Loaded(4));
    stage_email(&mut harness, id, 6, "fail");
    let commands = harness.state.apply_browse_changes(id);
    harness.run(commands);
    let browse = harness.state.browse(id).expect("browse");
    assert!(browse.staging.mark_of(RowRef::Loaded(6)).is_some());
    assert_eq!(browse.staging.counts().updated, 1);
}

#[test]
fn a_preview_carries_the_core_sql_and_changes_nothing() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");
    stage_email(&mut harness, id, 2, "p@example.com");
    let commands = harness.state.preview_browse_changes(id);
    assert!(matches!(
        commands.as_slice(),
        [Command::PreviewChanges { .. }]
    ));
    harness.run(commands);
    let browse = harness.state.browse(id).expect("browse");
    assert!(browse.preview.is_some());
    assert!(!browse.is_busy());
    assert_eq!(browse.staging.counts().updated, 1);

    harness.state.dismiss_preview(id);
    assert!(harness.state.browse(id).expect("browse").preview.is_none());
}

#[test]
fn nothing_is_sent_without_changes_while_busy_or_disconnected() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");
    assert!(harness.state.apply_browse_changes(id).is_empty());
    assert!(harness.state.preview_browse_changes(id).is_empty());

    stage_email(&mut harness, id, 2, "p@example.com");
    let first = harness.state.apply_browse_changes(id);
    assert_eq!(first.len(), 1);
    assert!(harness.state.apply_browse_changes(id).is_empty());
    harness.state.discard_browse_changes(id);
    assert_eq!(staged(&harness, id), 1);
}

#[test]
fn discarding_drops_everything_staged() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");
    stage_email(&mut harness, id, 2, "p@example.com");
    harness.state.add_browse_row(id);
    harness.state.delete_browse_row(id, RowRef::Loaded(9));
    assert_eq!(staged(&harness, id), 3);
    harness.state.discard_browse_changes(id);
    assert_eq!(staged(&harness, id), 0);
}

#[test]
fn a_refresh_loads_afresh_and_forgets_staged_changes() {
    let mut harness = connected();
    let id = open(&mut harness, "public", "users");
    stage_email(&mut harness, id, 2, "p@example.com");
    let commands = harness.state.refresh_browse(id);
    harness.run(commands);
    assert_eq!(staged(&harness, id), 0);
}
