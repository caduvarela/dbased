//! The details of the fake, from the same catalog and overlay as `LoadChildren`
//! (docs/PROJECT.md 19.8).

use super::browse::{missing_table, not_open};
use super::details_catalog::{self as fixed, Known};
use super::{FakeCore, failed, unknown_connection};
use crate::{
    ConnectionId, ConnectionState, DatabaseKind, DetailObject, DetailSection, DetailUnavailable,
    Details, ErrorKind, Event, KeyDetail, MetadataItemKind, MetadataNode, RequestId, TableName,
};

impl FakeCore {
    /// A fake that cannot load the details of anything in `connection`.
    pub fn with_failing_details(connection: ConnectionId) -> Self {
        Self {
            failing_details: Some(connection),
            ..Self::new()
        }
    }

    /// Gives a table one more key, as a schema of a test's own would have.
    pub fn add_key(&mut self, table: TableName, key: KeyDetail) {
        self.extra_keys.push((table, key));
    }

    fn with_extra_keys(&self, table: &TableName, mut details: Details) -> Details {
        if let Details::Keys { own, .. } = &mut details {
            let extra = self.extra_keys.iter().filter(|(known, _)| known == table);
            own.extend(extra.map(|(_, key)| key.clone()));
        }
        details
    }

    pub(super) fn load_details(
        &mut self,
        request: RequestId,
        connection: ConnectionId,
        object: DetailObject,
        section: DetailSection,
    ) -> Vec<Event> {
        let Some(known) = self.connections.iter().find(|known| known.id == connection) else {
            return vec![unknown_connection(request)];
        };
        if known.state != ConnectionState::Connected {
            return vec![not_open(request)];
        }
        if self.failing_details == Some(connection) {
            let message = "the details could not be read";
            return vec![failed(request, ErrorKind::Database, message)];
        }
        let kind = known.settings.kind();
        let details = match &object {
            DetailObject::Routine { .. } if section != DetailSection::Ddl => {
                Some(Details::Unavailable(DetailUnavailable::NotApplicable))
            }
            // @NOTE: an aggregate the explorer does not list, to show one that has no source.
            DetailObject::Routine { name, .. } if name == "sum_all" => {
                Some(Details::Unavailable(DetailUnavailable::Aggregate))
            }
            DetailObject::Routine {
                schema,
                name,
                arguments,
                procedure,
            } => fixed::routine(kind, schema, name, arguments, *procedure).map(Details::Ddl),
            DetailObject::Trigger { .. }
            | DetailObject::Sequence { .. }
            | DetailObject::Event { .. }
            | DetailObject::Role { .. } => {
                Some(Details::Unavailable(DetailUnavailable::NotApplicable))
            }
            DetailObject::Relation(table) if is_sleep(kind, table) => {
                self.sleeping_details.push((request, connection));
                return Vec::new();
            }
            DetailObject::Relation(table) => {
                let details = self.relation_details(connection, kind, table, section);
                details.map(|details| self.with_extra_keys(table, details))
            }
        };
        let event = match details {
            Some(details) => Event::DetailsLoaded { request, details },
            None => missing_table(request),
        };
        vec![event]
    }

    /// Ends the requests that were still running on a connection.
    pub(super) fn interrupt_details_of(&mut self, connection: ConnectionId) -> Vec<Event> {
        let (ended, running): (Vec<_>, Vec<_>) = self
            .sleeping_details
            .drain(..)
            .partition(|(_, owner)| *owner == connection);
        self.sleeping_details = running;
        ended
            .into_iter()
            .map(|(request, _)| not_open(request))
            .collect()
    }

    fn relation_details(
        &self,
        connection: ConnectionId,
        kind: DatabaseKind,
        table: &TableName,
        section: DetailSection,
    ) -> Option<Details> {
        let known = self.known_relation(connection, kind, table)?;
        let mut details = fixed::relation(kind, table, known, section);
        if let Details::Keys { referenced_by, .. } = &mut details {
            referenced_by.retain(|reference| {
                self.known_relation(connection, kind, &reference.table)
                    .is_some_and(|source| source != Known::Plain)
            });
        }
        Some(details)
    }

    /// `None` when there is no such table or view.
    fn known_relation(
        &self,
        connection: ConnectionId,
        kind: DatabaseKind,
        table: &TableName,
    ) -> Option<Known> {
        let node = MetadataNode::Schema {
            schema: table.schema.clone(),
        };
        let listed = self
            .catalog_children(connection, kind, &node)
            .into_iter()
            .any(|item| {
                matches!(item.kind, MetadataItemKind::Table | MetadataItemKind::View)
                    && item.name == table.name
            });
        if !listed {
            return None;
        }
        let created = self
            .overlays
            .get(&connection)
            .is_some_and(|overlay| overlay.is_created(&table.schema, &table.name));
        Some(if created {
            Known::Plain
        } else {
            Known::of(table)
        })
    }
}

/// Not listed by the explorer, like the browse of the same name.
fn is_sleep(kind: DatabaseKind, table: &TableName) -> bool {
    kind != DatabaseKind::Sqlite && table.schema == "public" && table.name == "sleep"
}
