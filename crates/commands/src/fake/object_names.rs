//! The name index of the fake, built from the same catalog and overlay as `LoadChildren`
//! (docs/PROJECT.md 14.6).

use std::collections::HashSet;

use super::{FakeCore, catalog, failed, unknown_connection};
use crate::{
    ConnectionId, ConnectionState, DatabaseKind, ErrorKind, Event, LimitKey, MetadataItem,
    MetadataItemKind, MetadataNode, ObjectKind, ObjectName, ObjectNames, RequestId, SchemaObjects,
};

const GENERATED_SCHEMA: &str = "generated";
const GENERATED_COLUMNS: usize = 10;

impl FakeCore {
    /// A fake whose server connections also hold `count` tables in a `generated` schema, for
    /// large catalogs. Past the cap the names are truncated.
    pub fn with_generated_tables(count: usize) -> Self {
        Self {
            generated_tables: count,
            ..Self::new()
        }
    }

    /// A fake that cannot load the names of `connection`.
    pub fn with_failing_object_names(connection: ConnectionId) -> Self {
        Self {
            failing_object_names: Some(connection),
            ..Self::new()
        }
    }

    /// The children of a node as both `LoadChildren` and the name index see them.
    pub(super) fn catalog_children(
        &self,
        connection: ConnectionId,
        kind: DatabaseKind,
        node: &MetadataNode,
    ) -> Vec<MetadataItem> {
        let mut items = catalog::children(kind, node);
        if self.generated_tables > 0 && kind != DatabaseKind::Sqlite {
            self.add_generated(node, &mut items);
        }
        if let Some(overlay) = self.overlays.get(&connection) {
            overlay.apply_to(node, &mut items);
        }
        items
    }

    fn add_generated(&self, node: &MetadataNode, items: &mut Vec<MetadataItem>) {
        match node {
            MetadataNode::Connection => items.push(MetadataItem {
                kind: MetadataItemKind::Schema,
                name: GENERATED_SCHEMA.to_owned(),
            }),
            MetadataNode::Schema { schema } if schema == GENERATED_SCHEMA => {
                items.extend((0..self.generated_tables).map(|index| MetadataItem {
                    kind: MetadataItemKind::Table,
                    name: format!("table_{index}"),
                }));
            }
            MetadataNode::Triggers { schema } if schema == GENERATED_SCHEMA => {
                items.extend((0..self.generated_tables).map(|index| MetadataItem {
                    kind: MetadataItemKind::Trigger {
                        table: format!("table_{index}"),
                    },
                    name: format!("touch_{index}"),
                }));
            }
            MetadataNode::Table { schema, name }
                if schema == GENERATED_SCHEMA && self.is_generated(name) =>
            {
                items.extend(
                    (0..GENERATED_COLUMNS)
                        .map(|index| catalog::column(&format!("column_{index}"), "text", true)),
                );
            }
            _ => {}
        }
    }

    fn is_generated(&self, table: &str) -> bool {
        table
            .strip_prefix("table_")
            .and_then(|index| index.parse::<usize>().ok())
            .is_some_and(|index| index < self.generated_tables)
    }

    pub(super) fn load_object_names(
        &self,
        request: RequestId,
        connection: ConnectionId,
    ) -> Vec<Event> {
        let Some(known) = self.connections.iter().find(|known| known.id == connection) else {
            return vec![unknown_connection(request)];
        };
        if known.state != ConnectionState::Connected {
            let message = "the connection is not open";
            return vec![failed(request, ErrorKind::Connection, message)];
        }
        if self.failing_object_names == Some(connection) {
            let message = "the names could not be read";
            return vec![failed(request, ErrorKind::Database, message)];
        }
        let names = self.object_names(connection, known.settings.kind());
        vec![Event::ObjectNamesLoaded {
            request,
            connection,
            names,
        }]
    }

    fn object_names(&self, connection: ConnectionId, kind: DatabaseKind) -> ObjectNames {
        let children = |node| self.catalog_children(connection, kind, &node);
        let mut names = ObjectNames {
            search_path: vec![catalog::default_schema(kind).to_owned()],
            ..ObjectNames::default()
        };
        let mut remaining = self.limits.count(LimitKey::IndexedObjects);
        for item in children(MetadataNode::Connection) {
            let schema = item.name;
            let relations = children(MetadataNode::Schema {
                schema: schema.clone(),
            });
            let functions = children(MetadataNode::Functions {
                schema: schema.clone(),
            });
            let procedures = children(MetadataNode::Procedures {
                schema: schema.clone(),
            });
            let mut objects =
                distinct_names(relations.into_iter().chain(functions).chain(procedures));
            if objects.len() > remaining {
                objects.truncate(remaining);
                names.truncated = true;
            }
            remaining -= objects.len();
            names.schemas.push(SchemaObjects { schema, objects });
        }
        names
    }
}

/// Overloads share a kind and a name, so they become one entry.
fn distinct_names(items: impl Iterator<Item = MetadataItem>) -> Vec<ObjectName> {
    let mut routines_seen = HashSet::new();
    items
        .filter_map(|item| {
            let kind = match item.kind {
                MetadataItemKind::Table => ObjectKind::Table,
                MetadataItemKind::View => ObjectKind::View,
                MetadataItemKind::Function { .. } => ObjectKind::Function,
                MetadataItemKind::Procedure { .. } => ObjectKind::Procedure,
                MetadataItemKind::Schema
                | MetadataItemKind::Column { .. }
                | MetadataItemKind::Trigger { .. }
                | MetadataItemKind::Sequence { .. }
                | MetadataItemKind::Event
                | MetadataItemKind::Role { .. } => return None,
            };
            let is_routine = matches!(kind, ObjectKind::Function | ObjectKind::Procedure);
            if is_routine
                && !routines_seen.insert((kind == ObjectKind::Procedure, item.name.clone()))
            {
                return None;
            }
            Some(ObjectName {
                kind,
                name: item.name,
            })
        })
        .collect()
}
