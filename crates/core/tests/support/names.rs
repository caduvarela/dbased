//! Reads a name index in the order the assertions are written in.

use dbased_commands::{ObjectKind, ObjectNames};

pub fn schema_names(names: &ObjectNames) -> Vec<&str> {
    let mut schemas: Vec<&str> = names
        .schemas
        .iter()
        .map(|schema| schema.schema.as_str())
        .collect();
    schemas.sort_unstable();
    schemas
}

/// The objects of one schema, sorted by name; no driver orders them.
pub fn objects_of<'a>(names: &'a ObjectNames, schema: &str) -> Vec<(&'a str, ObjectKind)> {
    let mut objects: Vec<(&str, ObjectKind)> = names
        .schemas
        .iter()
        .find(|known| known.schema == schema)
        .unwrap_or_else(|| panic!("no schema {schema}: {names:?}"))
        .objects
        .iter()
        .map(|object| (object.name.as_str(), object.kind))
        .collect();
    objects.sort_unstable_by_key(|(name, _)| *name);
    objects
}

pub fn total(names: &ObjectNames) -> usize {
    names
        .schemas
        .iter()
        .map(|schema| schema.objects.len())
        .sum()
}
