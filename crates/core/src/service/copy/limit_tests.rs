//! The limit, cancelling and the time of a copy (docs/PROJECT.md 22.6, 22.8).

use std::time::{Duration, Instant};

use dbased_commands::{CopyFormat, CopyOutcome, DatabaseKind, Value};

use super::tests::{job, outcome, text};
use super::{CopyJob, run_copy};
use crate::CoreError;
use crate::service::results::ResultRows;

#[test]
fn the_limit_holds_to_the_byte_in_every_format() {
    let rows: Vec<Vec<Value>> = (0..5)
        .map(|number| vec![Value::Text(format!("value \\ {number}"))])
        .collect();
    let formats = [
        CopyFormat::Text,
        CopyFormat::TextWithHeaders,
        CopyFormat::Csv,
        CopyFormat::Json,
        CopyFormat::Markdown,
        CopyFormat::SqlInsert,
        CopyFormat::SqlInList,
    ];
    for format in formats {
        let mut built = job(DatabaseKind::MySql, &[("c", "TEXT")], rows.clone(), format);
        let length = text(&built).len() as u64;
        built.limit = length;
        assert_eq!(text(&built).len() as u64, length, "{format:?}");
        built.limit = length - 1;
        let expected = CopyOutcome::TooLarge { limit: length - 1 };
        assert_eq!(outcome(&built), expected, "{format:?}");
    }
}

#[test]
fn one_huge_value_is_refused_without_a_partial_text() {
    let limit = dbased_commands::Limits::default().copy_bytes();
    let huge = usize::try_from(limit).unwrap();
    let cases = [
        Value::Text("x".repeat(huge + 1)),
        Value::Bytes(vec![0; huge / 2 + 1]),
        // Fits as it is, but not once every quote is doubled.
        Value::Text(format!("\n{}", "\"".repeat(huge - 2))),
    ];
    for value in cases {
        for format in [CopyFormat::Text, CopyFormat::SqlInsert, CopyFormat::Json] {
            let rows = vec![vec![Value::Text("small".into())], vec![value.clone()]];
            let mut built = job(DatabaseKind::Sqlite, &[("c", "TEXT")], rows, format);
            built.limit = limit;
            let quoted_only = matches!(&value, Value::Text(text) if text.starts_with('\n'));
            // @NOTE: an SQL literal does not escape a double quote, so that one fits there.
            if quoted_only && format == CopyFormat::SqlInsert {
                continue;
            }
            assert_eq!(outcome(&built), CopyOutcome::TooLarge { limit });
        }
    }
}

/// Runs a job on another thread while this one holds the buffer, then lets it read.
fn run_while_locked(built: CopyJob, meanwhile: impl FnOnce(&mut Vec<Vec<Value>>)) -> CopyOutcome {
    let rows: ResultRows = built.rows.clone();
    let mut buffer = rows.write().unwrap();
    let copying = std::thread::spawn(move || run_copy(&built).unwrap());
    meanwhile(&mut buffer);
    drop(buffer);
    copying.join().unwrap()
}

fn numbers(count: i64) -> Vec<Vec<Value>> {
    (0..count).map(|number| vec![Value::Int(number)]).collect()
}

#[test]
fn a_reload_during_a_copy_never_mixes_old_and_new_rows() {
    let built = job(
        DatabaseKind::Postgres,
        &[("c", "INT8")],
        numbers(3),
        CopyFormat::Text,
    );
    let token = built.token.clone();
    let outcome = run_while_locked(built, |buffer| {
        token.cancel();
        buffer.clear();
        buffer.extend(numbers(3));
    });
    assert_eq!(outcome, CopyOutcome::Cancelled);
}

#[test]
fn a_buffer_that_shrank_ends_the_copy() {
    let mut built = job(
        DatabaseKind::Postgres,
        &[("c", "INT8")],
        numbers(5_000),
        CopyFormat::Text,
    );
    built.rows_per_read = 1;
    built.limit = u64::MAX;
    let rows = built.rows.clone();
    let copying = std::thread::spawn(move || run_copy(&built));
    rows.write().unwrap().clear();
    let outcome = copying.join().unwrap();
    // @NOTE: the clear may land before the check of the selection, during the copy or after.
    match outcome {
        Ok(CopyOutcome::Cancelled) | Err(CoreError::InvalidSelection(_)) => {}
        Ok(CopyOutcome::Ready(copied)) => assert_eq!(copied.text.lines().count(), 5_000),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn a_query_keeps_appending_while_its_rows_are_copied() {
    let mut built = job(
        DatabaseKind::Postgres,
        &[("c", "INT8")],
        numbers(2_000),
        CopyFormat::Text,
    );
    built.rows_per_read = 1;
    let rows = built.rows.clone();
    let copying = std::thread::spawn(move || run_copy(&built).unwrap());
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut appended = 0;
    while !copying.is_finished() && Instant::now() < deadline {
        rows.write().unwrap().push(vec![Value::Int(-1)]);
        appended += 1;
        std::thread::yield_now();
    }
    let CopyOutcome::Ready(copied) = copying.join().unwrap() else {
        panic!("expected a text");
    };
    assert_eq!(copied.rows, 2_000);
    assert_eq!(copied.text.lines().last(), Some("1999"));
    assert_eq!(rows.read().unwrap().len(), 2_000 + appended);
}

/// The time of 22.8; run with `--ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn time_of_a_hundred_thousand_rows() {
    let row = |number: i64| {
        vec![
            Value::Int(number),
            Value::Text(format!("name {number}")),
            Value::Bool(number % 2 == 0),
            Value::Decimal(format!("{number}.50")),
            Value::Date("2026-12-26".into()),
        ]
    };
    let named = [
        ("id", "INT8"),
        ("name", "TEXT"),
        ("flag", "BOOL"),
        ("price", "NUMERIC"),
        ("day", "DATE"),
    ];
    let rows: Vec<Vec<Value>> = (0..100_000).map(row).collect();
    let formats = [
        CopyFormat::Text,
        CopyFormat::Csv,
        CopyFormat::Json,
        CopyFormat::Markdown,
        CopyFormat::SqlInsert,
        CopyFormat::SqlInList,
    ];
    for format in formats {
        let mut built = job(DatabaseKind::Postgres, &named, rows.clone(), format);
        built.limit = u64::MAX;
        if format == CopyFormat::SqlInList {
            built.selection.columns = vec![0];
        }
        let started = Instant::now();
        let written = text(&built);
        let elapsed = started.elapsed();
        println!("{format:?}: {elapsed:?}, {} bytes", written.len());
    }
}
