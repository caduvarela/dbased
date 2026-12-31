//! The order of loaded values in memory, by type (docs/PROJECT.md 32.5): booleans, numbers,
//! dates and times, text, bytes. NULL comes last in both directions; text ignores case, and
//! rows that are equal keep the order they arrived in.

use std::cmp::Ordering;

use crate::{SortDirection, Value};

mod number;
mod temporal;
#[cfg(test)]
mod tests;

use number::Number;
use temporal::Instant;

/// A value read once into what it is compared by.
#[derive(Debug)]
enum Key<'a> {
    Bool(bool),
    Number(Number<'a>),
    Instant(Instant),
    Text(&'a str),
    Bytes(&'a [u8]),
}

impl<'a> Key<'a> {
    /// `None` for NULL.
    fn of(value: &'a Value) -> Option<Self> {
        let text = |text: &'a str| Key::Text(text);
        let key = match value {
            Value::Null => return None,
            Value::Bool(flag) => Key::Bool(*flag),
            Value::Int(number) => Key::Number(Number::Int(*number)),
            Value::Float(number) => Key::Number(Number::Float(*number)),
            Value::Decimal(digits) => Number::parse(digits).map_or(text(digits), Key::Number),
            Value::Timestamp(written) | Value::Date(written) | Value::Time(written) => {
                Instant::parse(written).map_or(text(written), Key::Instant)
            }
            // @NOTE: servers send the floats no `f64` column holds as words.
            Value::Unknown(word) => Number::special(word).map_or(text(word), Key::Number),
            Value::Text(written) | Value::Uuid(written) | Value::Json(written) => text(written),
            Value::Bytes(bytes) => Key::Bytes(bytes),
        };
        Some(key)
    }

    fn rank(&self) -> u8 {
        match self {
            Key::Bool(_) => 0,
            Key::Number(_) => 1,
            Key::Instant(_) => 2,
            Key::Text(_) => 3,
            Key::Bytes(_) => 4,
        }
    }

    fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Key::Bool(left), Key::Bool(right)) => left.cmp(right),
            (Key::Number(left), Key::Number(right)) => left.compare(right),
            (Key::Instant(left), Key::Instant(right)) => left.cmp(right),
            (Key::Text(left), Key::Text(right)) => compare_text(left, right),
            (Key::Bytes(left), Key::Bytes(right)) => left.cmp(right),
            _ => self.rank().cmp(&other.rank()),
        }
    }
}

fn compare_text(left: &str, right: &str) -> Ordering {
    lower(left).cmp(lower(right)).then_with(|| left.cmp(right))
}

fn lower(text: &str) -> impl Iterator<Item = char> {
    text.chars().flat_map(char::to_lowercase)
}

/// The positions of `rows` in the order they are to be shown. `arrived` holds where each row
/// stood when it was loaded, which decides between equal ones. Without a direction the rows go
/// back to that order.
pub fn sorted_order(
    rows: &[Vec<Value>],
    by: Option<(usize, SortDirection)>,
    arrived: &[u32],
) -> Vec<u32> {
    let place = |position: usize| arrived.get(position).copied().unwrap_or(position as u32);
    let mut keyed: Vec<(Option<Key>, u32, u32)> = rows
        .iter()
        .enumerate()
        .map(|(position, row)| {
            let value = by.and_then(|(column, _)| row.get(column));
            (value.and_then(Key::of), place(position), position as u32)
        })
        .collect();
    let descending = matches!(by, Some((_, SortDirection::Descending)));
    keyed.sort_unstable_by(|left, right| {
        let values = match (&left.0, &right.0) {
            (Some(left), Some(right)) if descending => right.compare(left),
            (Some(left), Some(right)) => left.compare(right),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        };
        values.then(left.1.cmp(&right.1))
    });
    keyed.into_iter().map(|(_, _, position)| position).collect()
}
