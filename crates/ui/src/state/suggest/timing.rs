//! The latency budget of docs/PROJECT.md 15.8; run in release on a quiet machine with
//! `cargo test --release -p dbased-ui suggestions_stay -- --ignored --nocapture`.

use std::time::{Duration, Instant};

use dbased_commands::{
    ColumnInfo, ObjectKind, ObjectName, ObjectNames, RequestId, SchemaObjects, TableColumns,
    TableName,
};
use dbased_sql::Dialect;

use super::{ColumnStore, Cursor, Sources, suggest};
use crate::state::name_index::NameIndex;

const EDITS: usize = 1_000;

fn table_name(number: usize) -> String {
    const WORDS: [&str; 8] = [
        "order", "item", "customer", "invoice", "payment", "audit", "log", "stock",
    ];
    let (first, second) = (WORDS[number % 8], WORDS[(number / 8) % 8]);
    format!("{first}_{second}_{number}")
}

fn index(tables: usize) -> NameIndex {
    let schemas = (0..20)
        .map(|schema| SchemaObjects {
            schema: format!("schema_{schema}"),
            objects: (schema..tables)
                .step_by(20)
                .map(|number| ObjectName {
                    kind: ObjectKind::Table,
                    name: table_name(number),
                })
                .collect(),
        })
        .collect();
    NameIndex::build(ObjectNames {
        schemas,
        search_path: vec!["schema_0".to_string()],
        ..ObjectNames::default()
    })
}

/// The columns of the first `tables` tables, a hundred each.
fn columns(tables: usize) -> ColumnStore {
    let wanted: Vec<TableName> = (0..tables)
        .map(|number| TableName {
            schema: format!("schema_{}", number % 20),
            name: table_name(number),
        })
        .collect();
    let mut store = ColumnStore::default();
    store.want(&wanted, 0, false, Instant::now());
    store.next_batch(|| RequestId(1)).expect("a batch");
    let answer = wanted
        .into_iter()
        .map(|table| TableColumns {
            table,
            columns: (0..100)
                .map(|column| ColumnInfo {
                    name: format!("column_{column}"),
                    type_name: "text".to_string(),
                    nullable: true,
                })
                .collect(),
        })
        .collect();
    store.loaded(RequestId(1), answer);
    store
}

fn joined(tables: usize) -> String {
    (0..tables)
        .map(|number| table_name(number) + &format!(" t{number}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Statements ending in `;` until `bytes` are written.
fn statements(bytes: usize) -> String {
    let statement = "select id, total from order_order_0 where total > 10 order by id;\n";
    statement.repeat(bytes / statement.len())
}

/// One statement of `bytes`, as a long `insert` or `where in` list is.
fn one_statement(bytes: usize) -> String {
    let condition = " and column_1 <> 'value' -- note\n";
    format!(
        "select * from order_order_0 where true{}",
        condition.repeat(bytes / condition.len())
    )
}

struct Case<'a> {
    name: &'a str,
    before: String,
    after: &'a str,
    word: &'a str,
    index: &'a NameIndex,
    columns: &'a ColumnStore,
    goals: (Duration, Duration),
}

/// Times each of a thousand edits that type and take back `word` between the two texts.
fn measure(case: &Case<'_>) -> (Duration, Duration) {
    let search_path = vec!["schema_0".to_string()];
    let sources = Sources {
        dialect: Dialect::Postgres,
        connection: "prod",
        connected: true,
        index: Some(case.index),
        names_loading: false,
        names_error: None,
        columns: case.columns,
        search_path: &search_path,
        row_limit: 100,
        object_limit: 100_000,
    };
    let mut statement_start = None;
    let mut times: Vec<Duration> = (0..EDITS)
        .map(|edit| {
            let typed = &case.word[..=edit % case.word.len()];
            let script = format!("{}{typed}{}", case.before, case.after);
            let cursor = Cursor {
                script: &script,
                offset: case.before.len() + typed.len(),
                asked: false,
            };
            let started = Instant::now();
            let found = suggest(cursor, &mut statement_start, &sources);
            let elapsed = started.elapsed();
            std::hint::black_box(found);
            elapsed
        })
        .collect();
    times.sort_unstable();
    (times[EDITS / 2], times[EDITS * 99 / 100])
}

#[test]
#[ignore = "timing: needs a release build and a quiet machine"]
fn suggestions_stay_within_budget() {
    let (small, large) = (index(2_000), index(50_000));
    let (none, five, thirty) = (ColumnStore::default(), columns(5), columns(30));
    let milliseconds = Duration::from_millis;
    let typical = Case {
        name: "typical: 16 KB, 2,000 tables, 5 in the statement",
        before: format!("{}select * from {} where ", statements(16 << 10), joined(5)),
        after: "",
        word: "column_1",
        index: &small,
        columns: &five,
        goals: (milliseconds(1), milliseconds(3)),
    };
    let tables_after = |name, before: String| Case {
        name,
        before,
        after: "",
        word: "order_item",
        index: &large,
        columns: &none,
        goals: (milliseconds(8), milliseconds(16)),
    };
    let cases = [
        typical,
        tables_after(
            "worst: 256 KB of statements, 50,000 tables",
            format!("{}select * from ", statements(256 << 10)),
        ),
        tables_after(
            "worst: 256 KB as one statement, 50,000 tables",
            format!("{} union select * from ", one_statement(256 << 10)),
        ),
        Case {
            name: "columns: 256 KB, 30 tables of 100 columns",
            before: format!(
                "{}select * from {} where ",
                statements(256 << 10),
                joined(30)
            ),
            after: "",
            word: "column_1",
            index: &small,
            columns: &thirty,
            goals: (milliseconds(4), milliseconds(8)),
        },
    ];
    let mut missed = Vec::new();
    for case in &cases {
        let (middle, worst) = measure(case);
        println!("{}: p50 {middle:?}, p99 {worst:?}", case.name);
        if middle >= case.goals.0 || worst >= case.goals.1 {
            missed.push(case.name);
        }
    }
    assert!(missed.is_empty(), "over budget: {missed:?}");
}
