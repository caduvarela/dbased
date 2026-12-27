#![allow(clippy::unwrap_used)]

use std::{sync::Arc, time::Duration};

use dbased_commands::{
    Command, ConnectionId, ErrorInfo, ErrorKind, HistoryCursor, HistoryEntry, HistoryId,
    HistoryOutcome, HistoryPage, HistoryProblem, LocalTime, RequestId, SavedConnection,
};

use super::{text::row_line, *};

fn entry(id: i64, sql: &str) -> HistoryEntry {
    HistoryEntry {
        parameters: Vec::new(),
        id: HistoryId(id),
        sql: Arc::from(sql),
        ran_at: now(),
        run_count: 1,
        connection: SavedConnection {
            id: ConnectionId(1),
            name: "shop".to_string(),
        },
        database: None,
        statements: 1,
        elapsed: Duration::from_millis(5),
        rows: None,
        outcome: HistoryOutcome::Completed,
    }
}

fn now() -> LocalTime {
    LocalTime {
        year: 2026,
        month: 12,
        day: 26,
        hour: 9,
        minute: 0,
    }
}

fn page(ids: &[i64], more: bool) -> HistoryPage {
    HistoryPage {
        entries: ids.iter().map(|id| entry(*id, "select 1")).collect(),
        next: more.then(|| HistoryCursor {
            ran_at_ms: 1,
            id: HistoryId(*ids.last().unwrap()),
        }),
        connections: Vec::new(),
        now: now(),
        notice: None,
    }
}

fn ids(model: &HistoryModel) -> Vec<i64> {
    model.rows().iter().map(|row| row.entry.id.0).collect()
}

fn sent_text(command: Option<Command>) -> String {
    match command {
        Some(Command::SearchHistory { query, .. }) => query.text,
        other => panic!("not a search: {other:?}"),
    }
}

#[test]
fn one_search_is_in_flight_and_a_late_answer_is_dropped() {
    let mut model = HistoryModel::default();
    model.open();
    assert_eq!(sent_text(model.first_page(RequestId(1))), "");

    assert!(model.ask("ord"));
    assert!(model.first_page(RequestId(2)).is_none(), "one at a time");
    assert!(model.ask("orders"), "only the newest text waits");

    assert!(model.loaded(RequestId(1), page(&[1], false)), "ask again");
    assert!(model.rows().is_empty(), "the old answer is not shown");
    assert_eq!(sent_text(model.first_page(RequestId(3))), "orders");
    assert!(!model.loaded(RequestId(3), page(&[2], false)));
    assert_eq!(ids(&model), [2]);
    assert!(!model.loaded(RequestId(1), page(&[9], false)));
    assert_eq!(ids(&model), [2]);
}

#[test]
fn the_next_page_is_appended_without_repeats() {
    let mut model = HistoryModel::default();
    model.open();
    model.first_page(RequestId(1));
    model.loaded(RequestId(1), page(&[3, 2], true));

    assert!(model.has_more());
    assert!(model.next_page(RequestId(2)).is_some());
    assert!(!model.has_more(), "not twice at once");
    model.loaded(RequestId(2), page(&[2, 1], false));

    assert_eq!(ids(&model), [3, 2, 1]);
    assert!(!model.has_more());
}

#[test]
fn deleting_highlights_the_next_and_outdates_the_search_in_flight() {
    let mut model = HistoryModel::default();
    model.open();
    model.first_page(RequestId(1));
    model.loaded(RequestId(1), page(&[3, 2, 1], true));
    model.select(1);
    model.next_page(RequestId(2));

    model.delete_selected(RequestId(3));

    assert_eq!(ids(&model), [3, 1]);
    assert_eq!(model.selected(), 1);
    assert!(model.loaded(RequestId(2), page(&[2], false)));
    assert_eq!(ids(&model), [3, 1]);
}

#[test]
fn a_failed_turn_off_says_whether_the_setting_or_the_files_failed() {
    let failure = |kind| ErrorInfo {
        kind,
        message: "no".to_string(),
        database: None,
        identity: None,
    };
    let mut model = HistoryModel::default();

    model.change_keeping(RequestId(1), false);
    model.change_failed(
        RequestId(1),
        &failure(ErrorKind::HistoryStorage(HistoryProblem::Busy)),
    );
    assert!(!model.keeping());
    assert!(model.leftover().is_some());

    model.change_keeping(RequestId(2), true);
    model.completed(RequestId(2));
    model.change_keeping(RequestId(3), false);
    model.change_failed(RequestId(3), &failure(ErrorKind::Storage));
    assert!(model.keeping(), "the setting was not written");
    assert!(model.leftover().is_none());
}

#[test]
fn a_row_is_one_line() {
    let line = row_line("  select *\r\n\t from   orders\n", &[]);

    assert_eq!(line.text, "select * from orders");
}

#[test]
fn a_row_with_a_distant_match_starts_at_its_line() {
    let sql = "select aaaaaaaaaa, bbbbbbbbbb, cccccccccc, dddddddddd, eeeeeeeeee\n\
               from Orders where 1";

    let line = row_line(sql, &words("orders"));

    assert_eq!(line.text, "… from Orders where 1");
    let marked = &line.text[line.highlights[0].clone()];
    assert_eq!(marked, "Orders");
}

#[test]
fn a_long_line_is_cut_shortly_before_the_match() {
    let sql = format!("{}é needle tail", "word ".repeat(40));

    let line = row_line(&sql, &words("needle"));
    let lines = preview(&sql, &words("needle"));

    assert!(line.text.starts_with("… "), "{}", line.text);
    assert!(line.text.find("needle").unwrap() < 40, "{}", line.text);
    assert!(lines[0].text.starts_with("… ") && lines[0].text.contains("needle"));
}

#[test]
fn the_preview_is_eight_lines_from_the_first_match() {
    let sql: String = (0..20).map(|number| format!("line {number}\r\n")).collect();

    let whole = preview(&sql, &[]);
    let found = preview(&sql, &words("12"));

    assert_eq!(whole.len(), 8);
    assert_eq!(whole[0].text, "line 0");
    assert_eq!(found[0].text, "line 12");
    assert_eq!(first_match(&sql, &words("12 3")), sql.find('3'));
}

#[test]
fn words_of_a_search_stop_at_500_characters() {
    let long = "a".repeat(600);

    assert_eq!(words(&long)[0].len(), 500);
}
