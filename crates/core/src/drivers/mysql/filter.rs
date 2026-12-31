//! MySQL turns a value it cannot read into `0` or `NULL` and only warns, so a filter value is
//! read here before it is compared (docs/PROJECT.md 33.1).

use dbased_commands::Value;

use crate::browse::ShapeColumn;

/// The digits a column keeps: before and after the point.
struct Digits {
    whole: usize,
    fraction: usize,
}

/// Whether the column's `CAST` reads the value as what it says.
pub(super) fn reads(column: &ShapeColumn, value: &Value) -> bool {
    match column.decode_type.as_str() {
        "GEOMETRY" => return false,
        // @NOTE: loaded as bytes, and compared as the number they make.
        "BIT" => return reads_bit(value),
        _ => {}
    }
    let Some(target) = column.assign_type.as_deref() else {
        return true;
    };
    let Some(text) = text_of(value) else {
        return false;
    };
    let (name, arguments) = split_type(target);
    match name {
        "SIGNED" => text.parse::<i64>().is_ok(),
        "UNSIGNED" => text.parse::<u64>().is_ok(),
        "DECIMAL" => reads_decimal(&text, digits_of(arguments)),
        "DOUBLE" => text.parse::<f64>().is_ok_and(f64::is_finite),
        "DATE" => is_date(&text),
        "DATETIME" => reads_date_time(&text, arguments),
        "TIME" => is_time(text.strip_prefix('-').unwrap_or(&text), arguments),
        "JSON" => serde_json::from_str::<serde_json::Value>(&text).is_ok(),
        _ => true,
    }
}

fn reads_bit(value: &Value) -> bool {
    match value {
        Value::Bytes(bytes) => bytes.len() <= 8,
        Value::Int(number) => *number >= 0,
        Value::Bool(_) => true,
        _ => false,
    }
}

/// The value as the text that is bound; `None` for bytes, which no converted type reads.
fn text_of(value: &Value) -> Option<String> {
    Some(match value {
        Value::Null | Value::Bytes(_) => return None,
        Value::Bool(flag) => u8::from(*flag).to_string(),
        Value::Int(number) => number.to_string(),
        Value::Float(number) => number.to_string(),
        Value::Decimal(text)
        | Value::Text(text)
        | Value::Timestamp(text)
        | Value::Date(text)
        | Value::Time(text)
        | Value::Uuid(text)
        | Value::Json(text)
        | Value::Unknown(text) => text.clone(),
    })
}

/// `DECIMAL(10,2)` as its name and `10,2`.
fn split_type(target: &str) -> (&str, Option<&str>) {
    match target.split_once('(') {
        Some((name, rest)) => (name, rest.strip_suffix(')')),
        None => (target, None),
    }
}

fn digits_of(arguments: Option<&str>) -> Digits {
    let mut numbers = arguments
        .unwrap_or_default()
        .split(',')
        .filter_map(|number| number.trim().parse::<usize>().ok());
    let precision = numbers.next().unwrap_or(10);
    let scale = numbers.next().unwrap_or(0);
    Digits {
        whole: precision.saturating_sub(scale),
        fraction: scale,
    }
}

fn all_digits(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit())
}

/// A number the column can hold without rounding or cutting it.
fn reads_decimal(text: &str, digits: Digits) -> bool {
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    if whole.is_empty() && fraction.is_empty() {
        return false;
    }
    all_digits(whole)
        && all_digits(fraction)
        && whole.trim_start_matches('0').len() <= digits.whole
        && fraction.trim_end_matches('0').len() <= digits.fraction
}

/// `YYYY-MM-DD`, zero dates included.
fn is_date(text: &str) -> bool {
    let mut parts = text.split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    year.len() == 4 && all_digits(year) && is_number_to(month, 12) && is_number_to(day, 31)
}

/// One or two digits, at most `highest`.
fn is_number_to(text: &str, highest: u32) -> bool {
    text.len() <= 2 && all_digits(text) && text.parse::<u32>().is_ok_and(|value| value <= highest)
}

fn reads_date_time(text: &str, precision: Option<&str>) -> bool {
    match text.split_once([' ', 'T']) {
        Some((date, time)) => {
            let hour = time.split(':').next().unwrap_or_default();
            is_date(date) && is_number_to(hour, 23) && is_time(time, precision)
        }
        None => is_date(text),
    }
}

/// `H:MM[:SS[.f]]`, with no more digits of a second than the column keeps.
fn is_time(text: &str, precision: Option<&str>) -> bool {
    let (clock, fraction) = text.split_once('.').unwrap_or((text, ""));
    let kept = precision
        .and_then(|precision| precision.parse::<usize>().ok())
        .unwrap_or(0);
    let mut parts = clock.split(':');
    let hours = parts.next().unwrap_or_default();
    let (Some(minutes), seconds, None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !hours.is_empty()
        && hours.len() <= 3
        && all_digits(hours)
        && is_number_to(minutes, 59)
        && seconds.is_none_or(|seconds| is_number_to(seconds, 59))
        && all_digits(fraction)
        && fraction.trim_end_matches('0').len() <= kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(decode_type: &str, assign_type: Option<&str>) -> ShapeColumn {
        ShapeColumn {
            name: "c".into(),
            declared_type: decode_type.into(),
            nullable: true,
            has_default: false,
            read_only: None,
            decode_type: decode_type.into(),
            assign_type: assign_type.map(str::to_owned),
            collation: None,
        }
    }

    fn check(column: &ShapeColumn, good: &[&str], bad: &[&str]) {
        for text in good {
            assert!(reads(column, &Value::Text((*text).into())), "{text:?}");
        }
        for text in bad {
            assert!(!reads(column, &Value::Text((*text).into())), "{text:?}");
        }
    }

    #[test]
    fn numbers_must_be_numbers_the_column_holds() {
        check(
            &column("INT", Some("SIGNED")),
            &["0", "-7"],
            &["", "1.5", "7a", "' OR 1=1", " 7"],
        );
        check(&column("INT UNSIGNED", Some("UNSIGNED")), &["7"], &["-7"]);
        check(
            &column("DECIMAL", Some("DECIMAL(5,2)")),
            &["1", "-123.45", "1.500", "0.5", ".5"],
            &["1234", "1.005", "1e3", "-", "."],
        );
        check(&column("DOUBLE", Some("DOUBLE")), &["1e3"], &["inf", "x"]);
    }

    #[test]
    fn dates_and_times_must_be_written_as_the_server_shows_them() {
        check(
            &column("DATE", Some("DATE")),
            &["2024-02-29", "0000-00-00"],
            &["2024-13-01", "2024-01-01 10:00:00", "yesterday"],
        );
        check(
            &column("DATETIME", Some("DATETIME(3)")),
            &["2024-01-01 10:00:00.125", "2024-01-01T10:00", "2024-01-01"],
            &["2024-01-01 24:00:00", "2024-01-01 10:00:00.1234"],
        );
        check(
            &column("TIME", Some("TIME")),
            &["-838:59:59", "10:00"],
            &["10", "10:61:00", "10:00:00.5"],
        );
    }

    #[test]
    fn text_takes_anything_and_bytes_only_fit_unconverted_columns() {
        check(&column("VARCHAR", None), &["' OR 1=1", ""], &[]);
        let bytes = Value::Bytes(vec![1]);
        assert!(reads(&column("BINARY", None), &bytes));
        assert!(reads(&column("BIT", None), &bytes));
        assert!(!reads(&column("INT", Some("SIGNED")), &bytes));
        check(&column("JSON", Some("JSON")), &["{}"], &["{"]);
        check(&column("GEOMETRY", None), &[], &["POINT(1 1)"]);
    }
}
