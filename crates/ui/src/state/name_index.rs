//! The names of a connection's objects, laid out to be searched on every keystroke
//! (docs/PROJECT.md 14.3, 14.4).

use std::ops::Range;

use dbased_commands::{ErrorInfo, ObjectKind, ObjectNames};

use super::matcher::lowercase;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedSchema {
    pub name: String,
    pub lowered: String,
}

#[derive(Debug)]
struct IndexedObject {
    /// Position in `schemas`.
    schema: u32,
    kind: ObjectKind,
    name: String,
    lowered: Range<usize>,
}

/// One object as a search reads it.
#[derive(Debug, Clone, Copy)]
pub struct IndexedName<'a> {
    pub schema: usize,
    pub kind: ObjectKind,
    pub name: &'a str,
    pub lowered: &'a str,
}

/// Built off the UI thread from a whole answer, and never changed afterwards.
#[derive(Debug, Default)]
pub struct NameIndex {
    schemas: Vec<IndexedSchema>,
    objects: Vec<IndexedObject>,
    /// Every object name lowercased, one after another, so that a search reads memory in order.
    lowered: String,
    /// The tables and views, ordered by lowercased name, for looking one up.
    relations_by_name: Vec<u32>,
    pub truncated: bool,
    pub routines_error: Option<ErrorInfo>,
    // @TODO: read by the editor's suggestions (docs/PROJECT.md 15.3).
    #[allow(dead_code)]
    pub search_path: Vec<String>,
}

impl NameIndex {
    pub fn build(names: ObjectNames) -> Self {
        let mut index = Self {
            truncated: names.truncated,
            routines_error: names.routines_error,
            search_path: names.search_path,
            ..Self::default()
        };
        let count = names
            .schemas
            .iter()
            .map(|schema| schema.objects.len())
            .sum();
        index.objects.reserve(count);
        for (position, schema) in names.schemas.into_iter().enumerate() {
            let position = u32::try_from(position).unwrap_or(u32::MAX);
            for object in schema.objects {
                let start = index.lowered.len();
                index.lowered.push_str(&lowercase(&object.name));
                index.objects.push(IndexedObject {
                    schema: position,
                    kind: object.kind,
                    name: object.name,
                    lowered: start..index.lowered.len(),
                });
            }
            index.schemas.push(IndexedSchema {
                lowered: lowercase(&schema.schema),
                name: schema.schema,
            });
        }
        index.sort_relations_by_name();
        index
    }

    fn sort_relations_by_name(&mut self) {
        let count = u32::try_from(self.objects.len()).unwrap_or(u32::MAX);
        let mut sorted: Vec<u32> = (0..count)
            .filter(|at| !is_routine(self.objects[*at as usize].kind))
            .collect();
        sorted.sort_unstable_by_key(|at| self.lowered_name(*at));
        self.relations_by_name = sorted;
    }

    fn lowered_name(&self, at: u32) -> &str {
        &self.lowered[self.objects[at as usize].lowered.clone()]
    }

    fn name_at(&self, at: usize) -> IndexedName<'_> {
        let object = &self.objects[at];
        IndexedName {
            schema: object.schema as usize,
            kind: object.kind,
            name: &object.name,
            lowered: &self.lowered[object.lowered.clone()],
        }
    }

    /// The tables and views of every schema whose lowercased name is `lowered`.
    pub fn relations_named<'a>(
        &'a self,
        lowered: &'a str,
    ) -> impl Iterator<Item = IndexedName<'a>> {
        let first = self
            .relations_by_name
            .partition_point(|at| self.lowered_name(*at) < lowered);
        self.relations_by_name[first..]
            .iter()
            .take_while(move |at| self.lowered_name(**at) == lowered)
            .map(|at| self.name_at(*at as usize))
    }

    pub fn schemas(&self) -> &[IndexedSchema] {
        &self.schemas
    }

    pub fn names(&self) -> impl ExactSizeIterator<Item = IndexedName<'_>> {
        (0..self.objects.len()).map(|at| self.name_at(at))
    }

    /// The kind of a name spelled exactly like this; `routine` picks between the namespace of
    /// relations and that of routines.
    pub fn kind_of(&self, schema: &str, name: &str, routine: bool) -> Option<ObjectKind> {
        self.objects
            .iter()
            .find(|object| {
                object.name == name
                    && is_routine(object.kind) == routine
                    && self.schemas[object.schema as usize].name == schema
            })
            .map(|object| object.kind)
    }
}

pub fn is_routine(kind: ObjectKind) -> bool {
    matches!(kind, ObjectKind::Function | ObjectKind::Procedure)
}
