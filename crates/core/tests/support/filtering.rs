//! Filtered browses through the service (docs/PROJECT.md 33.1), the same for every driver.

use std::path::Path;

use dbased_commands::{
    BrowseEnd, BrowseId, Command, ConnectionId, CountOutcome, CountTarget, CsvOptions, ErrorKind,
    Event, ExecuteTarget, ExportFormat, ExportStatus, FilterCondition, LoadedRows, Parameters,
    ResultId, RowFilter, SortDirection, SortKey, TabId, TableName, Value,
};

use super::browse::{Opened, failure, failure_kind};
use super::rig::Rig;

/// The orders of user 7, more than one portion.
pub const OF_USER_7: u64 = 450;
/// A value that would widen the filter if it were ever part of the SQL text.
pub const INJECTION: &str = "' OR 1=1";

/// `users`, a two column key and, under `orders_schema`, `orders`; SQL all three servers take.
pub fn setup(orders_schema: &str) -> Vec<String> {
    let orders: Vec<String> = (1..=OF_USER_7 + 20)
        .map(|id| {
            let user = if id <= OF_USER_7 { 7 } else { 8 };
            let total = (id * 37) % 1000;
            format!("({id}, {user}, 'order {id}', {total})")
        })
        .collect();
    vec![
        "CREATE TABLE users (id INTEGER PRIMARY KEY, name VARCHAR(40))".to_owned(),
        "INSERT INTO users VALUES (7, 'seven'), (8, 'eight')".to_owned(),
        "CREATE TABLE stock (shop INTEGER, code VARCHAR(10), qty INTEGER, \
         PRIMARY KEY (shop, code))"
            .to_owned(),
        "INSERT INTO stock VALUES (1, 'a', 10), (1, 'b', 11), (2, 'a', 12)".to_owned(),
        format!(
            "CREATE TABLE {orders_schema}.orders (id INTEGER PRIMARY KEY, user_id INTEGER, \
             note VARCHAR(40), total INTEGER)"
        ),
        format!(
            "INSERT INTO {orders_schema}.orders VALUES {}",
            orders.join(", ")
        ),
    ]
}

pub fn filter(conditions: &[(&str, Value)]) -> RowFilter {
    RowFilter {
        conditions: conditions
            .iter()
            .map(|(column, value)| FilterCondition {
                column: (*column).to_owned(),
                value: value.clone(),
            })
            .collect(),
    }
}

pub async fn open(
    rig: &mut Rig,
    connection: ConnectionId,
    (schema, name): (&str, &str),
    filter: RowFilter,
) -> Vec<Event> {
    let table = TableName {
        schema: schema.into(),
        name: name.into(),
    };
    rig.ask(|request| Command::OpenBrowse {
        request,
        browse: BrowseId(1),
        connection,
        table,
        filter: Some(filter),
    })
    .await
}

pub async fn open_ok(
    rig: &mut Rig,
    connection: ConnectionId,
    table: (&str, &str),
    filter: RowFilter,
) -> Opened {
    let events = open(rig, connection, table, filter).await;
    match events.last() {
        Some(Event::BrowseOpened { info, rows, .. }) => Opened {
            info: info.clone(),
            rows: *rows,
        },
        other => panic!("expected BrowseOpened, got {other:?}"),
    }
}

async fn count(rig: &mut Rig) -> u64 {
    let events = rig
        .ask(|request| Command::CountRows {
            request,
            target: CountTarget::Table {
                browse: BrowseId(1),
            },
        })
        .await;
    match events.last() {
        Some(Event::RowsCounted {
            outcome: CountOutcome::Counted(count),
            ..
        }) => count.rows,
        other => panic!("expected a count, got {other:?}"),
    }
}

/// A single and a two column key open one row, in another schema too.
pub async fn keys_open_their_row(
    rig: &mut Rig,
    connection: ConnectionId,
    schema: &str,
    orders_schema: &str,
) {
    let single = filter(&[("id", Value::Int(7))]);
    let opened = open_ok(rig, connection, (schema, "users"), single).await;
    assert_eq!(opened.rows.count, 1);
    assert_eq!(opened.info.row_estimate, None);

    let pair = filter(&[("shop", Value::Int(1)), ("code", Value::Text("a".into()))]);
    let opened = open_ok(rig, connection, (schema, "stock"), pair).await;
    assert_eq!(opened.rows.count, 1);
    let rows = rig.all_rows(opened.info.result, opened.rows).await;
    assert_eq!(rows[0][2], Value::Int(10));

    let other = filter(&[("id", Value::Int(3))]);
    let opened = open_ok(rig, connection, (orders_schema, "orders"), other).await;
    assert_eq!(opened.rows.count, 1);
}

fn totals(rows: &[Vec<Value>]) -> Vec<(i64, i64)> {
    let number = |value: &Value| match value {
        Value::Int(number) => *number,
        other => panic!("not a number: {other:?}"),
    };
    rows.iter()
        .map(|row| (number(&row[3]), number(&row[0])))
        .collect()
}

async fn load_all(rig: &mut Rig, mut loaded: LoadedRows) -> LoadedRows {
    while loaded.end == BrowseEnd::MoreAvailable {
        loaded = rig.more_ok(1).await;
    }
    loaded
}

/// Paging, sorting, counting and a reload keep the filter; another filter drops the order.
pub async fn paging_and_sort_keep_the_filter(
    rig: &mut Rig,
    connection: ConnectionId,
    orders_schema: &str,
) {
    let of_seven = || filter(&[("user_id", Value::Int(7))]);
    let orders = (orders_schema, "orders");
    let opened = open_ok(rig, connection, orders, of_seven()).await;
    let result = opened.info.result;
    assert_eq!(opened.rows.count, 200);

    let all = load_all(rig, opened.rows).await;
    assert_eq!(all.count, OF_USER_7);
    let rows = rig.all_rows(result, all).await;
    let ids: Vec<i64> = totals(&rows).iter().map(|(_, id)| *id).collect();
    assert_eq!(ids, (1..=OF_USER_7 as i64).collect::<Vec<_>>());
    assert_eq!(count(rig).await, OF_USER_7);

    let sort = Some(SortKey {
        column: 3,
        direction: SortDirection::Descending,
    });
    let sorted = rig
        .ask(|request| Command::SortBrowse {
            request,
            browse: BrowseId(1),
            sort,
        })
        .await;
    let Some(Event::BrowseSorted { rows: loaded, .. }) = sorted.last() else {
        panic!("{sorted:?}");
    };
    let all = load_all(rig, *loaded).await;
    let rows = rig.all_rows(result, all).await;
    let mut expected: Vec<(i64, i64)> = (1..=OF_USER_7 as i64)
        .map(|id| ((id * 37) % 1000, id))
        .collect();
    expected.sort_by_key(|(total, id)| (-total, *id));
    assert_eq!(totals(&rows), expected);

    let reopened = open_ok(rig, connection, orders, of_seven()).await;
    assert_eq!(reopened.info.sort, sort);
    let of_eight = filter(&[("user_id", Value::Int(8))]);
    let other = open_ok(rig, connection, orders, of_eight).await;
    assert_eq!((other.info.sort, other.rows.count), (None, 20));
}

/// An injected text is only a value; a filter that does not fit is refused.
pub async fn values_stay_values(
    rig: &mut Rig,
    connection: ConnectionId,
    orders_schema: &str,
    number_is_checked: bool,
) {
    let orders = (orders_schema, "orders");
    let injected = filter(&[("note", Value::Text(INJECTION.into()))]);
    let opened = open_ok(rig, connection, orders, injected).await;
    assert_eq!(opened.rows.count, 0);
    assert_eq!(count(rig).await, 0);

    let injected = filter(&[("user_id", Value::Text(INJECTION.into()))]);
    let events = open(rig, connection, orders, injected).await;
    if number_is_checked {
        assert_eq!(failure_kind(&events), ErrorKind::InvalidFilter);
        assert!(!failure(&events).message.contains(INJECTION));
    } else {
        assert!(
            matches!(events.last(), Some(Event::BrowseOpened { rows, .. }) if rows.count == 0),
            "{events:?}"
        );
    }

    for refused in [
        filter(&[("nothing", Value::Int(1))]),
        filter(&[("user_id", Value::Null)]),
        filter(&[]),
    ] {
        let events = open(rig, connection, orders, refused).await;
        assert_eq!(failure_kind(&events), ErrorKind::InvalidFilter);
    }
}

async fn export(rig: &mut Rig, path: &Path, format: ExportFormat) -> u64 {
    let events = rig
        .ask(|request| Command::ExportBrowse {
            request,
            browse: BrowseId(1),
            path: path.to_owned(),
            format,
        })
        .await;
    match events.last() {
        Some(Event::ExportFinished {
            status: ExportStatus::Completed,
            rows_written,
            ..
        }) => *rows_written,
        other => panic!("expected ExportFinished, got {other:?}"),
    }
}

/// Every format writes the filtered rows only, in the order of the browse.
pub async fn export_writes_the_filtered_rows(
    rig: &mut Rig,
    connection: ConnectionId,
    orders_schema: &str,
) {
    let directory = tempfile::tempdir().unwrap();
    let of_seven = filter(&[("user_id", Value::Int(7))]);
    open_ok(rig, connection, (orders_schema, "orders"), of_seven).await;
    let sorted = rig
        .ask(|request| Command::SortBrowse {
            request,
            browse: BrowseId(1),
            sort: Some(SortKey {
                column: 0,
                direction: SortDirection::Descending,
            }),
        })
        .await;
    assert!(matches!(sorted.last(), Some(Event::BrowseSorted { .. })));
    let table = format!("{orders_schema}.orders");
    let formats = [
        ("csv", ExportFormat::Csv(CsvOptions::default())),
        (
            "xlsx",
            ExportFormat::Excel {
                header: true,
                columns: None,
            },
        ),
        ("json", ExportFormat::Json),
        ("jsonl", ExportFormat::JsonLines),
        ("sql", ExportFormat::SqlInsert { table }),
    ];
    for (extension, format) in formats {
        let path = directory.path().join(format!("orders.{extension}"));
        assert_eq!(export(rig, &path, format).await, OF_USER_7, "{extension}");
        if extension == "xlsx" {
            assert!(path.exists());
            continue;
        }
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(!written.contains("order 451"), "{extension}");
        let first = written.find("order 450").unwrap();
        let last = written
            .find("order 1\"")
            .or_else(|| written.find("order 1'"));
        let last = last.or_else(|| written.find("order 1,")).unwrap();
        assert!(first < last, "{extension}");
    }
    let lines = std::fs::read_to_string(directory.path().join("orders.jsonl")).unwrap();
    assert_eq!(lines.lines().count() as u64, OF_USER_7);
}

/// Each column of the row, as the browse loaded it, finds that row again.
pub async fn every_loaded_value_finds_its_row(
    rig: &mut Rig,
    connection: ConnectionId,
    table: (&str, &str),
    skipped: &[&str],
) {
    let opened = rig.open_ok(1, connection, table.0, table.1).await;
    let rows = rig.all_rows(opened.info.result, opened.rows).await;
    let columns = opened.info.columns;
    for (column, value) in columns.iter().zip(&rows[0]) {
        let name = column.meta.name.as_str();
        if skipped.contains(&name) || *value == Value::Null {
            continue;
        }
        let narrowed = filter(&[(name, value.clone())]);
        let found = open_ok(rig, connection, table, narrowed).await;
        assert_eq!(found.rows.count, 1, "column {name}");
    }
}

/// The result of a script's first statement.
pub async fn execute(rig: &mut Rig, connection: ConnectionId, sql: &str) -> ResultId {
    let tab = TabId(1);
    rig.send(Command::OpenTab { tab, connection }).await;
    let events = rig
        .ask(|request| Command::Execute {
            request,
            tab,
            script: sql.to_owned(),
            target: ExecuteTarget::All,
            confirmed: false,
            parameters: Parameters::AsWritten,
        })
        .await;
    events
        .iter()
        .find_map(|event| match event {
            Event::ResultStarted { result, .. } => Some(*result),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no result: {events:?}"))
}

/// `schema.table.column` and whether the table is named once, for each column of a query.
pub async fn origins(
    rig: &mut Rig,
    connection: ConnectionId,
    sql: &str,
) -> Vec<Option<(String, bool)>> {
    let result = execute(rig, connection, sql).await;
    let events = rig
        .ask(|request| Command::LoadColumnOrigins { request, result })
        .await;
    let Some(Event::ColumnOriginsLoaded { origins, .. }) = events.last() else {
        panic!("{events:?}");
    };
    origins
        .iter()
        .map(|origin| {
            let origin = origin.as_ref()?;
            let name = format!(
                "{}.{}.{}",
                origin.table.schema, origin.table.name, origin.column
            );
            Some((name, origin.table_named_once))
        })
        .collect()
}

pub fn expected(origins: &[Option<(&str, bool)>]) -> Vec<Option<(String, bool)>> {
    origins
        .iter()
        .map(|origin| origin.map(|(name, once)| (name.to_owned(), once)))
        .collect()
}
