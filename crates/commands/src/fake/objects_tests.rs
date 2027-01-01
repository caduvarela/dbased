use super::FakeCore;
use crate::{
    Command, ConnectionId, DdlNote, DetailObject, DetailSection, Details, Event, ListLimit,
    MetadataItem, MetadataItemKind, MetadataNode, PasswordSource, RequestId, TableName,
};

const POSTGRES: ConnectionId = ConnectionId(1);
const MYSQL: ConnectionId = ConnectionId(2);
const SQLITE: ConnectionId = ConnectionId(3);

fn fake(connection: ConnectionId) -> FakeCore {
    let mut core = FakeCore::new();
    core.handle(Command::Connect {
        request: RequestId(1),
        id: connection,
        password: PasswordSource::Saved,
        ssh_secret: PasswordSource::Saved,
    });
    core
}

fn list(connection: ConnectionId, node: MetadataNode) -> (Vec<MetadataItem>, Vec<ListLimit>) {
    let events = fake(connection).handle(Command::LoadChildren {
        request: RequestId(2),
        connection,
        node,
    });
    match events.into_iter().next() {
        Some(Event::ChildrenLoaded { items, limits, .. }) => (items, limits),
        other => panic!("{other:?}"),
    }
}

fn details(connection: ConnectionId, object: DetailObject) -> Event {
    let mut events = fake(connection).handle(Command::LoadDetails {
        request: RequestId(2),
        connection,
        object,
        section: DetailSection::Ddl,
    });
    events.remove(0)
}

fn object(schema: &str, item: &MetadataItem) -> DetailObject {
    let schema = schema.to_owned();
    let name = item.name.clone();
    match &item.kind {
        MetadataItemKind::Trigger { table } => DetailObject::Trigger {
            table: TableName {
                schema,
                name: table.clone(),
            },
            name,
        },
        MetadataItemKind::Sequence { .. } => DetailObject::Sequence { schema, name },
        MetadataItemKind::Event => DetailObject::Event { schema, name },
        MetadataItemKind::Role { host, .. } => DetailObject::Role {
            name,
            host: host.clone(),
        },
        other => panic!("{other:?}"),
    }
}

fn groups(schema: &str) -> [MetadataNode; 4] {
    let schema = schema.to_owned();
    [
        MetadataNode::Triggers {
            schema: schema.clone(),
        },
        MetadataNode::Sequences {
            schema: schema.clone(),
        },
        MetadataNode::Events { schema },
        MetadataNode::Roles,
    ]
}

#[test]
fn every_listed_object_has_its_ddl() {
    let mut seen = 0;
    for (connection, schema) in [(POSTGRES, "public"), (MYSQL, "public"), (SQLITE, "main")] {
        for node in groups(schema) {
            for item in list(connection, node).0 {
                let event = details(connection, object(schema, &item));
                let Event::DetailsLoaded {
                    details: Details::Ddl(ddl),
                    ..
                } = event
                else {
                    panic!("{item:?}: {event:?}");
                };
                assert!(!ddl.sql.is_empty(), "{item:?}");
                let is_role = matches!(item.kind, MetadataItemKind::Role { .. });
                assert_eq!(
                    ddl.notes.contains(&DdlNote::PasswordNotShown),
                    is_role,
                    "{item:?}"
                );
                seen += 1;
            }
        }
    }
    assert_eq!(seen, 10);
}

#[test]
fn every_limit_has_a_sample() {
    let schema = || "sales".to_owned();
    let samples = [
        (
            MYSQL,
            MetadataNode::Triggers { schema: schema() },
            ListLimit::TriggersHidden,
        ),
        (
            MYSQL,
            MetadataNode::Events { schema: schema() },
            ListLimit::OnlyVisibleEvents,
        ),
        (MYSQL, MetadataNode::Roles, ListLimit::OnlyOwnUser),
        (
            POSTGRES,
            MetadataNode::Sequences { schema: schema() },
            ListLimit::Cut { shown: 2 },
        ),
    ];
    for (connection, node, limit) in samples {
        assert_eq!(list(connection, node).1, [limit]);
    }
}

#[test]
fn an_object_that_is_not_listed_fails() {
    let sequence = DetailObject::Sequence {
        schema: "public".to_owned(),
        name: "nothing".to_owned(),
    };

    assert!(matches!(
        details(POSTGRES, sequence),
        Event::RequestFailed { .. }
    ));
}
