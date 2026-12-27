use super::FakeCore;
use super::contract::check_one_terminal;
use crate::{
    Command, ConnectionId, ErrorKind, Event, ExecuteTarget, MetadataNode, ObjectKind, ObjectNames,
    PasswordSource, RequestId, TabId,
};

const POSTGRES: ConnectionId = ConnectionId(1);
const SQLITE: ConnectionId = ConnectionId(3);

fn connect(core: &mut FakeCore, connection: ConnectionId) {
    core.handle(Command::Connect {
        request: RequestId(1),
        id: connection,
        password: PasswordSource::Saved,
        ssh_secret: PasswordSource::Saved,
    });
}

/// The only event of one `LoadObjectNames`.
fn load(core: &mut FakeCore, connection: ConnectionId) -> Event {
    let request = RequestId(2);
    let mut events = core.handle(Command::LoadObjectNames {
        request,
        connection,
    });
    check_one_terminal(&events, request).unwrap();
    assert_eq!(events.len(), 1, "{events:?}");
    events.remove(0)
}

fn names(core: &mut FakeCore, connection: ConnectionId) -> ObjectNames {
    match load(core, connection) {
        Event::ObjectNamesLoaded {
            connection: loaded,
            names,
            ..
        } => {
            assert_eq!(loaded, connection);
            names
        }
        other => panic!("expected ObjectNamesLoaded, got {other:?}"),
    }
}

fn entries(names: &ObjectNames, schema: &str) -> Vec<(ObjectKind, String)> {
    names
        .schemas
        .iter()
        .find(|known| known.schema == schema)
        .map(|known| {
            known
                .objects
                .iter()
                .map(|object| (object.kind, object.name.clone()))
                .collect()
        })
        .unwrap_or_default()
}

fn entry(kind: ObjectKind, name: &str) -> (ObjectKind, String) {
    (kind, name.to_owned())
}

fn failure(event: Event) -> ErrorKind {
    match event {
        Event::RequestFailed { error, .. } => error.kind,
        other => panic!("expected RequestFailed, got {other:?}"),
    }
}

#[test]
fn names_come_from_the_catalog_with_overloads_as_one() {
    let mut core = FakeCore::new();
    connect(&mut core, POSTGRES);

    let names = names(&mut core, POSTGRES);

    assert!(!names.truncated);
    assert_eq!(names.routines_error, None);
    assert_eq!(
        entries(&names, "public"),
        [
            entry(ObjectKind::Table, "orders"),
            entry(ObjectKind::Table, "users"),
            entry(ObjectKind::View, "active_users"),
            entry(ObjectKind::Function, "order_total"),
            entry(ObjectKind::Procedure, "archive_orders"),
        ]
    );
    assert_eq!(
        entries(&names, "sales"),
        [entry(ObjectKind::Table, "invoices")]
    );
}

#[test]
fn tables_created_and_dropped_by_scripts_are_reflected() {
    let mut core = FakeCore::new();
    connect(&mut core, POSTGRES);
    core.handle(Command::OpenTab {
        tab: TabId(1),
        connection: POSTGRES,
    });
    core.handle(Command::Execute {
        parameters: crate::Parameters::AsWritten,
        request: RequestId(3),
        tab: TabId(1),
        script: "create table audit; drop table sales.invoices".into(),
        target: ExecuteTarget::All,
        confirmed: false,
    });

    let names = names(&mut core, POSTGRES);

    assert!(entries(&names, "public").contains(&entry(ObjectKind::Table, "audit")));
    assert_eq!(entries(&names, "sales"), []);
}

#[test]
fn a_connection_that_is_not_open_or_unknown_fails() {
    let mut core = FakeCore::new();

    assert_eq!(failure(load(&mut core, POSTGRES)), ErrorKind::Connection);
    assert_eq!(
        failure(load(&mut core, ConnectionId(99))),
        ErrorKind::UnknownConnection
    );
}

#[test]
fn generated_tables_show_in_the_explorer_and_the_names() {
    let mut core = FakeCore::with_generated_tables(3);
    connect(&mut core, POSTGRES);

    let loaded = core.handle(Command::LoadChildren {
        request: RequestId(3),
        connection: POSTGRES,
        node: MetadataNode::Schema {
            schema: "generated".into(),
        },
    });
    let names = names(&mut core, POSTGRES);

    assert!(
        matches!(&loaded[..], [Event::ChildrenLoaded { items, .. }] if items.len() == 3),
        "{loaded:?}"
    );
    assert_eq!(entries(&names, "generated").len(), 3);
    assert!(!names.truncated);
}

#[test]
fn generated_tables_past_the_cap_are_truncated() {
    let mut core = FakeCore::with_generated_tables(default_limit());
    connect(&mut core, POSTGRES);

    let names = names(&mut core, POSTGRES);

    let total: usize = names
        .schemas
        .iter()
        .map(|schema| schema.objects.len())
        .sum();
    assert_eq!(total, default_limit());
    assert!(names.truncated);
}

#[test]
fn the_sqlite_connection_gets_no_generated_schema() {
    let mut core = FakeCore::with_generated_tables(3);
    connect(&mut core, SQLITE);

    let names = names(&mut core, SQLITE);

    assert_eq!(names.schemas.len(), 1);
    assert_eq!(
        entries(&names, "main"),
        [
            entry(ObjectKind::Table, "notes"),
            entry(ObjectKind::View, "recent_notes"),
        ]
    );
}

#[test]
fn a_failing_connection_answers_with_a_failure() {
    let mut core = FakeCore::with_failing_object_names(POSTGRES);
    connect(&mut core, POSTGRES);
    connect(&mut core, SQLITE);

    assert_eq!(failure(load(&mut core, POSTGRES)), ErrorKind::Database);
    assert!(!names(&mut core, SQLITE).schemas.is_empty());
}

fn default_limit() -> usize {
    crate::Limits::default().count(crate::LimitKey::IndexedObjects)
}
