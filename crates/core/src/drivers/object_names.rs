//! Assembles the name index from a driver's catalog rows: grouped by schema, up to the cap
//! (docs/PROJECT.md 14.3, 14.6).

use std::collections::HashMap;

use dbased_commands::{ObjectName, ObjectNames, SchemaObjects};

use crate::service::error_info;
use crate::{CoreError, Schema};

/// The schema of an object, then the object.
pub(super) type NameRow = (String, ObjectName);

pub(super) struct NameCollector {
    names: ObjectNames,
    positions: HashMap<String, usize>,
    room: usize,
}

impl NameCollector {
    /// Every listed schema is part of the answer, empty or not.
    pub(super) fn new(schemas: Vec<Schema>, limit: usize) -> Self {
        let mut collector = Self {
            names: ObjectNames::default(),
            positions: HashMap::new(),
            room: limit,
        };
        for schema in schemas {
            collector.position_of(schema.name);
        }
        collector
    }

    /// The SQL `LIMIT` of the next query: one more than fits, which tells whether there were
    /// more.
    pub(super) fn query_limit(&self) -> i64 {
        query_limit(self.room)
    }

    pub(super) fn add(&mut self, rows: Vec<NameRow>) {
        if rows.len() > self.room {
            self.names.truncated = true;
        }
        let fitting = rows.len().min(self.room);
        self.room -= fitting;
        for (schema, object) in rows.into_iter().take(fitting) {
            let position = self.position_of(schema);
            self.names.schemas[position].objects.push(object);
        }
    }

    /// Routines get what is left of the cap; their failure keeps the rest of the answer.
    /// `load` is given the `LIMIT` to query with.
    pub(super) async fn add_routines<Rows>(&mut self, load: impl FnOnce(i64) -> Rows)
    where
        Rows: Future<Output = Result<Vec<NameRow>, CoreError>>,
    {
        if self.room == 0 {
            // @NOTE: not asked, so whether routines are missing is unknown.
            self.names.truncated = true;
            return;
        }
        match load(self.query_limit()).await {
            Ok(rows) => self.add(rows),
            Err(error) => self.names.routines_error = Some(error_info(&error)),
        }
    }

    pub(super) fn finish(self) -> ObjectNames {
        self.names
    }

    // @NOTE: a schema created between the queries is not in the list yet.
    fn position_of(&mut self, schema: String) -> usize {
        if let Some(position) = self.positions.get(&schema) {
            return *position;
        }
        let position = self.names.schemas.len();
        self.positions.insert(schema.clone(), position);
        self.names.schemas.push(SchemaObjects {
            schema,
            objects: Vec::new(),
        });
        position
    }
}

fn query_limit(room: usize) -> i64 {
    i64::try_from(room.saturating_add(1)).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use dbased_commands::{ErrorKind, ObjectKind};

    use super::*;

    fn schemas(names: &[&str]) -> Vec<Schema> {
        names
            .iter()
            .map(|name| Schema {
                name: (*name).to_owned(),
            })
            .collect()
    }

    fn rows(schema: &str, names: &[&str]) -> Vec<NameRow> {
        names
            .iter()
            .map(|name| {
                let object = ObjectName {
                    kind: ObjectKind::Table,
                    name: (*name).to_owned(),
                };
                (schema.to_owned(), object)
            })
            .collect()
    }

    fn shape(names: &ObjectNames) -> Vec<(&str, usize)> {
        names
            .schemas
            .iter()
            .map(|schema| (schema.schema.as_str(), schema.objects.len()))
            .collect()
    }

    #[tokio::test]
    async fn names_are_grouped_by_schema_and_empty_schemas_stay() {
        let mut collector = NameCollector::new(schemas(&["a", "b"]), 10);
        collector.add(rows("a", &["one"]));
        collector
            .add_routines(async |_| Ok(rows("late", &["two"])))
            .await;

        let names = collector.finish();

        assert_eq!(shape(&names), [("a", 1), ("b", 0), ("late", 1)]);
        assert!(!names.truncated);
        assert_eq!(names.routines_error, None);
    }

    #[tokio::test]
    async fn exactly_the_limit_is_not_truncated() {
        let mut collector = NameCollector::new(schemas(&["a"]), 2);
        assert_eq!(collector.query_limit(), 3);
        collector.add(rows("a", &["one", "two"]));

        assert!(!collector.finish().truncated);
    }

    #[tokio::test]
    async fn past_the_limit_is_truncated_and_routines_are_not_asked() {
        let mut collector = NameCollector::new(schemas(&["a"]), 2);
        collector.add(rows("a", &["one", "two", "three"]));
        collector
            .add_routines(async |_| panic!("no room is left for routines"))
            .await;

        let names = collector.finish();

        assert_eq!(shape(&names), [("a", 2)]);
        assert!(names.truncated);
    }

    #[tokio::test]
    async fn routines_get_what_is_left_of_the_cap() {
        let mut collector = NameCollector::new(schemas(&["a"]), 3);
        collector.add(rows("a", &["table"]));
        collector
            .add_routines(async |limit| {
                assert_eq!(limit, 3);
                Ok(rows("a", &["f", "g", "h"]))
            })
            .await;

        let names = collector.finish();

        assert_eq!(shape(&names), [("a", 3)]);
        assert!(names.truncated);
    }

    #[tokio::test]
    async fn a_routine_failure_keeps_the_relations() {
        let mut collector = NameCollector::new(schemas(&["a"]), 10);
        collector.add(rows("a", &["table"]));
        collector
            .add_routines(async |_| Err(CoreError::Connection("lost".to_owned())))
            .await;

        let names = collector.finish();

        assert_eq!(shape(&names), [("a", 1)]);
        let error = names.routines_error.unwrap();
        assert_eq!(error.kind, ErrorKind::Connection);
    }
}
