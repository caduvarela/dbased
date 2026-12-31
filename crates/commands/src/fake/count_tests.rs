use super::*;
use crate::{BrowseId, TableName};
use crate::{CellEdit, ChangeSet, CountOutcome, CountTarget, EditValue, KeyMode, RowChange};

const BROWSE: BrowseId = BrowseId(1);

fn connected() -> (FakeCore, ConnectionId) {
    let mut fake = FakeCore::new();
    let connection = fake.connections[0].id;
    fake.handle(Command::Connect {
        request: RequestId(1),
        id: connection,
        password: PasswordSource::None,
        ssh_secret: PasswordSource::Saved,
    });
    (fake, connection)
}

fn open(fake: &mut FakeCore, connection: ConnectionId, name: &str) -> Option<u64> {
    let events = fake.handle(Command::OpenBrowse {
        request: RequestId(2),
        browse: BROWSE,
        connection,
        table: TableName {
            schema: "public".to_string(),
            name: name.to_string(),
        },
        filter: None,
    });
    match events.as_slice() {
        [Event::BrowseOpened { info, .. }] => info.row_estimate,
        other => panic!("unexpected {other:?}"),
    }
}

fn count(fake: &mut FakeCore, request: u64, target: CountTarget) -> Vec<Event> {
    fake.handle(Command::CountRows {
        request: RequestId(request),
        target,
    })
}

fn rows_of(events: &[Event]) -> u64 {
    match events {
        [
            Event::RowsCounted {
                outcome: CountOutcome::Counted(count),
                ..
            },
        ] => count.rows,
        other => panic!("unexpected {other:?}"),
    }
}

fn statement(connection: ConnectionId, sql: &str) -> CountTarget {
    CountTarget::Statement {
        parameters: crate::Parameters::AsWritten,
        connection,
        tab: None,
        sql: sql.to_string(),
    }
}

#[test]
fn a_table_is_counted_without_its_staged_changes() {
    let (mut fake, connection) = connected();
    assert_eq!(open(&mut fake, connection, "users"), Some(500));
    fake.handle(Command::PreviewChanges {
        request: RequestId(3),
        browse: BROWSE,
        changes: ChangeSet {
            key: KeyMode::Identity,
            changes: vec![RowChange::Insert {
                cells: vec![CellEdit {
                    column: 1,
                    value: EditValue::Text("new@example.com".to_string()),
                }],
            }],
        },
    });
    let events = count(&mut fake, 4, CountTarget::Table { browse: BROWSE });
    assert_eq!(rows_of(&events), 500);
}

#[test]
fn a_view_has_no_estimate() {
    let (mut fake, connection) = connected();
    assert_eq!(open(&mut fake, connection, "active_users"), None);
}

#[test]
fn a_running_count_ends_when_cancelled_or_its_table_closes() {
    let (mut fake, connection) = connected();
    assert!(count(&mut fake, 3, statement(connection, "sleep")).is_empty());
    let cancelled = fake.handle(Command::CancelCount {
        request: RequestId(3),
    });
    let expected = |request| Event::RowsCounted {
        request: RequestId(request),
        outcome: CountOutcome::Cancelled,
    };
    assert_eq!(cancelled, vec![expected(3)]);

    open(&mut fake, connection, "sleep");
    assert!(count(&mut fake, 4, CountTarget::Table { browse: BROWSE }).is_empty());
    let closed = fake.handle(Command::CloseBrowse { browse: BROWSE });
    assert_eq!(closed, vec![expected(4)]);
}

#[test]
fn only_a_query_is_counted() {
    let (mut fake, connection) = connected();
    let events = count(&mut fake, 3, statement(connection, "select 40 -- all"));
    assert_eq!(rows_of(&events), 40);
    let refused = count(&mut fake, 4, statement(connection, "delete from users"));
    assert!(
        matches!(
            refused.as_slice(),
            [Event::RequestFailed { error, .. }] if error.kind == ErrorKind::Unsupported
        ),
        "{refused:?}"
    );
}
