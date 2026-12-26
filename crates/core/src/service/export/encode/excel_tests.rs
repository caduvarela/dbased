//! Workbooks read back by `calamine`, which shares no code with the writer.

use std::io::Cursor;

use calamine::{Data, Reader as _, Xlsx};
use dbased_commands::{ColumnMeta, DatabaseKind, ExportNote, Value};

use super::FileEncoder as _;
use super::excel::ExcelFile;
use super::excel_cell::CELL_LIMIT;
use super::text_tests::Shared;

fn columns(types: &[&str]) -> Vec<ColumnMeta> {
    types
        .iter()
        .enumerate()
        .map(|(index, type_name)| ColumnMeta {
            name: format!("c{index}"),
            type_name: (*type_name).to_owned(),
            nullable: None,
        })
        .collect()
}

fn written(
    header: bool,
    sheet_rows: u32,
    columns: &[ColumnMeta],
    rows: &[Vec<Value>],
) -> (Xlsx<Cursor<Vec<u8>>>, Vec<ExportNote>) {
    let file = Shared::default();
    let mut encoder = Box::new(ExcelFile::with_sheet_rows(
        header,
        DatabaseKind::Postgres,
        file.output(),
        sheet_rows,
    ));
    encoder.begin(columns, None).unwrap();
    for row in rows {
        encoder.row(row.clone()).unwrap();
    }
    let notes = encoder.finish().unwrap();
    (Xlsx::new(Cursor::new(file.bytes())).unwrap(), notes)
}

fn grid(workbook: &mut Xlsx<Cursor<Vec<u8>>>, sheet: &str) -> Vec<Vec<Data>> {
    let range = workbook.worksheet_range(sheet).unwrap();
    range.rows().map(<[Data]>::to_vec).collect()
}

/// One value written alone under its column type, as the reader sees it.
fn read_back(type_name: &str, value: Value) -> Data {
    let (mut workbook, _) = written(false, 10, &columns(&[type_name]), &[vec![value]]);
    let range = workbook.worksheet_range("Result").unwrap();
    range.get_value((0, 0)).cloned().unwrap_or(Data::Empty)
}

fn text(value: &str) -> Data {
    Data::String(value.to_owned())
}

fn assert_number(data: Data, expected: f64) {
    match data {
        Data::Float(number) => assert_eq!(number, expected),
        Data::Int(number) => assert_eq!(number as f64, expected),
        other => panic!("not a number: {other:?}"),
    }
}

#[test]
fn a_number_is_a_number_only_when_excel_keeps_it() {
    assert_number(read_back("int8", Value::Int(-42)), -42.0);
    assert_number(
        read_back("int8", Value::Int(999_999_999_999_999)),
        999_999_999_999_999.0,
    );
    assert_number(
        read_back("int8", Value::Int(1_000_000_000_000_000_000)),
        1e18,
    );
    assert_number(read_back("float8", Value::Float(1.5)), 1.5);
    assert_number(
        read_back("numeric", Value::Decimal("0.000123".into())),
        0.000_123,
    );
    assert_number(read_back("numeric", Value::Unknown("7".into())), 7.0);
    let kept_as_text = [
        (
            "int8",
            Value::Int(1_234_567_890_123_456),
            "1234567890123456",
        ),
        (
            "numeric",
            Value::Decimal("0.1234567890123456".into()),
            "0.1234567890123456",
        ),
        ("numeric", Value::Decimal("NaN".into()), "NaN"),
        ("numeric", Value::Decimal("1e400".into()), "1e400"),
        ("float8", Value::Float(0.1 + 0.2), "0.30000000000000004"),
        ("float8", Value::Float(f64::NEG_INFINITY), "-Infinity"),
        ("float8", Value::Float(f64::NAN), "NaN"),
        ("text", Value::Unknown("7".into()), "7"),
        ("text", Value::Text("007".into()), "007"),
    ];
    for (type_name, value, expected) in kept_as_text {
        assert_eq!(read_back(type_name, value), text(expected), "{expected}");
    }
}

#[test]
fn a_date_is_a_date_only_from_march_1900_without_a_zone() {
    let dates = [
        ("1900-03-01", 61.0),
        ("2026-12-26", 46_382.0),
        ("2026-12-26 12:00:00", 46_382.5),
        ("2026-12-26T06:00:00.000000", 46_382.25),
        ("2026-12-26 00:00:00.500", 46_382.0 + 0.5 / 86_400.0),
        ("9999-12-31", 2_958_465.0),
    ];
    for (written, serial) in dates {
        match read_back("timestamp", Value::Timestamp(written.into())) {
            Data::DateTime(date) => assert!(
                (date.as_f64() - serial).abs() < 1e-8,
                "{written}: {}",
                date.as_f64()
            ),
            other => panic!("{written}: {other:?}"),
        }
    }
    let kept_as_text = [
        "1900-02-28",
        "0001-01-01",
        "10000-01-01",
        "2026-12-26 10:00:00+00",
        "2026-12-26 10:00:00-03:30",
        "2026-12-26T10:00:00Z",
        "2026-12-26 10:00:00.1234",
        "2026-02-30",
        "0000-00-00",
        "2026-12-26 BC",
        "infinity",
        "26.12.2026",
    ];
    for written in kept_as_text {
        let value = Value::Timestamp(written.into());
        assert_eq!(read_back("timestamp", value), text(written), "{written}");
    }
}

#[test]
fn text_stays_text_and_null_stays_empty() {
    assert_eq!(read_back("bool", Value::Bool(true)), Data::Bool(true));
    assert_eq!(read_back("text", Value::Null), Data::Empty);
    let same = [
        "=1+1",
        "+1",
        "@cmd",
        "  padded  ",
        "two\nlines\ttab",
        "<a & \"b\">",
        "日本 😀",
    ];
    for value in same {
        assert_eq!(read_back("text", Value::Text(value.into())), text(value));
    }
    assert_eq!(
        read_back("bytea", Value::Bytes(vec![0, 255])),
        text("\\x00ff")
    );
    assert_eq!(
        read_back("json", Value::Json("{\"a\":1}".into())),
        text("{\"a\":1}")
    );
}

#[test]
fn a_formula_is_never_written() {
    let rows = [vec![Value::Text("=1+1".into())]];
    let (mut workbook, _) = written(true, 10, &columns(&["text"]), &rows);
    let formulas = workbook.worksheet_formula("Result").unwrap();
    assert!(
        formulas
            .used_cells()
            .all(|(_, _, formula)| formula.is_empty())
    );
}

#[test]
fn rows_past_the_limit_go_on_in_the_next_sheet() {
    let rows: Vec<Vec<Value>> = (0..5).map(|n| vec![Value::Int(n)]).collect();
    let (mut workbook, notes) = written(true, 3, &columns(&["int8"]), &rows);
    assert_eq!(workbook.sheet_names(), ["Result", "Result 2", "Result 3"]);
    let header = text("c0");
    let number = |n: f64| Data::Float(n);
    assert_eq!(
        grid(&mut workbook, "Result"),
        [[header.clone()], [number(0.0)], [number(1.0)]]
    );
    assert_eq!(grid(&mut workbook, "Result 3"), [[header], [number(4.0)]]);
    assert!(notes.is_empty());

    let (mut workbook, _) = written(false, 3, &columns(&["int8"]), &rows);
    assert_eq!(workbook.sheet_names(), ["Result", "Result 2"]);
    assert_eq!(grid(&mut workbook, "Result 2").len(), 2);
}

#[test]
fn the_sheet_break_also_holds_past_the_measured_rows() {
    let rows: Vec<Vec<Value>> = (0..250).map(|n| vec![Value::Int(n)]).collect();
    let (mut workbook, _) = written(true, 101, &columns(&["int8"]), &rows);
    assert_eq!(workbook.sheet_names(), ["Result", "Result 2", "Result 3"]);
    assert_eq!(grid(&mut workbook, "Result 2").len(), 101);
    assert_eq!(grid(&mut workbook, "Result 3").len(), 51);
}

#[test]
fn long_texts_are_cut_and_counted() {
    let exact = "a".repeat(CELL_LIMIT);
    // @NOTE: an emoji takes two of the units Excel counts.
    let emoji = format!("{}😀", "b".repeat(CELL_LIMIT - 1));
    let rows = [
        vec![Value::Text(exact.clone())],
        vec![Value::Text(format!("{exact}z"))],
        vec![Value::Text(emoji)],
    ];
    let (mut workbook, notes) = written(false, 10, &columns(&["text"]), &rows);
    let cells = grid(&mut workbook, "Result");
    assert_eq!(cells[0][0], text(&exact));
    assert_eq!(cells[1][0], text(&exact));
    assert_eq!(cells[2][0], text(&"b".repeat(CELL_LIMIT - 1)));
    assert_eq!(notes, [ExportNote::ValuesCut(2)]);
}

#[test]
fn a_result_without_rows_keeps_its_header() {
    let (mut workbook, _) = written(true, 10, &columns(&["int8", "text"]), &[]);
    assert_eq!(grid(&mut workbook, "Result"), [[text("c0"), text("c1")]]);
}

#[test]
fn too_many_columns_are_refused() {
    let file = Shared::default();
    let mut encoder = ExcelFile::new(true, DatabaseKind::Postgres, file.output());
    let too_wide = vec!["int8"; 16_385];
    assert!(encoder.begin(&columns(&too_wide), None).is_err());
}

#[test]
fn large_rows_are_not_held_to_measure_the_widths() {
    let file = Shared::default();
    let mut encoder = ExcelFile::with_sheet_rows(true, DatabaseKind::Postgres, file.output(), 10);
    encoder.begin(&columns(&["bytea"]), None).unwrap();
    let row = vec![Value::Bytes(vec![7; 3 * 1024 * 1024])];
    encoder.row(row.clone()).unwrap();
    assert!(encoder.holds_rows());
    encoder.row(row).unwrap();
    assert!(!encoder.holds_rows());
    let notes = Box::new(encoder).finish().unwrap();
    assert_eq!(notes, [ExportNote::ValuesCut(2)]);
}
