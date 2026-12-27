use std::path::PathBuf;

use super::FakeCore;
use super::contract::check_one_terminal;
use crate::{
    Command, ConnectionId, ErrorKind, Event, ExecuteTarget, HistoryEntry, HistoryId, HistoryNotice,
    HistoryOutcome, HistoryPage, HistoryProblem, HistoryQuery, HistoryRows, LocalTime, RequestId,
    SavedConnection, TabId,
};

const TAB: TabId = TabId(1);
const REQUEST: RequestId = RequestId(9);

fn core_with_tab(connection: u64) -> FakeCore {
    let mut core = FakeCore::new();
    open_tab(&mut core, connection);
    core
}

fn open_tab(core: &mut FakeCore, connection: u64) {
    core.handle(Command::OpenTab {
        tab: TAB,
        connection: ConnectionId(connection),
    });
}

fn execute(core: &mut FakeCore, script: &str, target: ExecuteTarget) -> Vec<Event> {
    core.handle(Command::Execute {
        parameters: crate::Parameters::AsWritten,
        request: REQUEST,
        tab: TAB,
        script: script.to_owned(),
        target,
        confirmed: true,
    })
}

fn run(core: &mut FakeCore, script: &str) {
    execute(core, script, ExecuteTarget::All);
}

fn page(core: &mut FakeCore, query: HistoryQuery) -> HistoryPage {
    let events = core.handle(Command::SearchHistory {
        request: REQUEST,
        query,
    });
    check_one_terminal(&events, REQUEST).unwrap();
    match events.into_iter().next() {
        Some(Event::HistoryLoaded { page, .. }) => page,
        other => panic!("expected a page, got {other:?}"),
    }
}

fn entries(core: &mut FakeCore) -> Vec<HistoryEntry> {
    page(core, HistoryQuery::default()).entries
}

fn texts(core: &mut FakeCore, text: &str) -> Vec<String> {
    let query = HistoryQuery {
        text: text.to_owned(),
        ..HistoryQuery::default()
    };
    let entries = page(core, query).entries;
    entries.iter().map(|entry| entry.sql.to_string()).collect()
}

#[test]
fn a_run_is_kept_with_its_facts() {
    let mut core = core_with_tab(1);

    run(&mut core, "  select 3  \n");

    let entries = entries(&mut core);
    let entry = &entries[0];
    assert_eq!(&*entry.sql, "select 3");
    assert_eq!(entry.rows, Some(HistoryRows::Returned(3)));
    assert_eq!(entry.outcome, HistoryOutcome::Completed);
    assert_eq!(entry.database.as_deref(), Some("dbased"));
    let started = LocalTime {
        year: 2026,
        month: 12,
        day: 26,
        hour: 9,
        minute: 0,
    };
    assert_eq!(entry.ran_at, started);
}

#[test]
fn the_current_statement_and_a_selection_record_only_their_text() {
    let mut core = core_with_tab(1);
    let script = "select 1; select 2;";

    execute(&mut core, script, ExecuteTarget::Current { cursor: 12 });
    let target = ExecuteTarget::Selection { start: 0, end: 10 };
    execute(&mut core, script, target);

    assert_eq!(texts(&mut core, ""), ["select 1;", "select 2"]);
}

#[test]
fn the_same_text_is_one_entry_that_moves_up() {
    let mut core = core_with_tab(1);

    run(&mut core, "select 1");
    run(&mut core, "select 2");
    run(&mut core, "select 1");
    run(&mut core, "select  1");

    let entries = entries(&mut core);
    let found: Vec<(&str, u32)> = entries
        .iter()
        .map(|entry| (&*entry.sql, entry.run_count))
        .collect();
    assert_eq!(found, [("select  1", 1), ("select 1", 2), ("select 2", 1)]);
}

#[test]
fn a_failed_script_says_where_it_stopped() {
    let mut core = core_with_tab(1);

    run(&mut core, "select 1; fail; select 2");

    let entries = entries(&mut core);
    assert_eq!(entries[0].statements, 3);
    assert_eq!(entries[0].rows, None);
    let failed = HistoryOutcome::Failed {
        statement: 2,
        message: "syntax error".to_owned(),
    };
    assert_eq!(entries[0].outcome, failed);
}

#[test]
fn a_cancelled_run_is_kept_when_it_ends() {
    let mut core = core_with_tab(1);
    run(&mut core, "sleep");
    assert!(entries(&mut core).is_empty());

    core.handle(Command::Cancel {
        tab: TAB,
        request: REQUEST,
    });

    let entries = entries(&mut core);
    let cancelled = HistoryOutcome::Cancelled { statement: 1 };
    assert_eq!(entries[0].outcome, cancelled);
}

#[test]
fn closing_the_tab_keeps_its_running_statement() {
    let mut core = core_with_tab(1);
    run(&mut core, "sleep");

    core.handle(Command::CloseTab { tab: TAB });

    assert_eq!(entries(&mut core).len(), 1);
}

#[test]
fn passwords_and_very_long_texts_are_left_out() {
    let mut core = core_with_tab(1);

    run(&mut core, "alter role app password 'hunter2'");
    run(&mut core, &format!("select {}", "1,".repeat(200_000)));
    execute(&mut core, "   ", ExecuteTarget::All);

    assert!(entries(&mut core).is_empty());
}

#[test]
fn a_mysql_use_shows_in_the_next_run() {
    let mut core = core_with_tab(2);

    run(&mut core, "use shop");
    run(&mut core, "select 1");

    let entries = entries(&mut core);
    let databases: Vec<_> = entries
        .iter()
        .map(|entry| entry.database.as_deref())
        .collect();
    assert_eq!(databases, [Some("shop"), Some("dbased")]);
}

#[test]
fn every_word_must_match_and_wildcards_mean_nothing() {
    let mut core = core_with_tab(1);
    run(&mut core, "select * from ORDERS where state = 'late'");
    run(&mut core, "select '100%'");
    run(&mut core, "select '1000'");

    assert_eq!(texts(&mut core, "late orders").len(), 1);
    assert_eq!(texts(&mut core, "100%"), ["select '100%'"]);
    assert!(texts(&mut core, "late refunds").is_empty());
}

#[test]
fn pages_of_100_show_each_entry_once() {
    let mut core = FakeCore::with_generated_history(250);
    let mut query = HistoryQuery::default();
    let mut ids = Vec::new();
    let mut sizes = Vec::new();

    loop {
        let page = page(&mut core, query.clone());
        assert_eq!(page.connections.is_empty(), query.after.is_some());
        sizes.push(page.entries.len());
        ids.extend(page.entries.iter().map(|entry| entry.id));
        let Some(next) = page.next else { break };
        query.after = Some(next);
    }

    assert_eq!(sizes, [100, 100, 50]);
    let newest_first: Vec<HistoryId> = (1..=250).rev().map(HistoryId).collect();
    assert_eq!(ids, newest_first);
}

#[test]
fn a_page_holds_about_a_megabyte_of_sql() {
    let mut core = core_with_tab(1);
    for index in 0..6 {
        run(
            &mut core,
            &format!("select {index}{}", " ".repeat(250_000) + "x"),
        );
    }

    let first = page(&mut core, HistoryQuery::default());

    assert_eq!(first.entries.len(), 4);
    assert!(first.next.is_some());
}

#[test]
fn the_sample_has_what_the_screenshots_show() {
    let mut core = FakeCore::with_history();

    let first = page(&mut core, HistoryQuery::default());

    assert_eq!(first.entries.len(), 8);
    assert_eq!(first.connections.len(), 4);
    let deleted = SavedConnection {
        id: ConnectionId(9),
        name: "Old staging".to_owned(),
    };
    let query = HistoryQuery {
        connection: Some(deleted),
        ..HistoryQuery::default()
    };
    assert_eq!(page(&mut core, query).entries.len(), 1);
}

#[test]
fn a_rename_takes_the_entries_along() {
    let mut core = core_with_tab(1);
    run(&mut core, "select 1");
    let mut settings = core.connections[0].settings.clone();
    settings.name = "Renamed".to_owned();

    core.handle(Command::SaveConnection {
        request: REQUEST,
        id: Some(ConnectionId(1)),
        settings,
        password: crate::PasswordUpdate::Keep,
        ssh_secret: crate::PasswordUpdate::Keep,
        folder: None,
    });

    assert_eq!(entries(&mut core)[0].connection.name, "Renamed");
}

#[test]
fn deleting_clearing_and_turning_off_each_end_once() {
    let mut core = core_with_tab(1);
    run(&mut core, "select 1");
    run(&mut core, "select 2");
    let id = entries(&mut core)[0].id;
    let done = [Event::RequestCompleted { request: REQUEST }];
    let request = REQUEST;

    assert_eq!(
        core.handle(Command::DeleteHistoryEntry { request, id }),
        done
    );
    assert_eq!(
        core.handle(Command::DeleteHistoryEntry { request, id }),
        done
    );
    assert_eq!(texts(&mut core, ""), ["select 1"]);
    assert_eq!(core.handle(Command::ClearHistory { request }), done);
    assert!(entries(&mut core).is_empty());

    run(&mut core, "select 3");
    let off = Command::SetHistoryKeeping {
        request,
        enabled: false,
    };
    assert_eq!(core.handle(off), done);
    run(&mut core, "select 4");
    assert!(entries(&mut core).is_empty());
    assert!(!core.keeps_history());
}

#[test]
fn a_failing_history_says_why() {
    let mut core = FakeCore::with_failing_history();
    let request = REQUEST;
    let commands = [
        Command::SearchHistory {
            request,
            query: HistoryQuery::default(),
        },
        Command::DeleteHistoryEntry {
            request,
            id: HistoryId(1),
        },
        Command::ClearHistory { request },
        Command::SetHistoryKeeping {
            request,
            enabled: false,
        },
    ];

    for command in commands {
        let events = core.handle(command);
        check_one_terminal(&events, request).unwrap();
        assert!(matches!(
            &events[..],
            [Event::RequestFailed { error, .. }]
                if matches!(error.kind, ErrorKind::HistoryStorage(HistoryProblem::Storage(_)))
        ));
    }
    assert!(!core.keeps_history());
}

#[test]
fn a_notice_comes_with_the_page() {
    let notice = HistoryNotice::Replaced {
        broken: PathBuf::from("history.broken-1.db"),
    };
    let mut core = FakeCore::new().with_history_notice(notice.clone());

    assert_eq!(
        page(&mut core, HistoryQuery::default()).notice,
        Some(notice)
    );
}

#[test]
fn debug_never_prints_sql_or_messages() {
    let mut core = core_with_tab(1);
    run(&mut core, "select 'sensitive'; fail");
    let query = HistoryQuery {
        text: "sensitive".to_owned(),
        ..HistoryQuery::default()
    };
    let command = Command::SearchHistory {
        request: REQUEST,
        query,
    };

    let asked = format!("{command:?}");
    let answered = format!("{:?}", core.handle(command));

    assert!(!asked.contains("sensitive"), "{asked}");
    assert!(!answered.contains("sensitive"), "{answered}");
    assert!(!answered.contains("syntax error"), "{answered}");
}
