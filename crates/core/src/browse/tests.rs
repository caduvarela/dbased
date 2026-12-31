use dbased_commands::{
    BrowseReadOnly, CellEdit, ChangeSet, EditValue, FilterCondition, KeyMode, RowChange, RowFilter,
    SortDirection, SortKey, Value,
};

use super::fixtures::{items, loaded, primary_key};
use super::{
    Bind, BrowseRow, EditDialect, LoadedRow, PageCursor, Part, ShapeColumn, ShapeIdentity,
    TableShape, Template, check_filter, choose_identity, count_template, export_template,
    finish_page, page_template, plan_changes, render_preview, validate_changes,
};
use crate::CoreError;

/// Question-mark placeholders, double-quoted identifiers, values spelled by their `Debug`.
struct Plain;

impl EditDialect for Plain {
    fn quote_identifier(&self, identifier: &str) -> String {
        format!("\"{}\"", identifier.replace('"', "\"\""))
    }

    fn select_list(&self, shape: &TableShape) -> String {
        let names: Vec<String> = shape
            .columns
            .iter()
            .map(|column| self.quote_identifier(&column.name))
            .collect();
        names.join(", ")
    }

    fn assigned(&self, out: &mut Template, _column: &ShapeColumn, text: &str) {
        out.bind(Bind::Text(text.to_owned()));
    }

    fn key_operand(&self, out: &mut Template, _column: &ShapeColumn, value: &Value) {
        out.bind(Bind::Text(format!("{value:?}")));
    }

    fn value_match(&self, out: &mut Template, column: &ShapeColumn, value: &Value) {
        out.sql(&self.quote_identifier(&column.name)).sql(" IS ");
        out.bind(Bind::Text(format!("{value:?}")));
    }

    fn literal(&self, bind: &Bind) -> String {
        match bind {
            Bind::Text(text) => format!("'{text}'"),
            other => format!("{other:?}"),
        }
    }
}

fn rows_of(rows: Vec<LoadedRow>) -> impl Fn(u64) -> Option<LoadedRow> {
    move |index| rows.get(usize::try_from(index).ok()?).cloned()
}

fn set(key: KeyMode, changes: Vec<RowChange>) -> ChangeSet {
    ChangeSet { key, changes }
}

fn cell(column: u32, value: &str) -> CellEdit {
    CellEdit {
        column,
        value: EditValue::Text(value.to_owned()),
    }
}

fn update(row: u64, cells: Vec<CellEdit>) -> RowChange {
    RowChange::Update { row, cells }
}

fn two_rows() -> Vec<LoadedRow> {
    vec![loaded(1, "one", 10), loaded(2, "two", 20)]
}

fn reason(result: Result<(), CoreError>) -> &'static str {
    match result {
        Err(CoreError::InvalidChange(reason)) => reason,
        other => panic!("expected InvalidChange, got {other:?}"),
    }
}

fn validate(shape: &TableShape, changes: &ChangeSet) -> Result<(), CoreError> {
    let rows = rows_of(two_rows());
    validate_changes(&Plain, shape, changes, 2, &rows)
}

#[test]
fn every_invalid_change_set_names_its_reason() {
    let shape = items(primary_key());
    let keyless = items(ShapeIdentity::None);
    let mut view = items(ShapeIdentity::None);
    view.read_only = Some(BrowseReadOnly::View);
    let by_identity = |changes| set(KeyMode::Identity, changes);
    let cases: Vec<(&TableShape, ChangeSet, &str)> = vec![
        (
            &view,
            by_identity(vec![RowChange::Delete { row: 0 }]),
            "the browse is read-only",
        ),
        (
            &keyless,
            by_identity(vec![RowChange::Delete { row: 0 }]),
            "the table has no row identity",
        ),
        (
            &shape,
            set(KeyMode::AllColumns, vec![RowChange::Delete { row: 0 }]),
            "the all-columns key is only for tables without a row identity",
        ),
        (&shape, by_identity(Vec::new()), "the change set is empty"),
        (
            &shape,
            by_identity(vec![RowChange::Delete { row: 2 }]),
            "the row is not loaded",
        ),
        (
            &shape,
            by_identity(vec![
                RowChange::Delete { row: 1 },
                update(1, vec![cell(1, "x")]),
            ]),
            "a row is named twice",
        ),
        (
            &shape,
            by_identity(vec![update(0, Vec::new())]),
            "an update names no cells",
        ),
        (
            &shape,
            by_identity(vec![update(0, vec![cell(1, "a"), cell(1, "b")])]),
            "a column is named twice in one change",
        ),
        (
            &shape,
            by_identity(vec![RowChange::Insert {
                cells: vec![cell(2, "a"), cell(2, "b")],
            }]),
            "a column is named twice in one change",
        ),
        (
            &shape,
            by_identity(vec![update(0, vec![cell(9, "x")])]),
            "the column is not editable",
        ),
        (
            &shape,
            by_identity(vec![update(0, vec![cell(3, "x")])]),
            "the column is not editable",
        ),
        (
            &shape,
            by_identity(vec![update(
                0,
                vec![CellEdit {
                    column: 1,
                    value: EditValue::Default,
                }],
            )]),
            "only a new row can take the default",
        ),
    ];

    for (shape, changes, expected) in cases {
        assert_eq!(reason(validate(shape, &changes)), expected, "{changes:?}");
    }
}

#[test]
fn valid_change_sets_pass() {
    let shape = items(primary_key());
    let keyless = items(ShapeIdentity::None);
    let insert_default = RowChange::Insert {
        cells: vec![CellEdit {
            column: 1,
            value: EditValue::Default,
        }],
    };

    assert!(
        validate(
            &shape,
            &set(
                KeyMode::Identity,
                vec![
                    update(0, vec![cell(1, "x")]),
                    RowChange::Delete { row: 1 },
                    insert_default.clone(),
                    RowChange::Insert { cells: Vec::new() },
                ]
            )
        )
        .is_ok()
    );
    assert!(validate(&keyless, &set(KeyMode::AllColumns, vec![insert_default])).is_ok());
}

fn plan_sql(shape: &TableShape, changes: &ChangeSet) -> String {
    let rows = rows_of(two_rows());
    let plan = plan_changes(&Plain, shape, changes, &rows).unwrap();
    render_preview(&Plain, &plan)
}

#[test]
fn statements_run_deletes_then_updates_then_inserts() {
    let shape = items(primary_key());
    let changes = set(
        KeyMode::Identity,
        vec![
            RowChange::Insert {
                cells: vec![cell(0, "3")],
            },
            update(0, vec![cell(1, "uno"), cell(2, "11")]),
            RowChange::Delete { row: 1 },
            RowChange::Insert { cells: Vec::new() },
        ],
    );
    let rows = rows_of(two_rows());

    let plan = plan_changes(&Plain, &shape, &changes, &rows).unwrap();

    let positions: Vec<u32> = plan
        .statements
        .iter()
        .map(|statement| statement.change)
        .collect();
    assert_eq!(positions, [2, 1, 0, 3]);
    assert_eq!(
        plan_sql(&shape, &changes),
        "BEGIN;\n\
         \n\
         -- expects 1 row\n\
         DELETE FROM \"public\".\"items\" WHERE \"id\" = 'Int(2)' AND \"name\" IS 'Text(\"two\")' AND \"qty\" IS 'Int(20)' AND \"total\" IS 'Int(40)';\n\
         \n\
         -- expects 1 row\n\
         UPDATE \"public\".\"items\" SET \"name\" = 'uno', \"qty\" = '11' WHERE \"id\" = 'Int(1)' \
         AND \"name\" IS 'Text(\"one\")' AND \"qty\" IS 'Int(10)';\n\
         \n\
         -- expects 1 row\n\
         INSERT INTO \"public\".\"items\" (\"id\") VALUES ('3');\n\
         \n\
         -- expects 1 row\n\
         INSERT INTO \"public\".\"items\" DEFAULT VALUES;\n\
         \n\
         COMMIT;"
    );
}

#[test]
fn a_default_cell_leaves_the_column_out_of_the_insert() {
    let shape = items(primary_key());
    let changes = set(
        KeyMode::Identity,
        vec![RowChange::Insert {
            cells: vec![
                CellEdit {
                    column: 0,
                    value: EditValue::Default,
                },
                cell(1, "o'neil \"q\"\nline"),
                CellEdit {
                    column: 2,
                    value: EditValue::Null,
                },
            ],
        }],
    );

    let sql = plan_sql(&shape, &changes);

    assert!(sql.contains(
        "INSERT INTO \"public\".\"items\" (\"name\", \"qty\") VALUES ('o'neil \"q\"\nline', NULL);"
    ), "{sql}");
}

#[test]
fn the_all_columns_key_matches_every_loaded_value() {
    let shape = items(ShapeIdentity::None);
    let changes = set(KeyMode::AllColumns, vec![RowChange::Delete { row: 0 }]);

    let sql = plan_sql(&shape, &changes);

    assert!(sql.contains(
        "DELETE FROM \"public\".\"items\" WHERE \"id\" IS 'Int(1)' AND \"name\" IS 'Text(\"one\")' \
         AND \"qty\" IS 'Int(10)' AND \"total\" IS 'Int(20)';"
    ), "{sql}");
}

#[test]
fn a_rowid_identity_adds_the_full_row_match() {
    let shape = items(ShapeIdentity::RowId {
        alias: "rowid".to_owned(),
    });
    let mut row = loaded(1, "one", 10);
    row.rowid = Some(77);
    let rows = rows_of(vec![row]);
    let changes = set(KeyMode::Identity, vec![RowChange::Delete { row: 0 }]);

    let plan = plan_changes(&Plain, &shape, &changes, &rows).unwrap();

    let sql = plan.statements[0].template.render(&Plain);
    assert_eq!(
        sql,
        "DELETE FROM \"public\".\"items\" WHERE \"rowid\" = 'Int(77)' AND \"id\" IS 'Int(1)' \
         AND \"name\" IS 'Text(\"one\")' AND \"qty\" IS 'Int(10)' AND \"total\" IS 'Int(20)'"
    );
}

#[test]
fn odd_identifiers_are_quoted() {
    let mut shape = items(primary_key());
    shape.table.schema = "we\"ird schema".to_owned();
    shape.table.name = "t;drop table x".to_owned();
    shape.columns[1].name = "na\"me".to_owned();
    let changes = set(KeyMode::Identity, vec![update(0, vec![cell(1, "x")])]);

    let sql = plan_sql(&shape, &changes);

    assert!(
        sql.contains("UPDATE \"we\"\"ird schema\".\"t;drop table x\" SET \"na\"\"me\" = 'x'"),
        "{sql}"
    );
}

fn page(cursor: &PageCursor, shape: &TableShape, limit: u64) -> String {
    page_template(&Plain, shape, cursor, limit).render(&Plain)
}

#[test]
fn the_page_query_orders_by_the_key_and_asks_for_one_extra_row() {
    let shape = items(ShapeIdentity::PrimaryKey {
        columns: vec![1, 0],
    });

    assert_eq!(
        page(&PageCursor::Start, &shape, 200),
        "SELECT \"id\", \"name\", \"qty\", \"total\" FROM \"public\".\"items\" \
         ORDER BY \"items\".\"name\", \"items\".\"id\" LIMIT 201"
    );
    let after = PageCursor::After(vec![Value::Text("b".into()), Value::Int(4)]);
    assert_eq!(
        page(&after, &shape, 200),
        "SELECT \"id\", \"name\", \"qty\", \"total\" FROM \"public\".\"items\" \
         WHERE (\"items\".\"name\", \"items\".\"id\") > ('Text(\"b\")', 'Int(4)') \
         ORDER BY \"items\".\"name\", \"items\".\"id\" LIMIT 201"
    );
}

#[test]
fn a_keyless_table_pages_with_an_offset() {
    let shape = items(ShapeIdentity::None);

    assert_eq!(
        page(&PageCursor::Offset(400), &shape, 200),
        "SELECT \"id\", \"name\", \"qty\", \"total\" FROM \"public\".\"items\" LIMIT 201 OFFSET 400"
    );
}

#[test]
fn a_sorted_page_puts_the_chosen_column_first_and_the_key_last() {
    let shape = items(primary_key());
    let sorted = PageCursor::Sorted {
        column: 2,
        descending: true,
        offset: 200,
    };

    assert_eq!(
        page(&sorted, &shape, 200),
        "SELECT \"id\", \"name\", \"qty\", \"total\" FROM \"public\".\"items\" \
         ORDER BY \"items\".\"qty\" DESC NULLS LAST, \"items\".\"id\" LIMIT 201 OFFSET 200"
    );
    let next = finish_page(&shape, &sorted, vec![row(1), row(2), row(3)], 2).next;
    assert!(matches!(next, PageCursor::Sorted { offset: 202, .. }));
}

#[test]
fn a_sort_by_an_odd_name_is_quoted() {
    let mut shape = items(ShapeIdentity::None);
    shape.columns[1].name = "na\"me; drop table x".to_owned();
    let sorted = PageCursor::first(Some(SortKey {
        column: 1,
        direction: SortDirection::Ascending,
    }));

    let sql = page(&sorted, &shape, 1);

    assert!(
        sql.ends_with("ORDER BY \"items\".\"na\"\"me; drop table x\" ASC NULLS LAST LIMIT 2"),
        "{sql}"
    );
}

fn row(id: i64) -> BrowseRow {
    BrowseRow {
        values: vec![Value::Int(id), Value::Null, Value::Null, Value::Null],
        rowid: Some(id * 10),
    }
}

#[test]
fn finishing_a_page_cuts_the_extra_row_and_moves_the_cursor() {
    let keyed = items(primary_key());
    let keyless = items(ShapeIdentity::None);
    let rowid = items(ShapeIdentity::RowId {
        alias: "rowid".to_owned(),
    });

    let cut = finish_page(&keyed, &PageCursor::Start, vec![row(1), row(2), row(3)], 2);
    let exact = finish_page(&keyed, &PageCursor::Start, vec![row(1), row(2)], 2);
    let empty = finish_page(&keyed, &PageCursor::Offset(9), Vec::new(), 2);
    let offset = finish_page(
        &keyless,
        &PageCursor::Offset(4),
        vec![row(1), row(2), row(3)],
        2,
    );
    let by_rowid = finish_page(&rowid, &PageCursor::Start, vec![row(1), row(2)], 2);

    assert_eq!((cut.rows.len(), cut.more), (2, true));
    assert_eq!(cut.next, PageCursor::After(vec![Value::Int(2)]));
    assert_eq!((exact.rows.len(), exact.more), (2, false));
    assert_eq!(empty.next, PageCursor::Offset(9));
    assert_eq!(offset.next, PageCursor::Offset(6));
    assert_eq!(by_rowid.next, PageCursor::After(vec![Value::Int(20)]));
}

#[test]
fn the_smallest_unique_index_wins_and_nullable_ones_are_ignored() {
    let mut columns = items(primary_key()).columns;
    columns[0].nullable = false;
    columns[1].nullable = false;
    columns[2].nullable = false;
    columns[3].nullable = true;
    let unique = vec![
        ("wide".to_owned(), vec![0, 1]),
        ("b_narrow".to_owned(), vec![2]),
        ("a_narrow".to_owned(), vec![1]),
        ("nullable".to_owned(), vec![3]),
    ];

    assert_eq!(
        choose_identity(None, unique.clone(), &columns),
        ShapeIdentity::UniqueIndex {
            name: "a_narrow".to_owned(),
            columns: vec![1]
        }
    );
    assert_eq!(
        choose_identity(Some(vec![0]), unique, &columns),
        ShapeIdentity::PrimaryKey { columns: vec![0] }
    );
    assert_eq!(
        choose_identity(None, vec![("nullable".to_owned(), vec![3])], &columns),
        ShapeIdentity::None
    );
}

#[test]
fn a_cell_holding_a_blob_is_read_only_where_the_dialect_says_so() {
    struct Typed;
    impl EditDialect for Typed {
        fn quote_identifier(&self, identifier: &str) -> String {
            identifier.to_owned()
        }
        fn select_list(&self, _shape: &TableShape) -> String {
            String::new()
        }
        fn assigned(&self, _out: &mut Template, _column: &ShapeColumn, _text: &str) {}
        fn key_operand(&self, _out: &mut Template, _column: &ShapeColumn, _value: &Value) {}
        fn value_match(&self, _out: &mut Template, _column: &ShapeColumn, _value: &Value) {}
        fn blob_cells_are_read_only(&self) -> bool {
            true
        }
        fn literal(&self, _bind: &Bind) -> String {
            String::new()
        }
    }
    let shape = items(primary_key());
    let mut blob_row = loaded(1, "one", 10);
    blob_row.values[1] = Value::Bytes(vec![1]);
    let rows = rows_of(vec![blob_row]);
    let edit = set(KeyMode::Identity, vec![update(0, vec![cell(1, "x")])]);
    let delete = set(KeyMode::Identity, vec![RowChange::Delete { row: 0 }]);

    assert_eq!(
        reason(validate_changes(&Typed, &shape, &edit, 1, &rows)),
        "the cell holds a BLOB and cannot be edited"
    );
    assert!(validate_changes(&Typed, &shape, &delete, 1, &rows).is_ok());
    assert!(validate_changes(&Plain, &shape, &edit, 1, &rows).is_ok());
}

fn filtered_items(conditions: &[(&str, Value)]) -> Result<TableShape, CoreError> {
    let mut shape = items(primary_key());
    let filter = RowFilter {
        conditions: conditions
            .iter()
            .map(|(column, value)| FilterCondition {
                column: (*column).to_owned(),
                value: value.clone(),
            })
            .collect(),
    };
    shape.filter = check_filter(&Plain, &shape, &filter)?;
    Ok(shape)
}

#[test]
fn a_filter_stays_around_every_page_and_the_count_with_its_values_bound() {
    let injected = Value::Text("' OR 1=1".to_owned());
    let shape = filtered_items(&[("name", injected), ("qty", Value::Int(3))]).unwrap();
    let next = PageCursor::After(vec![Value::Int(7)]);
    let templates = [
        page_template(&Plain, &shape, &next, 10),
        export_template(&Plain, &shape, &PageCursor::Start),
        count_template(&Plain, &shape),
    ];

    for template in templates {
        let mut text = String::new();
        let mut binds = 0;
        for part in template.parts() {
            match part {
                Part::Sql(sql) => text.push_str(sql),
                Part::Bind(_) => binds += 1,
            }
        }
        assert!(text.contains("WHERE \"items\".\"name\" = "), "{text}");
        assert!(text.contains(" AND \"items\".\"qty\" = "), "{text}");
        assert!(!text.contains("OR 1=1"), "{text}");
        assert!(binds >= 2, "{text}");
        assert_eq!(text.matches("WHERE").count(), 1, "{text}");
    }
}

#[test]
fn a_filter_that_does_not_fit_the_shape_is_refused_without_its_value() {
    for conditions in [
        &[][..],
        &[("missing", Value::Int(1))],
        &[("name", Value::Null)],
    ] {
        let refused = filtered_items(conditions);

        assert!(matches!(refused, Err(CoreError::InvalidFilter)));
    }
    let secret = Value::Text("very private".to_owned());
    let shape = filtered_items(&[("name", secret)]).unwrap();
    assert!(!format!("{shape:?}").contains("very private"));
}
