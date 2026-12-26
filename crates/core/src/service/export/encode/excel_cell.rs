//! What a value becomes in an Excel cell (docs/PROJECT.md 25.2): a number or a date only when
//! Excel keeps it exactly, else text.

use std::borrow::Cow;

use dbased_commands::Value;
use rust_xlsxwriter::ExcelDateTime;

/// The most significant digits Excel keeps of a number.
const EXACT_DIGITS: usize = 15;
const LARGEST_NUMBER: f64 = 9.999_999_999_999_99e307;
/// The most UTF-16 units one cell holds.
pub(super) const CELL_LIMIT: usize = 32_767;

pub(super) enum Cell<'a> {
    Empty,
    Bool(bool),
    Number(f64),
    Date(ExcelDateTime, DateShape),
    Text(Cow<'a, str>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DateShape {
    Day,
    Seconds,
    Milliseconds,
}

/// `numeric` says the column holds numbers, for those the driver passes as unknown text.
pub(super) fn cell_of(value: &Value, numeric: bool) -> Cell<'_> {
    match value {
        Value::Null => Cell::Empty,
        Value::Bool(flag) => Cell::Bool(*flag),
        Value::Int(number) => number_or_text(number.to_string().into()),
        Value::Float(number) if number.is_finite() => match exact(&format!("{number:e}")) {
            Some(number) => Cell::Number(number),
            None => Cell::Text(crate::service::csv::float_text(*number).into()),
        },
        Value::Float(number) => Cell::Text(crate::service::csv::float_text(*number).into()),
        Value::Decimal(text) => number_or_text(text.into()),
        Value::Unknown(text) if numeric => number_or_text(text.into()),
        Value::Date(text) | Value::Timestamp(text) => match date(text) {
            Some((date, shape)) => Cell::Date(date, shape),
            None => Cell::Text(text.into()),
        },
        Value::Bytes(bytes) => Cell::Text(crate::service::csv::hex_text(bytes).into()),
        Value::Text(text)
        | Value::Time(text)
        | Value::Uuid(text)
        | Value::Json(text)
        | Value::Unknown(text) => Cell::Text(text.into()),
    }
}

fn number_or_text(text: Cow<'_, str>) -> Cell<'_> {
    match crate::service::copy::is_number(&text)
        .then(|| exact(&text))
        .flatten()
    {
        Some(number) => Cell::Number(number),
        None => Cell::Text(text),
    }
}

/// The number, if Excel keeps all of it.
fn exact(text: &str) -> Option<f64> {
    let mantissa = text.split(['e', 'E']).next().unwrap_or_default();
    let digits: String = mantissa
        .chars()
        .filter(|character| character.is_ascii_digit())
        .collect();
    let significant = digits.trim_start_matches('0').trim_end_matches('0');
    if significant.len() > EXACT_DIGITS {
        return None;
    }
    let number: f64 = text.parse().ok()?;
    if significant.is_empty() {
        return Some(number);
    }
    let size = number.abs();
    (f64::MIN_POSITIVE..=LARGEST_NUMBER)
        .contains(&size)
        .then_some(number)
}

/// `YYYY-MM-DD`, with `HH:MM:SS` and up to milliseconds, without a zone, from 1900-03-01 to
/// 9999. Before that Excel counts a day that never was.
fn date(text: &str) -> Option<(ExcelDateTime, DateShape)> {
    let (day_text, time_text) = match text.split_once([' ', 'T']) {
        Some((day, time)) => (day, Some(time)),
        None => (text, None),
    };
    let [year, month, day] = fields(day_text, '-', [4, 2, 2])?;
    if (year, month) < (1900, 3) {
        return None;
    }
    let date = ExcelDateTime::from_ymd(year, u8::try_from(month).ok()?, u8::try_from(day).ok()?);
    let date = date.ok()?;
    let Some(time_text) = time_text else {
        return Some((date, DateShape::Day));
    };
    let (clock, fraction) = match time_text.split_once('.') {
        Some((clock, fraction)) => (clock, Some(fraction)),
        None => (time_text, None),
    };
    let [hour, minute, second] = fields(clock, ':', [2, 2, 2])?;
    let milliseconds = match fraction {
        Some(fraction) => milliseconds(fraction)?,
        None => 0,
    };
    let date = date.and_hms_milli(
        hour,
        u8::try_from(minute).ok()?,
        u8::try_from(second).ok()?,
        milliseconds,
    );
    let shape = if milliseconds == 0 {
        DateShape::Seconds
    } else {
        DateShape::Milliseconds
    };
    Some((date.ok()?, shape))
}

/// Three numbers of fixed widths.
fn fields(text: &str, separator: char, widths: [usize; 3]) -> Option<[u16; 3]> {
    let mut parts = text.split(separator);
    let mut numbers = [0; 3];
    for (number, width) in numbers.iter_mut().zip(widths) {
        let part = parts.next()?;
        if part.len() != width || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        *number = part.parse().ok()?;
    }
    parts.next().is_none().then_some(numbers)
}

fn milliseconds(fraction: &str) -> Option<u16> {
    if fraction.is_empty() || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let significant = fraction.trim_end_matches('0');
    if significant.len() > 3 {
        return None;
    }
    format!("{significant:0<3}").parse().ok()
}

/// The text a cell can hold, and whether it had to be cut.
pub(super) fn fit(text: &str) -> (&str, bool) {
    if text.len() <= CELL_LIMIT {
        return (text, false);
    }
    let mut units = 0;
    for (start, character) in text.char_indices() {
        units += character.len_utf16();
        if units > CELL_LIMIT {
            return (text.get(..start).unwrap_or_default(), true);
        }
    }
    (text, false)
}
