use super::FakeCore;
use super::contract::{check_one_terminal, event_shape};
use crate::{
    Command, ConnectionId, DdlGap, DdlOrigin, DetailLimit, DetailObject, DetailSection,
    DetailUnavailable, Details, ErrorKind, Event, ExecuteTarget, KeyKind, PasswordSource,
    RequestId, TabId, TableName,
};

const POSTGRES: ConnectionId = ConnectionId(1);
const MYSQL: ConnectionId = ConnectionId(2);
const SQLITE: ConnectionId = ConnectionId(3);
const TAB: TabId = TabId(1);
const REQUEST: RequestId = RequestId(2);
const SECTIONS: [DetailSection; 5] = [
    DetailSection::Columns,
    DetailSection::Indexes,
    DetailSection::Keys,
    DetailSection::Triggers,
    DetailSection::Ddl,
];

fn connected(mut core: FakeCore, connection: ConnectionId) -> FakeCore {
    core.handle(Command::Connect {
        request: RequestId(1),
        id: connection,
        password: PasswordSource::Saved,
        ssh_secret: PasswordSource::Saved,
    });
    core.handle(Command::OpenTab {
        tab: TAB,
        connection,
    });
    core
}

fn fake(connection: ConnectionId) -> FakeCore {
    connected(FakeCore::new(), connection)
}

fn relation(schema: &str, name: &str) -> DetailObject {
    DetailObject::Relation(TableName {
        schema: schema.to_owned(),
        name: name.to_owned(),
    })
}

fn routine(arguments: &str) -> DetailObject {
    DetailObject::Routine {
        schema: "public".to_owned(),
        name: "order_total".to_owned(),
        arguments: arguments.to_owned(),
        procedure: false,
    }
}

fn send(
    core: &mut FakeCore,
    connection: ConnectionId,
    object: &DetailObject,
    section: DetailSection,
) -> Vec<Event> {
    core.handle(Command::LoadDetails {
        request: REQUEST,
        connection,
        object: object.clone(),
        section,
    })
}

/// The only event of one `LoadDetails`.
fn load(
    core: &mut FakeCore,
    connection: ConnectionId,
    object: &DetailObject,
    section: DetailSection,
) -> Event {
    let mut events = send(core, connection, object, section);
    check_one_terminal(&events, REQUEST).unwrap();
    assert_eq!(events.len(), 1, "{events:?}");
    events.remove(0)
}

fn details(
    core: &mut FakeCore,
    connection: ConnectionId,
    object: &DetailObject,
    section: DetailSection,
) -> Details {
    match load(core, connection, object, section) {
        Event::DetailsLoaded { details, .. } => details,
        other => panic!("expected DetailsLoaded, got {other:?}"),
    }
}

fn failure(event: &Event) -> ErrorKind {
    match event {
        Event::RequestFailed { error, .. } => error.kind.clone(),
        other => panic!("expected RequestFailed, got {other:?}"),
    }
}

fn run(core: &mut FakeCore, script: &str) {
    core.handle(Command::Execute {
        parameters: crate::Parameters::AsWritten,
        request: RequestId(3),
        tab: TAB,
        script: script.to_owned(),
        target: ExecuteTarget::All,
        confirmed: false,
    });
}

#[test]
fn users_is_complete_and_referenced_by_orders() {
    let mut core = fake(POSTGRES);
    let users = relation("public", "users");

    let Details::Columns { columns, .. } =
        details(&mut core, POSTGRES, &users, DetailSection::Columns)
    else {
        panic!("expected columns");
    };
    assert_eq!(columns.len(), 3);
    assert!(columns[0].primary_key);
    let Details::Indexes(indexes) = details(&mut core, POSTGRES, &users, DetailSection::Indexes)
    else {
        panic!("expected indexes");
    };
    assert!(!indexes.is_empty());
    let Details::Keys {
        own,
        referenced_by,
        limits,
    } = details(&mut core, POSTGRES, &users, DetailSection::Keys)
    else {
        panic!("expected keys");
    };
    assert_eq!(own[0].kind, KeyKind::Primary);
    assert_eq!(referenced_by[0].table.name, "orders");
    assert!(limits.is_empty());
    let Details::Triggers(triggers) = details(&mut core, POSTGRES, &users, DetailSection::Triggers)
    else {
        panic!("expected triggers");
    };
    assert_eq!(triggers.len(), 1);
    let Details::Ddl(ddl) = details(&mut core, POSTGRES, &users, DetailSection::Ddl) else {
        panic!("expected DDL");
    };
    assert_eq!(ddl.origin, DdlOrigin::Rebuilt);
    assert!(ddl.gaps.is_empty());
    assert!(!ddl.sql.contains("INCOMPLETE"));
}

#[test]
fn orders_has_a_foreign_key_to_users() {
    let mut core = fake(POSTGRES);

    let orders = relation("public", "orders");
    let Details::Keys { own, .. } = details(&mut core, POSTGRES, &orders, DetailSection::Keys)
    else {
        panic!("expected keys");
    };

    assert!(own.iter().any(|key| matches!(
        &key.kind,
        KeyKind::Foreign { target, .. } if target.name == "users"
    )));
}

#[test]
fn invoices_has_an_invalid_index_and_an_incomplete_ddl() {
    let mut core = fake(POSTGRES);
    let invoices = relation("sales", "invoices");

    let Details::Ddl(ddl) = details(&mut core, POSTGRES, &invoices, DetailSection::Ddl) else {
        panic!("expected DDL");
    };

    assert!(matches!(ddl.gaps.as_slice(), [DdlGap::InvalidIndex { .. }]));
    assert!(ddl.sql.starts_with("-- INCOMPLETE: "), "{}", ddl.sql);
}

#[test]
fn mysql_hides_the_triggers_of_invoices() {
    let mut core = fake(MYSQL);
    let invoices = relation("sales", "invoices");

    assert_eq!(
        details(&mut core, MYSQL, &invoices, DetailSection::Triggers),
        Details::Unavailable(DetailUnavailable::TriggersHidden)
    );
    let Details::Ddl(ddl) = details(&mut core, MYSQL, &invoices, DetailSection::Ddl) else {
        panic!("expected DDL");
    };
    assert_eq!(ddl.gaps, [DdlGap::TriggersHidden]);
    assert_eq!(ddl.origin, DdlOrigin::Server);
}

#[test]
fn a_view_has_no_keys_but_has_a_ddl() {
    let mut core = fake(POSTGRES);
    let view = relation("public", "active_users");

    assert_eq!(
        details(&mut core, POSTGRES, &view, DetailSection::Keys),
        Details::Unavailable(DetailUnavailable::NotApplicable)
    );
    let ddl = details(&mut core, POSTGRES, &view, DetailSection::Ddl);
    assert!(matches!(ddl, Details::Ddl(ddl) if ddl.sql.starts_with("CREATE VIEW")));
}

#[test]
fn overloads_have_different_sources_and_only_a_ddl() {
    let mut core = fake(POSTGRES);
    let one = routine("order_id bigint");
    let two = routine("order_id bigint, currency text");

    let first = details(&mut core, POSTGRES, &one, DetailSection::Ddl);
    let second = details(&mut core, POSTGRES, &two, DetailSection::Ddl);

    assert!(matches!(first, Details::Ddl(_)));
    assert!(matches!(second, Details::Ddl(_)));
    assert_ne!(first, second);
    assert_eq!(
        details(&mut core, POSTGRES, &one, DetailSection::Columns),
        Details::Unavailable(DetailUnavailable::NotApplicable)
    );
    let missing = load(&mut core, POSTGRES, &routine("x int"), DetailSection::Ddl);
    assert_eq!(failure(&missing), ErrorKind::Database);
}

#[test]
fn sqlite_notes_is_as_typed_and_says_its_limits() {
    let mut core = fake(SQLITE);
    let notes = relation("main", "notes");

    let Details::Keys { limits, .. } = details(&mut core, SQLITE, &notes, DetailSection::Keys)
    else {
        panic!("expected keys");
    };
    assert_eq!(limits, [DetailLimit::ChecksOnlyInDdl]);
    let Details::Ddl(ddl) = details(&mut core, SQLITE, &notes, DetailSection::Ddl) else {
        panic!("expected DDL");
    };
    assert_eq!(ddl.origin, DdlOrigin::AsTyped);
}

#[test]
fn a_created_table_is_found_and_a_dropped_one_fails() {
    let mut core = fake(POSTGRES);
    let audit = relation("public", "audit");
    let users = relation("public", "users");

    let before = load(&mut core, POSTGRES, &audit, DetailSection::Columns);
    assert_eq!(failure(&before), ErrorKind::Database);

    run(&mut core, "create table audit (id integer)");
    for section in SECTIONS {
        details(&mut core, POSTGRES, &audit, section);
    }

    run(&mut core, "drop table audit; drop table public.orders");
    let after = load(&mut core, POSTGRES, &audit, DetailSection::Ddl);
    assert_eq!(failure(&after), ErrorKind::Database);
    let Details::Keys { referenced_by, .. } =
        details(&mut core, POSTGRES, &users, DetailSection::Keys)
    else {
        panic!("expected keys");
    };
    assert!(referenced_by.is_empty());
}

#[test]
fn sleep_answers_only_when_the_connection_closes() {
    let disconnect = Command::Disconnect {
        request: RequestId(4),
        id: POSTGRES,
    };
    let delete = Command::DeleteConnection {
        request: RequestId(4),
        id: POSTGRES,
    };
    for close in [disconnect, delete] {
        let mut core = fake(POSTGRES);
        let sleep = relation("public", "sleep");
        assert!(send(&mut core, POSTGRES, &sleep, DetailSection::Columns).is_empty());

        let events = core.handle(close);

        let ended: Vec<&Event> = events
            .iter()
            .filter(|event| event_shape(event) == "RequestFailed(Connection)")
            .collect();
        assert_eq!(ended.len(), 1, "{events:?}");
        check_one_terminal(std::slice::from_ref(ended[0]), REQUEST).unwrap();
    }
}

#[test]
fn every_section_of_the_catalog_has_one_terminal_event() {
    let objects = [
        (POSTGRES, relation("public", "users")),
        (POSTGRES, relation("public", "active_users")),
        (MYSQL, relation("sales", "invoices")),
        (SQLITE, relation("main", "notes")),
        (SQLITE, relation("main", "recent_notes")),
    ];
    for (connection, object) in objects {
        let mut core = fake(connection);
        for section in SECTIONS {
            details(&mut core, connection, &object, section);
        }
    }
}

#[test]
fn unknown_closed_and_failing_connections_fail() {
    let users = relation("public", "users");
    let mut core = FakeCore::new();

    let closed = load(&mut core, POSTGRES, &users, DetailSection::Columns);
    assert_eq!(failure(&closed), ErrorKind::Connection);
    let unknown = load(&mut core, ConnectionId(99), &users, DetailSection::Columns);
    assert_eq!(failure(&unknown), ErrorKind::UnknownConnection);

    let mut failing = connected(FakeCore::with_failing_details(POSTGRES), POSTGRES);
    let failed = load(&mut failing, POSTGRES, &users, DetailSection::Ddl);
    assert_eq!(failure(&failed), ErrorKind::Database);
}
