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
        index
    }

    pub fn schemas(&self) -> &[IndexedSchema] {
        &self.schemas
    }

    pub fn names(&self) -> impl ExactSizeIterator<Item = IndexedName<'_>> {
        self.objects.iter().map(|object| IndexedName {
            schema: object.schema as usize,
            kind: object.kind,
            name: &object.name,
            lowered: &self.lowered[object.lowered.clone()],
        })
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
