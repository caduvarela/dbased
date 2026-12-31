use std::sync::{Arc, Mutex, RwLock};

use dbased_commands::{
    ColumnMeta, CopyFormat, CopyOutcome, CopySelection, DatabaseKind, ExportFormat, ExportNote,
    Value,
};
use tokio_util::sync::CancellationToken;

use super::{Output, SqlForms, encoder_for};
use crate::TableRef;
use crate::browse::EditDialect;
use crate::drivers::{mysql, postgres, sqlite};
use crate::service::copy::{
    CopyJob, Origin, QueryOrigin, ResultSource, SourceTarget, TargetColumn, run_copy,
};

/// A file in memory that the test can still read once the encoder has taken it.
#[derive(Clone, Default)]
pub(super) struct Shared(Arc<Mutex<Vec<u8>>>);

impl Shared {
    pub fn output(&self) -> Output {
        Box::new(self.clone())
    }

    pub fn bytes(&self) -> Vec<u8> {
        self.0.lock().unwrap().clone()
    }
}

impl std::io::Write for Shared {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn columns(types: &[(&str, &str)]) -> Vec<ColumnMeta> {
    types
        .iter()
        .map(|(name, type_name)| ColumnMeta {
            name: (*name).to_owned(),
            type_name: (*type_name).to_owned(),
            nullable: None,
        })
        .collect()
}

fn dialect_of(kind: DatabaseKind) -> &'static dyn EditDialect {
    match kind {
        DatabaseKind::Postgres => postgres::test_dialect(),
        DatabaseKind::MySql => mysql::test_dialect(),
        DatabaseKind::Sqlite => sqlite::test_dialect(),
    }
}

fn exported(
    format: &ExportFormat,
    kind: DatabaseKind,
    columns: &[ColumnMeta],
    rows: &[Vec<Value>],
    found: Option<&SourceTarget>,
) -> (String, Vec<ExportNote>) {
    let file = Shared::default();
    let forms = SqlForms {
        kind,
        dialect: Some(dialect_of(kind)),
    };
    let mut encoder = encoder_for(format, forms, file.output()).unwrap();
    encoder.begin(columns, found).unwrap();
    for row in rows {
        encoder.row(row.clone()).unwrap();
    }
    let notes = encoder.finish().unwrap();
    (String::from_utf8(file.bytes()).unwrap(), notes)
}

fn copied(
    format: CopyFormat,
    kind: DatabaseKind,
    columns: &[ColumnMeta],
    rows: &[Vec<Value>],
) -> String {
    let source = ResultSource {
        columns: columns.to_vec(),
        kind,
        dialect: Some(dialect_of(kind)),
        origin: Origin::Query(QueryOrigin::default()),
    };
    let job = CopyJob {
        rows: Arc::new(RwLock::new(rows.to_vec())),
        source: Arc::new(source),
        selection: CopySelection {
            rows: std::iter::once(0..rows.len() as u64).collect(),
            columns: (0..).take(columns.len()).collect(),
            staged: Vec::new(),
        },
        format,
        limit: u64::MAX,
        rows_per_read: 1,
        token: CancellationToken::new(),
        table: None,
    };
    match run_copy(&job).unwrap() {
        CopyOutcome::Ready(text) => text.text,
        other => panic!("no text: {other:?}"),
    }
}

fn matrix() -> (Vec<ColumnMeta>, Vec<Vec<Value>>) {
    let columns = columns(&[
        ("n", "int8"),
        ("flag", "bool"),
        ("big", "numeric"),
        ("f", "float8"),
        ("t", "text"),
        ("b", "bytea"),
        ("doc", "json"),
    ]);
    let rows = vec![
        vec![
            Value::Int(-7),
            Value::Bool(true),
            Value::Decimal("12345678901234567890.5".into()),
            Value::Float(f64::INFINITY),
            Value::Text("o'n\"e\n".into()),
            Value::Bytes(vec![0, 255]),
            Value::Json("{\"a\":\n 1}".into()),
        ],
        vec![Value::Null; 7],
    ];
    (columns, rows)
}

#[test]
fn json_is_the_array_a_copy_gives() {
    let (columns, rows) = matrix();
    let kind = DatabaseKind::Postgres;
    let (text, notes) = exported(&ExportFormat::Json, kind, &columns, &rows, None);
    let expected = "[\n{\"n\": -7, \"flag\": true, \"big\": 12345678901234567890.5, \
                    \"f\": \"Infinity\", \"t\": \"o'n\\\"e\\n\", \"b\": \"\\\\x00ff\", \
                    \"doc\": {\"a\":\n 1}},\n{\"n\": null, \"flag\": null, \"big\": null, \
                    \"f\": null, \"t\": null, \"b\": null, \"doc\": null}\n]";
    assert_eq!(text, expected);
    assert_eq!(text, copied(CopyFormat::Json, kind, &columns, &rows));
    assert!(notes.is_empty());
}

#[test]
fn json_lines_keeps_every_object_on_its_line() {
    let (columns, rows) = matrix();
    let (text, _) = exported(
        &ExportFormat::JsonLines,
        DatabaseKind::Postgres,
        &columns,
        &rows,
        None,
    );
    let expected = "{\"n\": -7, \"flag\": true, \"big\": 12345678901234567890.5, \
                    \"f\": \"Infinity\", \"t\": \"o'n\\\"e\\n\", \"b\": \"\\\\x00ff\", \
                    \"doc\": {\"a\":  1}}\n{\"n\": null, \"flag\": null, \"big\": null, \
                    \"f\": null, \"t\": null, \"b\": null, \"doc\": null}\n";
    assert_eq!(text, expected);
}

#[test]
fn a_result_without_rows_is_an_empty_document() {
    let columns = columns(&[("n", "int8")]);
    let kind = DatabaseKind::Postgres;
    let insert = ExportFormat::SqlInsert { table: "t".into() };
    for (format, expected) in [
        (ExportFormat::Json, "[\n]"),
        (ExportFormat::JsonLines, ""),
        (insert, ""),
    ] {
        assert_eq!(exported(&format, kind, &columns, &[], None).0, expected);
    }
}

#[test]
fn the_typed_table_name_is_quoted_by_the_dialect() {
    let columns = columns(&[("id", "int8")]);
    let rows = vec![vec![Value::Int(1)]];
    let cases = [
        (
            DatabaseKind::Postgres,
            "public.users",
            "\"public\".\"users\"",
        ),
        (DatabaseKind::MySql, "shop.users", "`shop`.`users`"),
        (DatabaseKind::Sqlite, " users ", "\"users\""),
        (
            DatabaseKind::Postgres,
            "x\"; DROP TABLE y; --",
            "\"x\"\"; DROP TABLE y; --\"",
        ),
    ];
    for (kind, typed, quoted) in cases {
        let format = ExportFormat::SqlInsert {
            table: typed.into(),
        };
        let (text, _) = exported(&format, kind, &columns, &rows, None);
        let column = dialect_of(kind).quote_identifier("id");
        assert_eq!(text, format!("INSERT INTO {quoted} ({column}) VALUES (1);"));
    }
}

#[test]
fn inserts_are_the_statements_a_copy_gives() {
    let (columns, rows) = matrix();
    for kind in [DatabaseKind::Postgres, DatabaseKind::Sqlite] {
        let format = ExportFormat::SqlInsert { table: "t".into() };
        let (text, _) = exported(&format, kind, &columns, &rows, None);
        let copied = copied(CopyFormat::SqlInsert, kind, &columns, &rows);
        assert_eq!(text, copied.replace("<table>", "\"t\""), "{kind:?}");
    }
}

#[test]
fn a_mysql_file_says_what_its_backslashes_assume() {
    let columns = columns(&[("t", "VARCHAR")]);
    let rows = vec![
        vec![Value::Text("plain".into())],
        vec![Value::Text("a\\b".into())],
        vec![Value::Text("c\\d".into())],
    ];
    let format = ExportFormat::SqlInsert { table: "t".into() };
    let (text, _) = exported(&format, DatabaseKind::MySql, &columns, &rows, None);
    let expected = "INSERT INTO `t` (`t`) VALUES ('plain');\n\
                    -- literals assume default backslash escapes (no NO_BACKSLASH_ESCAPES)\n\
                    INSERT INTO `t` (`t`) VALUES ('a\\\\b');\n\
                    INSERT INTO `t` (`t`) VALUES ('c\\\\d');";
    assert_eq!(text, expected);
}

#[test]
fn the_found_table_gives_its_own_columns_when_it_is_the_one_named() {
    let columns = columns(&[("alias", "int8"), ("twice", "int8")]);
    let rows = vec![vec![Value::Int(1), Value::Int(2)]];
    let column = |name: &str, generated, identity_always| TargetColumn {
        name: name.into(),
        generated,
        identity_always,
    };
    let found = SourceTarget {
        table: TableRef {
            schema: "public".into(),
            name: "users".into(),
        },
        columns: vec![column("id", false, true), column("double", true, false)],
    };
    for typed in ["users", "public.users"] {
        let format = ExportFormat::SqlInsert {
            table: typed.into(),
        };
        let (text, notes) = exported(
            &format,
            DatabaseKind::Postgres,
            &columns,
            &rows,
            Some(&found),
        );
        assert!(
            text.ends_with("(\"id\") OVERRIDING SYSTEM VALUE VALUES (1);"),
            "{text}"
        );
        assert_eq!(notes, [ExportNote::GeneratedLeftOut(1)]);
    }
    let other = ExportFormat::SqlInsert {
        table: "backup.users".into(),
    };
    let (text, notes) = exported(
        &other,
        DatabaseKind::Postgres,
        &columns,
        &rows,
        Some(&found),
    );
    assert_eq!(
        text,
        "INSERT INTO \"backup\".\"users\" (\"alias\", \"twice\") VALUES (1, 2);"
    );
    assert!(notes.is_empty());
}

#[test]
fn csv_is_unchanged() {
    let columns = columns(&[("a", "text"), ("b", "text")]);
    let rows = vec![vec![Value::Null, Value::Text(String::new())]];
    let format = ExportFormat::Csv(Default::default());
    let (text, _) = exported(&format, DatabaseKind::Postgres, &columns, &rows, None);
    assert_eq!(text, "a,b\n,\"\"\n");
}
