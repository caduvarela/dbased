//! A JSON array of one object per line (docs/PROJECT.md 22.5).

use std::collections::HashSet;

use dbased_commands::Value;
use serde::de::IgnoredAny;

use super::output::Output;
use super::value::{ColumnClass, is_number, plain_text};
use super::{Format, Stop};
use crate::CoreError;

pub(super) struct Json {
    /// Already quoted, so each row only copies them.
    keys: Vec<String>,
    classes: Vec<ColumnClass>,
    rows_written: u64,
}

impl Json {
    pub fn new(headers: &[String], classes: Vec<ColumnClass>) -> Result<Self, CoreError> {
        let keys = distinct_names(headers)
            .iter()
            .map(|name| serde_json::to_string(name).map_err(unwritable))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            keys,
            classes,
            rows_written: 0,
        })
    }
}

/// Repeated column names are kept apart: `id`, `id_2`, skipping names already taken.
fn distinct_names(names: &[String]) -> Vec<String> {
    let original: HashSet<&str> = names.iter().map(String::as_str).collect();
    let mut taken = HashSet::new();
    let mut distinct = Vec::with_capacity(names.len());
    for name in names {
        let mut candidate = name.clone();
        let mut suffix = 1;
        while taken.contains(&candidate) || (suffix > 1 && original.contains(candidate.as_str())) {
            suffix += 1;
            candidate = format!("{name}_{suffix}");
        }
        taken.insert(candidate.clone());
        distinct.push(candidate);
    }
    distinct
}

impl Format for Json {
    fn begin(&mut self, out: &mut Output) -> Result<(), Stop> {
        out.push("[");
        out.check()
    }

    fn row(&mut self, cells: &[Option<&Value>], out: &mut Output) -> Result<(), Stop> {
        out.push(if self.rows_written > 0 { ",\n{" } else { "\n{" });
        self.rows_written += 1;
        let mut members = 0;
        for ((key, class), cell) in self.keys.iter().zip(&self.classes).zip(cells) {
            // @NOTE: a cell at its default has no value to say, so it has no member.
            let Some(value) = cell else { continue };
            if members > 0 {
                out.push(", ");
            }
            members += 1;
            out.push(key);
            out.push(": ");
            out.fits(value)?;
            write_value(value, *class, out)?;
            out.check()?;
        }
        out.push("}");
        out.check()
    }

    fn finish(&mut self, out: &mut Output) -> Result<(), Stop> {
        out.push("\n]");
        out.check()
    }
}

fn write_value(value: &Value, class: ColumnClass, out: &mut Output) -> Result<(), Stop> {
    match value {
        Value::Null => out.push("null"),
        Value::Bool(_) | Value::Int(_) => out.push(&plain_text(value)),
        Value::Float(number) if number.is_finite() => out.push(&plain_text(value)),
        // @NOTE: the digits go verbatim, past what a double holds.
        Value::Decimal(text) if is_number(text) => out.push(text),
        Value::Unknown(text) if class.number && is_number(text) => out.push(text),
        Value::Json(text) if serde_json::from_str::<IgnoredAny>(text).is_ok() => out.push(text),
        other => serde_json::to_writer(&mut out.bytes, plain_text(other).as_ref())
            .map_err(|error| Stop::Failed(unwritable(error)))?,
    }
    Ok(())
}

fn unwritable(error: serde_json::Error) -> CoreError {
    CoreError::Internal(format!("could not write JSON: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_names_get_the_next_free_number() {
        let names = ["id", "id", "id_2", "id", "a"].map(str::to_owned);
        assert_eq!(distinct_names(&names), ["id", "id_3", "id_2", "id_4", "a"]);
    }
}
