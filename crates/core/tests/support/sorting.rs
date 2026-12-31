//! Sorting through the service (docs/PROJECT.md 32.5), the same for every driver. What matters
//! most is that an edit made on a sorted table reaches the row that was shown.

use std::cmp::Reverse;

use dbased_commands::{
    ApplyOutcome, BrowseId, Command, ConnectionId, CopyFormat, CopyOutcome, CopySelection,
    ErrorKind, Event, ExecuteTarget, Parameters, ResultId, SortDirection, SortKey, TabId, Value,
    ValuePart,
};

use super::browse::{delete, failure_kind, identity, update};
use super::rig::Rig;

const ROWS: i64 = 450;

fn quantity(id: i64) -> Option<i64> {
    (id % 10 != 0).then_some((id * 7) % 100)
}

/// The statements that make `items`, in SQL all three servers take.
pub fn setup() -> [String; 2] {
    let values: Vec<String> = (1..=ROWS)
        .map(|id| {
            let qty = quantity(id).map_or_else(|| "NULL".to_owned(), |qty| qty.to_string());
            format!("({id}, 'item {id}', {qty})")
        })
        .collect();
    [
        "CREATE TABLE items (id INTEGER PRIMARY KEY, name VARCHAR(40), qty INTEGER)".to_owned(),
        format!("INSERT INTO items VALUES {}", values.join(", ")),
    ]
}

/// The ids as `ORDER BY qty DESC NULLS LAST, id` gives them.
fn by_quantity_descending() -> Vec<i64> {
    let mut ids: Vec<i64> = (1..=ROWS).collect();
    ids.sort_by_key(|id| (quantity(*id).is_none(), quantity(*id).map(Reverse), *id));
    ids
}

fn ids(rows: &[Vec<Value>]) -> Vec<i64> {
    rows.iter()
        .map(|row| match row[0] {
            Value::Int(id) => id,
            ref other => panic!("not an id: {other:?}"),
        })
        .collect()
}

fn key(column: u32, direction: SortDirection) -> Option<SortKey> {
    Some(SortKey { column, direction })
}

async fn sort_browse(rig: &mut Rig, sort: Option<SortKey>) -> Vec<Event> {
    rig.ask(|request| Command::SortBrowse {
        request,
        browse: BrowseId(1),
        sort,
    })
    .await
}

async fn loaded_ids(rig: &Rig, result: ResultId, count: u64) -> Vec<i64> {
    let loaded = dbased_commands::LoadedRows {
        count,
        end: dbased_commands::BrowseEnd::EndOfTable,
    };
    ids(&rig.all_rows(result, loaded).await)
}

/// A browse pages in the order asked for, edits reach the rows shown, and a reload keeps the
/// order.
pub async fn a_sorted_browse_edits_the_rows_it_shows(
    rig: &mut Rig,
    connection: ConnectionId,
    schema: &str,
) {
    let expected = by_quantity_descending();
    let opened = rig.open_ok(1, connection, schema, "items").await;
    let result = opened.info.result;

    let sorted = sort_browse(rig, key(2, SortDirection::Descending)).await;
    let Some(Event::BrowseSorted { rows, .. }) = sorted.last() else {
        panic!("{sorted:?}");
    };
    assert_eq!(rows.count, 200);
    assert_eq!(loaded_ids(rig, result, 200).await, expected[..200]);

    rig.more_ok(1).await;
    let all = rig.more_ok(1).await;
    assert_eq!(all.count, ROWS as u64);
    assert_eq!(loaded_ids(rig, result, all.count).await, expected);

    // Rows past the first portion too, so that an offset mistake would show.
    let changes = identity(vec![
        update(0, &[(1, "first")]),
        update(301, &[(1, "later")]),
        delete(2),
    ]);
    let outcome = rig.apply_outcome(1, changes).await;
    assert!(
        matches!(outcome, ApplyOutcome::Applied { .. }),
        "{outcome:?}"
    );

    let remaining = loaded_ids(rig, result, ROWS as u64 - 1).await;
    let mut without_deleted = expected.clone();
    without_deleted.remove(2);
    assert_eq!(remaining, without_deleted);
    let edited = rig.rows(result, 0, 1).await;
    assert_eq!(edited[0][1], Value::Text("first".into()));
    let later = rig.rows(result, 300, 1).await;
    assert_eq!(ids(&later), [expected[301]]);
    assert_eq!(later[0][1], Value::Text("later".into()));

    let reopened = rig.open_ok(1, connection, schema, "items").await;
    assert_eq!(reopened.info.sort, key(2, SortDirection::Descending));
    let result = reopened.info.result;
    assert_eq!(loaded_ids(rig, result, 200).await, without_deleted[..200]);

    sort_browse(rig, None).await;
    let by_key = loaded_ids(rig, result, 200).await;
    assert_eq!(by_key[..2], [1, 2]);
    assert!(by_key.is_sorted());

    let refused = sort_browse(rig, key(9, SortDirection::Ascending)).await;
    assert_eq!(failure_kind(&refused), ErrorKind::InvalidSelection);
    assert_eq!(loaded_ids(rig, result, 200).await, by_key);
}

async fn execute(rig: &mut Rig, connection: ConnectionId, sql: &str) -> ResultId {
    let tab = TabId(1);
    rig.send(Command::OpenTab { tab, connection }).await;
    rig.send(Command::SetPortionRows {
        tab,
        rows: Some(200),
    })
    .await;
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

async fn sort_result(rig: &mut Rig, result: ResultId, sort: Option<SortKey>) {
    let events = rig
        .ask(|request| Command::SortResult {
            request,
            result,
            sort,
        })
        .await;
    assert!(
        matches!(events.last(), Some(Event::ResultSorted { .. })),
        "{events:?}"
    );
}

/// The loaded rows of a query sort in memory: windows, values and copies follow, rows loaded
/// later join, and no sort brings the arrival order back.
pub async fn a_sorted_result_is_read_in_its_order(rig: &mut Rig, connection: ConnectionId) {
    let result = execute(
        rig,
        connection,
        "SELECT id, name, qty FROM items ORDER BY id",
    )
    .await;

    sort_result(rig, result, key(2, SortDirection::Descending)).await;
    let expected: Vec<i64> = by_quantity_descending()
        .into_iter()
        .filter(|id| *id <= 200)
        .collect();
    assert_eq!(ids(&rig.rows(result, 0, 200).await), expected);

    let value = rig
        .ask(|request| Command::FetchValue {
            request,
            result,
            row: 0,
            column: 0,
            limit: 100,
        })
        .await;
    let Some(Event::ValueLoaded { part, .. }) = value.last() else {
        panic!("{value:?}");
    };
    assert_eq!(*part, ValuePart::of(&Value::Int(expected[0]), 100));

    let copied = rig
        .ask(|request| Command::CopyRows {
            request,
            result,
            selection: CopySelection {
                rows: std::iter::once(0..3).collect(),
                columns: vec![0],
                staged: Vec::new(),
            },
            format: CopyFormat::Text,
        })
        .await;
    let Some(Event::RowsCopied {
        outcome: CopyOutcome::Ready(copied),
        ..
    }) = copied.last()
    else {
        panic!("{copied:?}");
    };
    let lines: Vec<String> = expected[..3].iter().map(i64::to_string).collect();
    assert_eq!(copied.text.lines().collect::<Vec<_>>(), lines);

    let more = rig
        .ask(|request| Command::LoadMore {
            request,
            tab: TabId(1),
            result,
            rows: Some(1_000),
        })
        .await;
    assert!(
        matches!(more.last(), Some(Event::RequestCompleted { .. })),
        "{more:?}"
    );
    sort_result(rig, result, key(2, SortDirection::Descending)).await;
    let loaded = loaded_ids(rig, result, ROWS as u64).await;
    assert_eq!(loaded, by_quantity_descending());

    sort_result(rig, result, None).await;
    let restored = loaded_ids(rig, result, ROWS as u64).await;
    assert_eq!(restored, (1..=ROWS).collect::<Vec<_>>());
}
