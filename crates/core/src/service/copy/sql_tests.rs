//! The SQL forms of 22.5: literals per database, `INSERT` and `IN` lists.

use dbased_commands::{CopyFormat, CopyNote, CopyOutcome, DatabaseKind, Value};

use super::tests::{KINDS, browse_job, copied, item, job, outcome, text};

#[test]
fn literals_follow_each_database() {
    let text_value = |value: &str| Value::Text(value.into());
    // Value, then Postgres, MySQL and SQLite.
    let cases: Vec<(Value, [&str; 3])> = vec![
        (Value::Null, ["NULL"; 3]),
        (Value::Int(-7), ["-7"; 3]),
        (Value::Float(2.0), ["2.0"; 3]),
        (Value::Decimal("10.50".into()), ["10.50"; 3]),
        (Value::Decimal("007".into()), ["'007'"; 3]),
        (Value::Bool(true), ["true", "1", "1"]),
        (
            Value::Bytes(vec![0, 255]),
            ["'\\x00ff'", "X'00ff'", "X'00ff'"],
        ),
        (text_value("o'neil"), ["'o''neil'"; 3]),
        (
            text_value("a\\b\0\u{1a}"),
            ["'a\\b\0\u{1a}'", "'a\\\\b\\0\\Z'", "'a\\b\0\u{1a}'"],
        ),
        (Value::Date("2026-12-26".into()), ["'2026-12-26'"; 3]),
        (Value::Json("{\"a\":1}".into()), ["'{\"a\":1}'"; 3]),
    ];
    for (value, expected) in cases {
        for (kind, expected) in KINDS.into_iter().zip(expected) {
            let rows = vec![vec![value.clone()]];
            let built = job(kind, &[("c", "TEXT")], rows, CopyFormat::SqlInsert);
            let written = text(&built);
            let statement = written
                .lines()
                .last()
                .and_then(|line| line.split_once("VALUES ("))
                .and_then(|(_, rest)| rest.strip_suffix(");"));
            assert_eq!(statement, Some(expected), "{value:?} on {kind:?}");
        }
    }
}

#[test]
fn values_that_are_not_finite_are_spelled_per_database() {
    let cases = [
        (DatabaseKind::Postgres, "('Infinity', '-Infinity', 'NaN')"),
        (DatabaseKind::Sqlite, "(9e999, -9e999, NaN)"),
    ];
    for (kind, expected) in cases {
        let numbers = [f64::INFINITY, f64::NEG_INFINITY, f64::NAN];
        // @NOTE: SQLite stores a NaN as NULL, so it never reads one back.
        let taken = if kind == DatabaseKind::Sqlite { 2 } else { 3 };
        let rows = numbers[..taken]
            .iter()
            .map(|number| vec![Value::Float(*number)])
            .collect();
        let built = job(kind, &[("c", "REAL")], rows, CopyFormat::SqlInList);
        let expected = expected.replace(", NaN)", ")");
        assert_eq!(text(&built), expected);
    }
}

#[test]
fn mysql_says_what_its_backslashes_assume() {
    let rows = vec![vec![Value::Text("a\\".into())]];
    let built = job(
        DatabaseKind::MySql,
        &[("c", "TEXT")],
        rows.clone(),
        CopyFormat::SqlInsert,
    );
    let written = text(&built);
    let mut lines = written.lines();
    assert!(lines.next().is_some_and(|line| line.starts_with("-- ")));
    assert_eq!(
        lines.next(),
        Some("INSERT INTO <table> (`c`) VALUES ('a\\\\');")
    );
    let list = job(
        DatabaseKind::MySql,
        &[("c", "TEXT")],
        rows,
        CopyFormat::SqlInList,
    );
    assert_eq!(text(&list), "('a\\\\')");
}

#[test]
fn an_in_list_writes_each_value_once_and_counts_what_it_leaves_out() {
    let value = |number| vec![Value::Int(number)];
    let rows = vec![
        value(1),
        value(2),
        vec![Value::Null],
        value(1),
        value(3),
        value(2),
    ];
    let built = job(
        DatabaseKind::Postgres,
        &[("c", "INT8")],
        rows,
        CopyFormat::SqlInList,
    );
    let (written, rows, notes) = copied(&built);
    assert_eq!(written, "(1, 2, 3)");
    assert_eq!(rows, 6);
    assert_eq!(
        notes,
        [CopyNote::RepeatsLeftOut(2), CopyNote::NullsLeftOut(1)]
    );

    let nulls = vec![vec![Value::Null], vec![Value::Null]];
    let built = job(
        DatabaseKind::Postgres,
        &[("c", "INT8")],
        nulls,
        CopyFormat::SqlInList,
    );
    let expected = CopyOutcome::Nothing {
        notes: vec![CopyNote::NullsLeftOut(2)],
    };
    assert_eq!(outcome(&built), expected);
}

#[test]
fn an_in_list_breaks_its_lines_at_a_hundred_characters() {
    let rows = (100..200).map(|number| vec![Value::Int(number)]).collect();
    let built = job(
        DatabaseKind::Postgres,
        &[("c", "INT8")],
        rows,
        CopyFormat::SqlInList,
    );
    let written = text(&built);
    assert!(written.lines().count() > 1);
    assert!(written.lines().all(|line| line.len() <= 100), "{written}");
    assert!(written.lines().next().is_some_and(|line| line.len() > 95));
    let numbers: Vec<i64> = written
        .trim_matches(['(', ')'])
        .split(',')
        .map(|number| number.trim().parse().unwrap())
        .collect();
    assert_eq!(numbers, (100..200).collect::<Vec<i64>>());
}

#[test]
fn an_insert_of_a_table_leaves_generated_columns_out_and_overrides_identity() {
    let built = browse_job(vec![item(1, "pen")], CopyFormat::SqlInsert);
    let (written, _, notes) = copied(&built);
    assert_eq!(
        written,
        "INSERT INTO \"shop\".\"items\" (\"id\", \"name\", \"stock\", \"on_sale\") \
         OVERRIDING SYSTEM VALUE VALUES (1, 'pen', 2, false);"
    );
    assert_eq!(notes, [CopyNote::GeneratedLeftOut(1)]);

    let mut built = browse_job(vec![item(1, "pen")], CopyFormat::SqlInsert);
    built.selection.columns = vec![4];
    let expected = CopyOutcome::Nothing {
        notes: vec![CopyNote::GeneratedLeftOut(1)],
    };
    assert_eq!(outcome(&built), expected);
}
