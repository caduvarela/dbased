//! What the tests of the tree's groups share (docs/PROJECT.md 33.2).

use std::time::Instant;

use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, Ddl, DetailObject, DetailSection, Details, Event,
    MetadataItem, MetadataItemKind, MetadataNode, PasswordSource, PasswordUpdate, TableName,
};
use dbased_core::{Driver, ObjectList};

use super::rig::Rig;

pub const LIMIT: usize = 10_000;

pub async fn list(driver: &dyn Driver, node: &MetadataNode) -> ObjectList {
    driver
        .list_objects(node, LIMIT)
        .await
        .unwrap_or_else(|error| panic!("{node:?}: {error}"))
}

pub fn names(list: &ObjectList) -> Vec<&str> {
    list.items.iter().map(|item| item.name.as_str()).collect()
}

pub fn triggers(schema: &str) -> MetadataNode {
    MetadataNode::Triggers {
        schema: schema.to_owned(),
    }
}

pub fn sequences(schema: &str) -> MetadataNode {
    MetadataNode::Sequences {
        schema: schema.to_owned(),
    }
}

pub fn events(schema: &str) -> MetadataNode {
    MetadataNode::Events {
        schema: schema.to_owned(),
    }
}

pub fn trigger(schema: &str, table: &str, name: &str) -> DetailObject {
    DetailObject::Trigger {
        table: TableName {
            schema: schema.to_owned(),
            name: table.to_owned(),
        },
        name: name.to_owned(),
    }
}

pub fn sequence(schema: &str, name: &str) -> DetailObject {
    DetailObject::Sequence {
        schema: schema.to_owned(),
        name: name.to_owned(),
    }
}

pub fn event(schema: &str, name: &str) -> DetailObject {
    DetailObject::Event {
        schema: schema.to_owned(),
        name: name.to_owned(),
    }
}

pub fn role(name: &str, host: Option<&str>) -> DetailObject {
    DetailObject::Role {
        name: name.to_owned(),
        host: host.map(str::to_owned),
    }
}

pub fn can_log_in(item: &MetadataItem) -> bool {
    matches!(
        item.kind,
        MetadataItemKind::Role {
            can_log_in: true,
            ..
        }
    )
}

pub async fn ddl(driver: &dyn Driver, object: &DetailObject) -> Ddl {
    match driver.details(object, DetailSection::Ddl).await {
        Ok(Details::Ddl(ddl)) => ddl,
        other => panic!("{object:?}: {other:?}"),
    }
}

/// The median time of five reads of a list, which must be cut at none of them.
pub async fn measure(driver: &dyn Driver, label: &str, node: &MetadataNode) {
    let mut times = Vec::new();
    let mut shown = 0;
    for _ in 0..5 {
        let started = Instant::now();
        shown = list(driver, node).await.items.len();
        times.push(started.elapsed());
    }
    times.sort();
    println!("MEASURE {label}: {shown} items, median {:?}", times[2]);
}

/// Every event of listing `node` and reading the DDL of `object` through the Core, as text.
pub async fn events_of(
    settings: ConnectionSettings,
    password: &str,
    node: MetadataNode,
    object: DetailObject,
) -> String {
    let mut rig = Rig::start().await;
    let connection: ConnectionId = rig.save(settings, PasswordUpdate::Keep).await;
    let password = PasswordSource::Typed(password.into());
    rig.send(Command::Connect {
        request: rig_request(),
        id: connection,
        password,
        ssh_secret: PasswordSource::Saved,
    })
    .await;
    let mut seen = rig
        .ask(|request| Command::LoadChildren {
            request,
            connection,
            node,
        })
        .await;
    seen.extend(
        rig.ask(|request| Command::LoadDetails {
            request,
            connection,
            object,
            section: DetailSection::Ddl,
        })
        .await,
    );
    let listed = seen
        .iter()
        .any(|event| matches!(event, Event::ChildrenLoaded { .. }));
    let detailed = seen
        .iter()
        .any(|event| matches!(event, Event::DetailsLoaded { .. }));
    assert!(listed && detailed, "{seen:?}");
    rig.close().await;
    format!("{seen:?}")
}

fn rig_request() -> dbased_commands::RequestId {
    dbased_commands::RequestId(1)
}
