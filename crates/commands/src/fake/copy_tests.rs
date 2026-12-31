use super::contract::{check_one_terminal, event_shape};
use super::*;
use crate::{
    BrowseId, CellEdit, ChangeSet, CopyFormat, CopyNote, CopyOutcome, CopySelection, EditValue,
    KeyMode, RowChange, TableName,
};

const TAB: TabId = TabId(1);
const POSTGRES: ConnectionId = ConnectionId(1);
const BROWSE: BrowseId = BrowseId(1);

fn result(request: u64) -> ResultId {
    ResultId {
        request: RequestId(request),
        statement: 0,
    }
}

/// A core holding the result of `select <rows> <columns>`.
fn with_result(rows: u64, columns: usize) -> FakeCore {
    let mut core = FakeCore::new();
    core.handle(Command::OpenTab {
        tab: TAB,
        connection: POSTGRES,
    });
    core.handle(Command::Execute {
        parameters: crate::Parameters::AsWritten,
        request: RequestId(1),
        tab: TAB,
        script: format!("select {rows} {columns}"),
        target: ExecuteTarget::All,
        confirmed: false,
    });
    core
}

fn with_browse() -> FakeCore {
    let mut core = FakeCore::new();
    core.handle(Command::Connect {
        request: RequestId(1),
        id: POSTGRES,
        password: PasswordSource::Saved,
        ssh_secret: PasswordSource::Saved,
    });
    core.handle(Command::OpenBrowse {
        request: RequestId(1),
        browse: BROWSE,
        connection: POSTGRES,
        table: TableName {
            schema: "public".into(),
            name: "users".into(),
        },
        filter: None,
    });
    core
}

fn selection(rows: std::ops::Range<u64>, columns: &[u32]) -> CopySelection {
    CopySelection {
        rows: std::iter::once(rows).collect(),
        columns: columns.to_vec(),
        staged: Vec::new(),
    }
}

fn copy(
    core: &mut FakeCore,
    request: u64,
    selection: CopySelection,
    format: CopyFormat,
) -> Vec<Event> {
    core.handle(Command::CopyRows {
        request: RequestId(request),
        result: result(1),
        selection,
        format,
    })
}

fn outcome(events: &[Event], request: u64) -> CopyOutcome {
    check_one_terminal(events, RequestId(request)).unwrap();
    match events.last() {
        Some(Event::RowsCopied { outcome, .. }) => outcome.clone(),
        other => panic!("expected RowsCopied, got {other:?}"),
    }
}

fn text(events: &[Event], request: u64) -> String {
    match outcome(events, request) {
        CopyOutcome::Ready(copied) => copied.text,
        other => panic!("expected a text, got {other:?}"),
    }
}

fn shapes(events: &[Event]) -> Vec<String> {
    events.iter().map(event_shape).collect()
}

fn cell(column: u32, value: EditValue) -> CellEdit {
    CellEdit { column, value }
}

#[test]
fn the_answer_names_the_format_and_size_then_holds_the_values() {
    let mut core = with_result(10, 2);
    let events = copy(&mut core, 2, selection(1..3, &[1, 0]), CopyFormat::Csv);
    assert_eq!(text(&events, 2), "Csv 2x2\nfalse\t1\ntrue\t2");
}

#[test]
fn at_most_a_hundred_rows_are_written_and_all_are_counted() {
    let mut core = with_result(1_000, 1);
    let events = copy(&mut core, 2, selection(0..1_000, &[0]), CopyFormat::Text);
    let CopyOutcome::Ready(copied) = outcome(&events, 2) else {
        panic!("expected a text");
    };
    assert_eq!(copied.rows, 1_000);
    assert_eq!(copied.text.lines().count(), 101);
}

#[test]
fn staged_values_are_applied_and_new_rows_come_first() {
    let mut core = with_browse();
    let mut wanted = selection(0..2, &[0, 1]);
    wanted.staged = vec![
        RowChange::Insert {
            cells: vec![cell(1, EditValue::Text("new@example.test".into()))],
        },
        RowChange::Update {
            row: 1,
            cells: vec![cell(1, EditValue::Null)],
        },
    ];
    let events = copy(&mut core, 2, wanted, CopyFormat::Text);
    let lines: Vec<String> = text(&events, 2).lines().map(str::to_owned).collect();
    assert_eq!(lines[0], "Text 3x2");
    assert_eq!(lines[1], "\tnew@example.test");
    assert_eq!(lines.len(), 4);
    assert!(lines[3].ends_with('\t'), "{lines:?}");
}

#[test]
fn an_insert_of_a_query_result_has_no_single_table() {
    let mut core = with_result(3, 2);
    let events = copy(&mut core, 2, selection(0..1, &[0]), CopyFormat::SqlInsert);
    let CopyOutcome::Ready(copied) = outcome(&events, 2) else {
        panic!("expected a text");
    };
    assert_eq!(copied.notes, [CopyNote::NoSingleTable]);

    let mut core = with_browse();
    let events = copy(&mut core, 2, selection(0..1, &[0]), CopyFormat::SqlInsert);
    let CopyOutcome::Ready(copied) = outcome(&events, 2) else {
        panic!("expected a text");
    };
    assert!(copied.notes.is_empty());
}

#[test]
fn too_many_rows_and_no_rows_have_no_text() {
    let mut core = with_result(200_000, 1);
    let events = copy(&mut core, 2, selection(0..100_001, &[0]), CopyFormat::Text);
    assert_eq!(shapes(&events), ["RowsCopied(TooLarge)"]);
    let events = copy(&mut core, 3, selection(0..100_000, &[0]), CopyFormat::Text);
    assert_eq!(shapes(&events), ["RowsCopied(Ready)"]);
    let nothing = CopySelection {
        rows: Vec::new(),
        columns: vec![0],
        staged: Vec::new(),
    };
    let events = copy(&mut core, 4, nothing, CopyFormat::Text);
    assert_eq!(shapes(&events), ["RowsCopied(Nothing)"]);
}

#[test]
fn bad_requests_end_in_one_failure() {
    let mut core = with_result(10, 2);
    let update_outside = |row, column| {
        let mut wanted = selection(0..1, &[0]);
        wanted.staged = vec![RowChange::Update {
            row,
            cells: vec![cell(column, EditValue::Null)],
        }];
        wanted
    };
    let cases = [
        (selection(0..1, &[]), CopyFormat::Text),
        (selection(0..1, &[2]), CopyFormat::Text),
        (selection(0..11, &[0]), CopyFormat::Text),
        (selection(3..3, &[0]), CopyFormat::Text),
        (selection(0..1, &[0, 1]), CopyFormat::SqlInList),
        (update_outside(10, 0), CopyFormat::Text),
        (update_outside(0, 2), CopyFormat::Text),
    ];
    for (wanted, format) in cases {
        let events = copy(&mut core, 2, wanted, format);
        assert_eq!(shapes(&events), ["RequestFailed(InvalidSelection)"]);
    }
    let events = core.handle(Command::CopyRows {
        request: RequestId(3),
        result: result(99),
        selection: selection(0..1, &[0]),
        format: CopyFormat::Text,
    });
    assert_eq!(shapes(&events), ["RequestFailed(UnknownResult)"]);
}

#[test]
fn a_held_copy_ends_once_when_cancelled() {
    let mut core = with_result(100_000, 1);
    let held = copy(&mut core, 2, selection(0..77_777, &[0]), CopyFormat::Text);
    assert!(held.is_empty());
    let other = core.handle(Command::CancelCopy {
        request: RequestId(9),
    });
    assert!(other.is_empty());
    let cancel = Command::CancelCopy {
        request: RequestId(2),
    };
    let events = core.handle(cancel.clone());
    assert_eq!(outcome(&events, 2), CopyOutcome::Cancelled);
    assert!(core.handle(cancel).is_empty());
}

#[test]
fn a_newer_copy_and_a_release_cancel_the_held_one() {
    let mut core = with_result(100_000, 1);
    copy(&mut core, 2, selection(0..77_777, &[0]), CopyFormat::Text);
    let events = copy(&mut core, 3, selection(0..1, &[0]), CopyFormat::Text);
    assert_eq!(
        shapes(&events),
        ["RowsCopied(Cancelled)", "RowsCopied(Ready)"]
    );

    copy(&mut core, 4, selection(0..77_777, &[0]), CopyFormat::Text);
    let events = core.handle(Command::ReleaseResult { result: result(1) });
    assert_eq!(outcome(&events, 4), CopyOutcome::Cancelled);

    let mut core = with_result(100_000, 1);
    copy(&mut core, 5, selection(0..77_777, &[0]), CopyFormat::Text);
    let events = core.handle(Command::CloseTab { tab: TAB });
    assert_eq!(shapes(&events), ["TabClosed", "RowsCopied(Cancelled)"]);
}

#[test]
fn an_apply_cancels_the_copy_of_the_rows_it_reloads() {
    let mut core = with_browse();
    // @NOTE: a browse holds too few rows to be held by size, so the copy is planted.
    core.pending_copy = Some(copy::PendingCopy::new(RequestId(2), result(1)));
    let events = core.handle(Command::ApplyChanges {
        request: RequestId(3),
        browse: BROWSE,
        changes: ChangeSet {
            key: KeyMode::Identity,
            changes: vec![RowChange::Delete { row: 0 }],
        },
        confirmed: false,
    });
    assert_eq!(
        shapes(&events),
        ["RowsCopied(Cancelled)", "ChangesApplied(Applied)"]
    );
}

#[test]
fn a_refusal_names_the_limit_in_force() {
    let mut core = with_result(200_000, 1);
    for (request, limit) in [(2, crate::Limits::default().copy_bytes()), (3, 42)] {
        core.set_copy_limit(limit);
        let events = copy(
            &mut core,
            request,
            selection(0..100_001, &[0]),
            CopyFormat::Text,
        );
        assert_eq!(outcome(&events, request), CopyOutcome::TooLarge { limit });
    }
}
