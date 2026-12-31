//! The formats of docs/PROJECT.md 22.5, cell by cell, and the limits of 22.6.

use std::sync::{Arc, RwLock};

use dbased_commands::{
    BrowseColumn, CellEdit, ColumnMeta, ColumnReadOnly, CopyFormat, CopyNote, CopyOutcome,
    CopySelection, DatabaseKind, EditValue, RowChange, Value,
};
use tokio_util::sync::CancellationToken;

use super::{CopyJob, Origin, QueryOrigin, ROWS_PER_READ, ResultSource, run_copy};
use crate::browse::{EditDialect, ShapeColumn, ShapeIdentity, TableKind, TableShape};
use crate::drivers::{mysql, postgres, sqlite};
use crate::{CoreError, TableRef};

pub(super) const KINDS: [DatabaseKind; 3] = [
    DatabaseKind::Postgres,
    DatabaseKind::MySql,
    DatabaseKind::Sqlite,
];

fn dialect_of(kind: DatabaseKind) -> &'static dyn EditDialect {
    match kind {
        DatabaseKind::Postgres => postgres::test_dialect(),
        DatabaseKind::MySql => mysql::test_dialect(),
        DatabaseKind::Sqlite => sqlite::test_dialect(),
    }
}

fn columns(named: &[(&str, &str)]) -> Vec<ColumnMeta> {
    named
        .iter()
        .map(|(name, type_name)| ColumnMeta {
            name: (*name).to_owned(),
            type_name: (*type_name).to_owned(),
            nullable: None,
        })
        .collect()
}

/// A job over every row and column of a query result.
pub(super) fn job(
    kind: DatabaseKind,
    named: &[(&str, &str)],
    rows: Vec<Vec<Value>>,
    format: CopyFormat,
) -> CopyJob {
    let selection = CopySelection {
        rows: std::iter::once(0..rows.len() as u64)
            .filter(|range| !range.is_empty())
            .collect(),
        columns: (0..named.len() as u32).collect(),
        staged: Vec::new(),
    };
    CopyJob {
        rows: Arc::new(RwLock::new(rows)),
        source: Arc::new(ResultSource {
            columns: columns(named),
            kind,
            dialect: Some(dialect_of(kind)),
            origin: Origin::Query(QueryOrigin::default()),
        }),
        selection,
        format,
        limit: 1 << 20,
        rows_per_read: ROWS_PER_READ,
        token: CancellationToken::new(),
        table: None,
    }
}

/// A browse of `shop.items`, whose columns say what the server takes.
pub(super) fn browse_job(rows: Vec<Vec<Value>>, format: CopyFormat) -> CopyJob {
    let shape_column = |name: &str, decode_type: &str, read_only| ShapeColumn {
        name: name.to_owned(),
        declared_type: decode_type.to_owned(),
        nullable: true,
        has_default: true,
        read_only,
        decode_type: decode_type.to_owned(),
        assign_type: None,
        collation: None,
    };
    let shape = TableShape {
        table: TableRef {
            schema: "shop".into(),
            name: "items".into(),
        },
        kind: TableKind::Table,
        columns: vec![
            shape_column("id", "INT8", Some(ColumnReadOnly::IdentityAlways)),
            shape_column("name", "TEXT", None),
            shape_column("stock", "INT4", None),
            shape_column("on_sale", "BOOL", None),
            shape_column("label", "TEXT", Some(ColumnReadOnly::Generated)),
        ],
        identity: ShapeIdentity::PrimaryKey { columns: vec![0] },
        read_only: None,
        rows_from_children: false,
        row_estimate: None,
        filter: Vec::new(),
    };
    let named: Vec<BrowseColumn> = shape
        .info(dbased_commands::ResultId {
            request: dbased_commands::RequestId(1),
            statement: 0,
        })
        .columns;
    let mut built = job(DatabaseKind::Postgres, &[], rows, format);
    built.selection.columns = (0..shape.columns.len() as u32).collect();
    built.source = Arc::new(ResultSource {
        columns: named.into_iter().map(|column| column.meta).collect(),
        kind: DatabaseKind::Postgres,
        dialect: Some(dialect_of(DatabaseKind::Postgres)),
        origin: Origin::Table(Arc::new(shape)),
    });
    built
}

pub(super) fn item(id: i64, name: &str) -> Vec<Value> {
    vec![
        Value::Int(id),
        Value::Text(name.into()),
        Value::Int(2),
        Value::Bool(false),
        Value::Text(format!("{name}!")),
    ]
}

pub(super) fn outcome(job: &CopyJob) -> CopyOutcome {
    run_copy(job).unwrap()
}

pub(super) fn copied(job: &CopyJob) -> (String, u64, Vec<CopyNote>) {
    match outcome(job) {
        CopyOutcome::Ready(copied) => (copied.text, copied.rows, copied.notes),
        other => panic!("expected a text, got {other:?}"),
    }
}

pub(super) fn text(job: &CopyJob) -> String {
    copied(job).0
}

fn cell(column: u32, value: EditValue) -> CellEdit {
    CellEdit { column, value }
}

fn typed(column: u32, value: &str) -> CellEdit {
    cell(column, EditValue::Text(value.into()))
}

/// One value of one column named `c`, as `format` writes it, without the frame around it.
fn one_cell(type_name: &str, value: &Value, format: CopyFormat) -> String {
    let built = job(
        DatabaseKind::Postgres,
        &[("c", type_name)],
        vec![vec![value.clone()]],
        format,
    );
    let text = text(&built);
    let (before, after) = match format {
        CopyFormat::TextWithHeaders | CopyFormat::Csv => ("c\n", ""),
        CopyFormat::Json => ("[\n{\"c\": ", "}\n]"),
        CopyFormat::Markdown if built.source.columns[0].type_name == "TEXT" => {
            ("| c |\n| --- |\n| ", " |")
        }
        CopyFormat::Markdown => match type_name {
            "INT8" | "NUMERIC" | "FLOAT8" => ("| c |\n| ---: |\n| ", " |"),
            _ => ("| c |\n| --- |\n| ", " |"),
        },
        _ => ("", ""),
    };
    let inner = text
        .strip_prefix(before)
        .and_then(|rest| rest.strip_suffix(after));
    inner
        .unwrap_or_else(|| panic!("unexpected frame in {text:?}"))
        .to_owned()
}

#[test]
fn every_kind_of_value_is_written_as_the_table_of_22_5_says() {
    let text = |value: &str| Value::Text(value.into());
    let big = "18446744073709551615";
    // Type, value, then Text, CSV, JSON and Markdown.
    let cases: Vec<(&str, Value, [&str; 4])> = vec![
        ("TEXT", Value::Null, ["", "", "null", "NULL"]),
        ("TEXT", text(""), ["", "\"\"", "\"\"", ""]),
        ("TEXT", text("Ana"), ["Ana", "Ana", "\"Ana\"", "Ana"]),
        ("INT8", Value::Int(-7), ["-7", "-7", "-7", "-7"]),
        ("FLOAT8", Value::Float(1.5), ["1.5", "1.5", "1.5", "1.5"]),
        (
            "FLOAT8",
            Value::Float(f64::INFINITY),
            ["Infinity", "Infinity", "\"Infinity\"", "Infinity"],
        ),
        (
            "FLOAT8",
            Value::Unknown("NaN".into()),
            ["NaN", "NaN", "\"NaN\"", "NaN"],
        ),
        (
            "NUMERIC",
            Value::Decimal("1234567890123456789012.50".into()),
            [
                "1234567890123456789012.50",
                "1234567890123456789012.50",
                "1234567890123456789012.50",
                "1234567890123456789012.50",
            ],
        ),
        ("INT8", Value::Unknown(big.into()), [big, big, big, big]),
        (
            "NUMERIC",
            Value::Decimal("007".into()),
            ["007", "007", "\"007\"", "007"],
        ),
        (
            "money",
            Value::Unknown("$1.00".into()),
            ["$1.00", "$1.00", "\"$1.00\"", "$1.00"],
        ),
        ("TEXT", text("12"), ["12", "12", "\"12\"", "12"]),
        ("BOOL", Value::Bool(true), ["true", "true", "true", "true"]),
        (
            "BOOL",
            Value::Bool(false),
            ["false", "false", "false", "false"],
        ),
        (
            "TIMESTAMPTZ",
            Value::Timestamp("2026-12-26 10:00:00.5+00".into()),
            [
                "2026-12-26 10:00:00.5+00",
                "2026-12-26 10:00:00.5+00",
                "\"2026-12-26 10:00:00.5+00\"",
                "2026-12-26 10:00:00.5+00",
            ],
        ),
        (
            "DATE",
            Value::Date("0000-00-00".into()),
            ["0000-00-00", "0000-00-00", "\"0000-00-00\"", "0000-00-00"],
        ),
        (
            "UUID",
            Value::Uuid("0-1".into()),
            ["0-1", "0-1", "\"0-1\"", "0-1"],
        ),
        (
            "JSONB",
            Value::Json("{\"a\": [1, null]}".into()),
            [
                "{\"a\": [1, null]}",
                "\"{\"\"a\"\": [1, null]}\"",
                "{\"a\": [1, null]}",
                "{\"a\": [1, null]}",
            ],
        ),
        (
            "JSON",
            Value::Json("{broken".into()),
            ["{broken", "{broken", "\"{broken\"", "{broken"],
        ),
        (
            "BYTEA",
            Value::Bytes(vec![0, 255]),
            ["\\x00ff", "\\x00ff", "\"\\\\x00ff\"", "\\x00ff"],
        ),
        (
            "TEXT",
            text("a\tb"),
            ["\"a\tb\"", "a\tb", "\"a\\tb\"", "a\tb"],
        ),
        (
            "TEXT",
            text("one\ntwo"),
            [
                "\"one\ntwo\"",
                "\"one\ntwo\"",
                "\"one\\ntwo\"",
                "one<br>two",
            ],
        ),
        (
            "TEXT",
            text("one\r\ntwo\rthree"),
            [
                "\"one\r\ntwo\rthree\"",
                "\"one\r\ntwo\rthree\"",
                "\"one\\r\\ntwo\\rthree\"",
                "one<br>two<br>three",
            ],
        ),
        (
            "TEXT",
            text("\"q\""),
            ["\"\"\"q\"\"\"", "\"\"\"q\"\"\"", "\"\\\"q\\\"\"", "\"q\""],
        ),
        (
            "TEXT",
            text("say \"hi\", ok"),
            [
                "say \"hi\", ok",
                "\"say \"\"hi\"\", ok\"",
                "\"say \\\"hi\\\", ok\"",
                "say \"hi\", ok",
            ],
        ),
        (
            "TEXT",
            text("a|<b> *c* _d_ =1"),
            [
                "a|<b> *c* _d_ =1",
                "a|<b> *c* _d_ =1",
                "\"a|<b> *c* _d_ =1\"",
                "a\\|&lt;b> *c* _d_ =1",
            ],
        ),
        (
            "TEXT",
            text("ação 日本"),
            ["ação 日本", "ação 日本", "\"ação 日本\"", "ação 日本"],
        ),
    ];
    let formats = [
        CopyFormat::Text,
        CopyFormat::Csv,
        CopyFormat::Json,
        CopyFormat::Markdown,
    ];
    for (type_name, value, expected) in cases {
        for (format, expected) in formats.into_iter().zip(expected) {
            let written = one_cell(type_name, &value, format);
            assert_eq!(written, expected, "{value:?} as {format:?}");
        }
    }
}

#[test]
fn each_format_has_its_shape() {
    let named = [("id", "INT8"), ("name", "TEXT")];
    let rows = vec![
        vec![Value::Int(1), Value::Text("Ana".into())],
        vec![Value::Int(2), Value::Null],
    ];
    let shaped = |format| text(&job(DatabaseKind::Postgres, &named, rows.clone(), format));
    assert_eq!(shaped(CopyFormat::Text), "1\tAna\n2\t");
    assert_eq!(shaped(CopyFormat::TextWithHeaders), "id\tname\n1\tAna\n2\t");
    assert_eq!(shaped(CopyFormat::Csv), "id,name\n1,Ana\n2,");
    assert_eq!(
        shaped(CopyFormat::Json),
        "[\n{\"id\": 1, \"name\": \"Ana\"},\n{\"id\": 2, \"name\": null}\n]"
    );
    assert_eq!(
        shaped(CopyFormat::Markdown),
        "| id | name |\n| ---: | --- |\n| 1 | Ana |\n| 2 | NULL |"
    );
    assert_eq!(
        shaped(CopyFormat::SqlInsert),
        "INSERT INTO <table> (\"id\", \"name\") VALUES (1, 'Ana');\n\
         INSERT INTO <table> (\"id\", \"name\") VALUES (2, NULL);"
    );
}

#[test]
fn headers_are_quoted_and_escaped_like_values() {
    let named = [("a\tb|<", "TEXT")];
    let shaped = |format| {
        text(&job(
            DatabaseKind::Postgres,
            &named,
            vec![vec![Value::Null]],
            format,
        ))
    };
    assert_eq!(shaped(CopyFormat::TextWithHeaders), "\"a\tb|<\"\n");
    assert_eq!(
        shaped(CopyFormat::Markdown),
        "| a\tb\\|&lt; |\n| --- |\n| NULL |"
    );
}

#[test]
fn repeated_column_names_stay_apart_in_json() {
    let named = [("id", "INT8"), ("id", "INT8")];
    let rows = vec![vec![Value::Int(1), Value::Int(2)]];
    let built = job(DatabaseKind::Postgres, &named, rows, CopyFormat::Json);
    assert_eq!(text(&built), "[\n{\"id\": 1, \"id_2\": 2}\n]");
}

fn staged_job(format: CopyFormat) -> CopyJob {
    let mut built = browse_job(vec![item(1, "pen"), item(2, "ink")], format);
    built.selection.columns = vec![0, 1, 2, 3];
    built.selection.staged = vec![
        RowChange::Insert {
            cells: vec![typed(1, "new"), typed(2, "007"), typed(3, "true")],
        },
        RowChange::Insert { cells: Vec::new() },
        RowChange::Update {
            row: 1,
            cells: vec![typed(1, ""), typed(2, "12"), cell(3, EditValue::Null)],
        },
    ];
    built
}

#[test]
fn what_is_on_screen_is_what_is_copied() {
    assert_eq!(
        text(&staged_job(CopyFormat::Text)),
        "\tnew\t007\ttrue\n\t\t\t\n1\tpen\t2\tfalse\n2\t\t12\t"
    );
    assert_eq!(
        text(&staged_job(CopyFormat::Csv)),
        "id,name,stock,on_sale\n,new,007,true\n,,,\n1,pen,2,false\n2,\"\",12,"
    );
    assert_eq!(
        text(&staged_job(CopyFormat::Json)),
        "[\n{\"name\": \"new\", \"stock\": \"007\", \"on_sale\": true},\n{},\n\
         {\"id\": 1, \"name\": \"pen\", \"stock\": 2, \"on_sale\": false},\n\
         {\"id\": 2, \"name\": \"\", \"stock\": 12, \"on_sale\": null}\n]"
    );
    assert!(
        text(&staged_job(CopyFormat::Markdown)).contains("|  | new | 007 | true |\n|  |  |  |  |")
    );
    let (written, rows, _) = copied(&staged_job(CopyFormat::SqlInsert));
    assert_eq!(rows, 4);
    let statements: Vec<&str> = written.lines().collect();
    assert_eq!(
        statements[0],
        "INSERT INTO \"shop\".\"items\" (\"name\", \"stock\", \"on_sale\") \
         VALUES ('new', '007', true);"
    );
    assert_eq!(
        statements[1],
        "INSERT INTO \"shop\".\"items\" DEFAULT VALUES;"
    );
    assert!(
        statements[3].ends_with("VALUES (2, '', 12, NULL);"),
        "{written}"
    );

    let mut list = staged_job(CopyFormat::SqlInList);
    list.selection.columns = vec![2];
    assert_eq!(text(&list), "('007', 2, 12)");
}

#[test]
fn only_the_selected_rows_and_columns_are_copied_in_order() {
    let rows = (0..10)
        .map(|number| vec![Value::Int(number), Value::Int(number * 10)])
        .collect();
    let mut built = job(
        DatabaseKind::Postgres,
        &[("a", "INT8"), ("b", "INT8")],
        rows,
        CopyFormat::Text,
    );
    built.selection.rows = vec![1..3, 7..8];
    built.selection.columns = vec![1, 0];
    built.rows_per_read = 1;
    let (written, rows, _) = copied(&built);
    assert_eq!(written, "10\t1\n20\t2\n70\t7");
    assert_eq!(rows, 3);
}

#[test]
fn a_selection_that_names_nothing_to_write_says_so() {
    let built = job(
        DatabaseKind::Postgres,
        &[("c", "INT8")],
        Vec::new(),
        CopyFormat::Csv,
    );
    assert_eq!(outcome(&built), CopyOutcome::Nothing { notes: Vec::new() });
}

#[test]
fn a_selection_outside_the_result_is_refused() {
    let base = || {
        job(
            DatabaseKind::Postgres,
            &[("c", "INT8"), ("d", "INT8")],
            vec![vec![Value::Int(1), Value::Int(2)]],
            CopyFormat::Text,
        )
    };
    let spoiled: [fn(&mut CopyJob); 7] = [
        |job| job.selection.columns.clear(),
        |job| job.selection.columns = vec![2],
        |job| job.selection.rows = std::iter::once(0..2).collect(),
        |job| job.selection.rows = vec![0..1, 0..1],
        |job| job.format = CopyFormat::SqlInList,
        |job| job.selection.staged = vec![RowChange::Delete { row: 0 }],
        |job| {
            job.selection.staged = vec![RowChange::Insert {
                cells: vec![cell(2, EditValue::Null)],
            }];
        },
    ];
    for spoil in spoiled {
        let mut built = base();
        spoil(&mut built);
        let refused = run_copy(&built);
        assert!(
            matches!(refused, Err(CoreError::InvalidSelection(_))),
            "{refused:?}"
        );
    }
}
