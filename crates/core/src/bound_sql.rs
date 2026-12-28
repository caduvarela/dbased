//! The values of a statement's parameters, as the driver sends them (docs/PROJECT.md 29.2).
//! A value is never written into the text.

use dbased_commands::{Parameter, ParameterKind, ParameterText, ParameterValue};
use dbased_sql::{BindError, Dialect, PositionMap, ValueSlot, bind, parameters_in};
use secrecy::{ExposeSecret, SecretString};

use crate::CoreError;

// @NOTE: what a MySQL `DECIMAL` holds.
const DECIMAL_PRECISION: usize = 65;
const DECIMAL_SCALE: usize = 30;

#[derive(Clone)]
pub(crate) struct BoundSql {
    /// The text as typed with the database's markers in place of the names.
    pub(crate) sql: String,
    /// In the order of the markers.
    pub(crate) values: Vec<BoundValue>,
    /// Postgres only: the OID each value is declared as, 0 to let the server decide.
    pub(crate) server_types: Vec<u32>,
    /// From positions in `sql` back to the text as typed.
    pub(crate) positions: PositionMap,
    /// Characters DBased put in front of the statement, outside what `positions` covers.
    pub(crate) prefix_characters: usize,
}

/// One value with the type it is bound as.
#[derive(Clone)]
pub(crate) enum BoundValue {
    Null,
    Text(SecretString),
    Integer(i64),
    Unsigned(u64),
    Float(f64),
    /// A MySQL number with a fraction, or too big for an integer, which a float would round.
    Decimal {
        text: SecretString,
        precision: usize,
        scale: usize,
    },
}

/// `None` for a statement without names. Refuses what cannot be sent, before anything is.
pub(crate) fn bind_values(
    statement: &str,
    dialect: Dialect,
    parameters: &[Parameter],
) -> Result<Option<BoundSql>, CoreError> {
    if parameters_in(statement, dialect).is_empty() {
        return Ok(None);
    }
    let find = |name: &str| parameters.iter().find(|parameter| parameter.name == name);
    let count_of = |name: &str| Some(find(name)?.value.count());
    let bound = bind(statement, dialect, count_of).map_err(refused)?;
    let values = bound
        .values
        .iter()
        .map(|slot| {
            let missing = || CoreError::ParametersMissing(vec![slot.name.clone()]);
            let parameter = find(&slot.name).ok_or_else(missing)?;
            value_of(&parameter.value, slot, dialect)
                .ok_or_else(|| CoreError::ParameterInvalid(slot.name.clone()))
        })
        .collect::<Result<_, _>>()?;
    let server_types = match dialect {
        Dialect::Postgres => postgres_types(&bound.values, parameters)?,
        Dialect::MySql | Dialect::Sqlite => Vec::new(),
    };
    Ok(Some(BoundSql {
        server_types,
        sql: bound.sql,
        values,
        positions: bound.positions,
        prefix_characters: 0,
    }))
}

// @NOTE: the server's own numbers for its types.
const UNDECIDED: u32 = 0;
const INT8: u32 = 20;
const INT4: u32 = 23;
const TEXT: u32 = 25;
const NUMERIC: u32 = 1700;

fn postgres_types(slots: &[ValueSlot], parameters: &[Parameter]) -> Result<Vec<u32>, CoreError> {
    let declared = |slot: &ValueSlot| {
        let value = &parameters.iter().find(|p| p.name == slot.name)?.value;
        postgres_type(value, slot)
    };
    slots
        .iter()
        .map(|slot| declared(slot).ok_or_else(|| CoreError::ParameterInvalid(slot.name.clone())))
        .collect()
}

/// `None` for a number that is not one.
fn postgres_type(value: &ParameterValue, slot: &ValueSlot) -> Option<u32> {
    // @NOTE: nothing around a NULL test tells the server a type.
    if slot.null_test {
        return Some(TEXT);
    }
    let text = match value {
        ParameterValue::Null => return Some(UNDECIDED),
        ParameterValue::One(text) => text,
        ParameterValue::Many(texts) => texts.get(slot.item)?,
    };
    match text.kind {
        ParameterKind::Automatic => Some(UNDECIDED),
        ParameterKind::Text => Some(TEXT),
        ParameterKind::Number => literal_type(text.text.expose_secret().trim()),
    }
}

/// The type the server gives the same number written in the SQL.
fn literal_type(number: &str) -> Option<u32> {
    if number.parse::<i32>().is_ok() {
        return Some(INT4);
    }
    if number.parse::<i64>().is_ok() {
        return Some(INT8);
    }
    let unsigned = number.strip_prefix(['+', '-']).unwrap_or(number);
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (unsigned, None),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    let exponent_digits = exponent.map(|e| e.strip_prefix(['+', '-']).unwrap_or(e));
    let well_formed = digits(whole)
        && digits(fraction)
        && whole.len() + fraction.len() > 0
        && exponent_digits.is_none_or(|e| !e.is_empty() && digits(e));
    well_formed.then_some(NUMERIC)
}

fn refused(error: BindError) -> CoreError {
    match error {
        BindError::Missing { name } => CoreError::ParametersMissing(vec![name]),
        BindError::EmptyList { name }
        | BindError::OneValueOnly { name }
        | BindError::TooManyValues { name } => CoreError::ParameterInvalid(name),
        BindError::MixedMarkers { marker } => CoreError::ParameterInvalid(marker),
    }
}

/// `None` for a value that cannot be sent as asked.
fn value_of(value: &ParameterValue, slot: &ValueSlot, dialect: Dialect) -> Option<BoundValue> {
    let text = match value {
        ParameterValue::Null => return Some(BoundValue::Null),
        ParameterValue::One(text) => text,
        ParameterValue::Many(texts) => texts.get(slot.item)?,
    };
    let typed = text.text.expose_secret();
    // @NOTE: Postgres cannot take one, so none of the databases does.
    if typed.contains('\0') {
        return None;
    }
    match dialect {
        // @NOTE: the server reads the text as it reads a quoted literal.
        Dialect::Postgres => Some(as_text(text)),
        Dialect::MySql => match text.kind {
            ParameterKind::Automatic if slot.limit => {
                typed.trim().parse().ok().map(BoundValue::Unsigned)
            }
            ParameterKind::Automatic | ParameterKind::Text => Some(as_text(text)),
            ParameterKind::Number => mysql_number(typed.trim()),
        },
        Dialect::Sqlite => match text.kind {
            ParameterKind::Automatic => {
                Some(as_sqlite_writes(typed).unwrap_or_else(|| as_text(text)))
            }
            ParameterKind::Text => Some(as_text(text)),
            ParameterKind::Number => sqlite_number(typed.trim()),
        },
    }
}

fn as_text(text: &ParameterText) -> BoundValue {
    BoundValue::Text(text.text.clone())
}

fn finite(text: &str) -> Option<f64> {
    text.parse().ok().filter(|number: &f64| number.is_finite())
}

fn sqlite_number(text: &str) -> Option<BoundValue> {
    let integer = text.parse().ok().map(BoundValue::Integer);
    integer.or_else(|| finite(text).map(BoundValue::Float))
}

/// A number only when SQLite would write it back the same way: `007` is text.
fn as_sqlite_writes(text: &str) -> Option<BoundValue> {
    let number = sqlite_number(text)?;
    let written = match number {
        BoundValue::Integer(integer) => integer.to_string(),
        // @NOTE: `Debug` keeps the `.0` of a whole number, as SQLite does.
        BoundValue::Float(float) => format!("{float:?}"),
        _ => return None,
    };
    (written == text).then_some(number)
}

/// Typed as the same number written in the SQL would be.
fn mysql_number(text: &str) -> Option<BoundValue> {
    if let Ok(integer) = text.parse() {
        return Some(BoundValue::Integer(integer));
    }
    if let Ok(integer) = text.parse() {
        return Some(BoundValue::Unsigned(integer));
    }
    if text.contains(['e', 'E']) {
        return finite(text).map(BoundValue::Float);
    }
    decimal(text)
}

fn decimal(text: &str) -> Option<BoundValue> {
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    if !digits(whole) || !digits(fraction) || whole.len() + fraction.len() == 0 {
        return None;
    }
    let scale = fraction.len();
    let precision = (whole.trim_start_matches('0').len() + scale).max(1);
    if precision > DECIMAL_PRECISION || scale > DECIMAL_SCALE {
        return None;
    }
    Some(BoundValue::Decimal {
        text: SecretString::from(text),
        precision,
        scale,
    })
}

#[cfg(test)]
#[path = "bound_sql_tests.rs"]
mod tests;
