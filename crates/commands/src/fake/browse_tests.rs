use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use super::contract::{check_one_terminal, event_shape, send_and_collect};
use super::*;
use crate::{
    ApplyOutcome, BrowseColumn, BrowseEnd, BrowseId, BrowseInfo, BrowseReadOnly, CellEdit,
    ChangeCounts, ChangeSet, ColumnReadOnly, CountOutcome, CountTarget, EditValue, Endpoint,
    ExportFormat, FilterCondition, KeyMode, LoadedRows, PasswordUpdate, RowChange, RowFilter,
    RowIdentity, TableName, bridge,
};

const POSTGRES: ConnectionId = ConnectionId(1);
const SQLITE: ConnectionId = ConnectionId(3);
const BROWSE: BrowseId = BrowseId(1);
const OPEN_REQUEST: RequestId = RequestId(100);

fn connected() -> FakeCore {
    let mut core = FakeCore::new();
    connect(&mut core, POSTGRES);
    core
}

fn connect(core: &mut FakeCore, id: ConnectionId) {
    core.handle(Command::Connect {
        request: RequestId(1),
        id,
        password: PasswordSource::Saved,
        ssh_secret: PasswordSource::Saved,
    });
}

fn table(schema: &str, name: &str) -> TableName {
    TableName {
        schema: schema.to_string(),
        name: name.to_string(),
    }
}

fn open_command(request: RequestId, schema: &str, name: &str) -> Command {
    Command::OpenBrowse {
        request,
        browse: BROWSE,
        connection: POSTGRES,
        table: table(schema, name),
        filter: None,
    }
}

fn opened(schema: &str, name: &str) -> FakeCore {
    let mut core = connected();
    core.handle(open_command(OPEN_REQUEST, schema, name));
    core
}

fn more(core: &mut FakeCore, request: u64) -> Vec<Event> {
    core.handle(Command::BrowseMore {
        request: RequestId(request),
        browse: BROWSE,
    })
}

fn preview(core: &mut FakeCore, request: u64, changes: ChangeSet) -> Vec<Event> {
    core.handle(Command::PreviewChanges {
        request: RequestId(request),
        browse: BROWSE,
        changes,
    })
}

fn apply(core: &mut FakeCore, request: u64, changes: ChangeSet) -> Vec<Event> {
    core.handle(Command::ApplyChanges {
        request: RequestId(request),
        browse: BROWSE,
        changes,
        confirmed: false,
    })
}

fn by_identity(changes: Vec<RowChange>) -> ChangeSet {
    ChangeSet {
        key: KeyMode::Identity,
        changes,
    }
}

fn cell(column: u32, value: &str) -> CellEdit {
    CellEdit {
        column,
        value: EditValue::Text(value.to_string()),
    }
}

fn update(row: u64, column: u32, value: &str) -> RowChange {
    RowChange::Update {
        row,
        cells: vec![cell(column, value)],
    }
}

fn shapes(events: &[Event]) -> Vec<String> {
    events.iter().map(event_shape).collect()
}

fn rows(core: &mut FakeCore, request: RequestId, start: u64, count: u32) -> Vec<Vec<Value>> {
    let events = core.handle(Command::FetchRows {
        result: ResultId {
            request,
            statement: 0,
        },
        start,
        count,
        whole: true,
    });
    match events.into_iter().next() {
        Some(Event::RowsWindow { rows, .. }) => rows,
        other => panic!("expected RowsWindow, got {other:?}"),
    }
}

fn loaded(events: &[Event]) -> LoadedRows {
    match events.last() {
        Some(Event::BrowseOpened { rows, .. } | Event::BrowseRows { rows, .. }) => *rows,
        Some(Event::ChangesApplied {
            outcome: ApplyOutcome::Applied {
                rows: Some(rows), ..
            },
            ..
        }) => *rows,
        other => panic!("expected loaded rows, got {other:?}"),
    }
}

fn info(events: &[Event]) -> BrowseInfo {
    match events.last() {
        Some(Event::BrowseOpened { info, .. }) => info.clone(),
        other => panic!("expected BrowseOpened, got {other:?}"),
    }
}

#[test]
fn each_table_opens_with_its_fixed_shape() {
    let cases = [
        (
            ("public", "users"),
            RowIdentity::PrimaryKey { columns: vec![0] },
            None,
            (200, BrowseEnd::MoreAvailable),
        ),
        (
            ("public", "orders"),
            RowIdentity::UniqueIndex {
                name: "orders_id_key".to_string(),
                columns: vec![0],
            },
            None,
            (200, BrowseEnd::MoreAvailable),
        ),
        (
            ("sales", "invoices"),
            RowIdentity::None,
            None,
            (30, BrowseEnd::EndOfTable),
        ),
        (
            ("public", "active_users"),
            RowIdentity::None,
            Some(BrowseReadOnly::View),
            (100, BrowseEnd::EndOfTable),
        ),
    ];
    for ((schema, name), identity, read_only, (count, end)) in cases {
        let mut core = connected();

        let events = core.handle(open_command(OPEN_REQUEST, schema, name));

        check_one_terminal(&events, OPEN_REQUEST).unwrap();
        let info = info(&events);
        assert_eq!(info.identity, identity, "{name}");
        assert_eq!(info.read_only, read_only, "{name}");
        assert_eq!(loaded(&events), LoadedRows { count, end }, "{name}");
        let first = rows(&mut core, OPEN_REQUEST, 0, 1);
        assert_eq!(first[0].len(), info.columns.len(), "{name}");
    }
}

#[test]
fn browse_more_appends_portions_until_the_end() {
    let mut core = opened("public", "users");
    let expected = [
        (400, BrowseEnd::MoreAvailable),
        (500, BrowseEnd::EndOfTable),
        (500, BrowseEnd::EndOfTable),
    ];
    for (request, (count, end)) in (2..).zip(expected) {
        let events = more(&mut core, request);

        check_one_terminal(&events, RequestId(request)).unwrap();
        assert_eq!(loaded(&events), LoadedRows { count, end });
    }
    let all = rows(&mut core, OPEN_REQUEST, 0, 1000);
    assert_eq!(all.len(), 500);
    assert_eq!(all[499][0], Value::Int(500));
}

#[test]
fn requests_that_cannot_start_fail_with_the_documented_kinds() {
    let mut core = FakeCore::new();
    let disconnected = core.handle(open_command(RequestId(2), "public", "users"));
    assert_eq!(shapes(&disconnected), ["RequestFailed(Connection)"]);

    connect(&mut core, POSTGRES);
    let missing = core.handle(open_command(RequestId(3), "public", "nothing"));
    assert_eq!(shapes(&missing), ["RequestFailed(Database)"]);

    connect(&mut core, SQLITE);
    let sqlite = core.handle(Command::OpenBrowse {
        request: RequestId(4),
        browse: BROWSE,
        connection: SQLITE,
        table: table("main", "notes"),
        filter: None,
    });
    assert_eq!(shapes(&sqlite), ["RequestFailed(Database)"]);

    let change = by_identity(vec![update(0, 1, "x")]);
    let unknown = [
        more(&mut core, 5),
        preview(&mut core, 6, change.clone()),
        apply(&mut core, 7, change),
    ];
    for events in unknown {
        assert_eq!(shapes(&events), ["RequestFailed(UnknownBrowse)"]);
    }
    assert!(
        core.handle(Command::CloseBrowse { browse: BROWSE })
            .is_empty()
    );
}

#[test]
fn a_browse_with_a_request_in_flight_is_busy() {
    let mut core = opened("public", "sleep");

    assert!(more(&mut core, 2).is_empty());

    let change = by_identity(vec![update(0, 1, "x")]);
    let refused = [
        more(&mut core, 3),
        preview(&mut core, 4, change.clone()),
        apply(&mut core, 5, change),
    ];
    for events in refused {
        assert_eq!(shapes(&events), ["RequestFailed(BrowseBusy)"]);
    }

    let closed = core.handle(Command::CloseBrowse { browse: BROWSE });
    check_one_terminal(&closed, RequestId(2)).unwrap();
}

#[test]
fn replacing_or_disconnecting_ends_the_request_in_flight_once() {
    let mut core = opened("public", "sleep");
    more(&mut core, 2);
    let replaced = core.handle(open_command(RequestId(3), "public", "sleep"));
    assert_eq!(
        shapes(&replaced),
        [
            "RequestFailed(UnknownBrowse)",
            "BrowseOpened(MoreAvailable)"
        ]
    );

    more(&mut core, 4);
    let disconnected = core.handle(Command::Disconnect {
        request: RequestId(5),
        id: POSTGRES,
    });
    assert_eq!(
        shapes(&disconnected),
        [
            "ConnectionStateChanged(Disconnected)",
            "RequestFailed(Connection)",
            "RequestCompleted"
        ]
    );
}

#[test]
fn loaded_rows_stay_readable_after_a_disconnect() {
    let mut core = opened("public", "users");
    core.handle(Command::Disconnect {
        request: RequestId(2),
        id: POSTGRES,
    });

    assert_eq!(rows(&mut core, OPEN_REQUEST, 0, 5).len(), 5);
    let change = by_identity(vec![update(0, 1, "x")]);
    assert_eq!(shapes(&more(&mut core, 3)), ["RequestFailed(Connection)"]);
    assert_eq!(
        shapes(&apply(&mut core, 4, change.clone())),
        ["RequestFailed(Connection)"]
    );
    assert_eq!(shapes(&preview(&mut core, 5, change)), ["ChangesPreview"]);
}

#[test]
fn deleting_the_connection_closes_its_browses() {
    let mut core = opened("public", "users");

    let events = core.handle(Command::DeleteConnection {
        request: RequestId(2),
        id: POSTGRES,
    });

    assert_eq!(
        shapes(&events),
        ["BrowseClosed", "ConnectionsChanged", "RequestCompleted"]
    );
    assert_eq!(
        shapes(&more(&mut core, 3)),
        ["RequestFailed(UnknownBrowse)"]
    );
}

#[test]
fn invalid_change_sets_are_rejected() {
    let default_cell = CellEdit {
        column: 1,
        value: EditValue::Default,
    };
    let all_columns = |changes| ChangeSet {
        key: KeyMode::AllColumns,
        changes,
    };
    let delete = |row| RowChange::Delete { row };
    let cases = [
        ("public", "active_users", all_columns(vec![delete(0)])),
        ("public", "users", all_columns(vec![delete(0)])),
        ("sales", "invoices", by_identity(vec![delete(0)])),
        ("public", "users", by_identity(Vec::new())),
        ("public", "users", by_identity(vec![delete(200)])),
        ("public", "users", by_identity(vec![update(0, 9, "x")])),
        ("public", "orders", by_identity(vec![update(0, 0, "9")])),
        (
            "public",
            "users",
            by_identity(vec![RowChange::Update {
                row: 0,
                cells: vec![default_cell],
            }]),
        ),
        (
            "public",
            "users",
            by_identity(vec![update(1, 1, "x"), delete(1)]),
        ),
        (
            "public",
            "users",
            by_identity(vec![RowChange::Update {
                row: 0,
                cells: Vec::new(),
            }]),
        ),
        (
            "public",
            "users",
            by_identity(vec![RowChange::Update {
                row: 0,
                cells: vec![cell(1, "a"), cell(1, "b")],
            }]),
        ),
        (
            "public",
            "users",
            by_identity(vec![RowChange::Insert {
                cells: vec![cell(1, "a"), cell(1, "b")],
            }]),
        ),
    ];
    for (schema, name, changes) in cases {
        let mut core = opened(schema, name);

        let previewed = preview(&mut core, 2, changes.clone());
        let applied = apply(&mut core, 3, changes.clone());

        assert_eq!(
            shapes(&previewed),
            ["RequestFailed(InvalidChange)"],
            "{changes:?}"
        );
        assert_eq!(
            shapes(&applied),
            ["RequestFailed(InvalidChange)"],
            "{changes:?}"
        );
    }
}

#[test]
fn preview_lists_the_statements_in_execution_order() {
    let mut core = opened("public", "users");
    let changes = by_identity(vec![
        RowChange::Insert { cells: Vec::new() },
        update(1, 1, "o'neil"),
        RowChange::Delete { row: 2 },
        RowChange::Insert {
            cells: vec![
                cell(1, "new@example.com"),
                CellEdit {
                    column: 2,
                    value: EditValue::Null,
                },
            ],
        },
    ]);

    let events = preview(&mut core, 2, changes);

    check_one_terminal(&events, RequestId(2)).unwrap();
    let Some(Event::ChangesPreview { sql, .. }) = events.last() else {
        panic!("expected ChangesPreview, got {events:?}");
    };
    let expected = [
        "BEGIN;",
        "DELETE FROM public.users WHERE row = 2; -- expects 1 row",
        "UPDATE public.users SET email = 'o''neil' WHERE row = 1; -- expects 1 row",
        "INSERT INTO public.users DEFAULT VALUES; -- expects 1 row",
        "INSERT INTO public.users (email, nickname) VALUES ('new@example.com', NULL); \
         -- expects 1 row",
        "COMMIT;",
    ];
    assert_eq!(sql, &expected.join("\n"));
}

#[test]
fn the_reload_reflects_applied_edits_and_they_persist() {
    let mut core = opened("sales", "invoices");
    let changes = ChangeSet {
        key: KeyMode::AllColumns,
        changes: vec![
            update(1, 1, "2026-02-02 02:02:02"),
            RowChange::Delete { row: 0 },
            RowChange::Insert { cells: Vec::new() },
            RowChange::Insert {
                cells: vec![cell(0, "900")],
            },
        ],
    };

    let events = apply(&mut core, 2, changes);

    check_one_terminal(&events, RequestId(2)).unwrap();
    let Some(Event::ChangesApplied {
        outcome: ApplyOutcome::Applied { counts, .. },
        ..
    }) = events.last()
    else {
        panic!("expected an applied outcome, got {events:?}");
    };
    assert_eq!(
        *counts,
        ChangeCounts {
            updated: 1,
            inserted: 2,
            deleted: 1,
        }
    );
    assert_eq!(
        loaded(&events),
        LoadedRows {
            count: 31,
            end: BrowseEnd::EndOfTable,
        }
    );
    let reload = rows(&mut core, OPEN_REQUEST, 0, 100);
    assert_eq!(reload[0][0], Value::Int(2));
    assert_eq!(reload[0][1], Value::Timestamp("2026-02-02 02:02:02".into()));
    assert_eq!(reload[29], [Value::Int(31), Value::Null]);
    assert_eq!(reload[30], [Value::Int(900), Value::Null]);

    core.handle(Command::CloseBrowse { browse: BROWSE });
    core.handle(open_command(RequestId(3), "sales", "invoices"));
    assert_eq!(rows(&mut core, RequestId(3), 0, 100), reload);
}

#[test]
fn the_reload_keeps_the_loaded_row_count() {
    let mut core = opened("public", "users");
    more(&mut core, 2);

    let events = apply(
        &mut core,
        3,
        by_identity(vec![RowChange::Delete { row: 0 }]),
    );

    assert_eq!(
        loaded(&events),
        LoadedRows {
            count: 400,
            end: BrowseEnd::MoreAvailable,
        }
    );
    let rest = more(&mut core, 4);
    assert_eq!(loaded(&rest).count, 499);
}

#[test]
fn scripted_values_roll_back_the_whole_change_set() {
    let cases = [
        ("conflict", "ChangesApplied(Conflict(0))"),
        ("duplicate", "ChangesApplied(Conflict(2))"),
        ("fail", "ChangesApplied(Database)"),
    ];
    for (script, shape) in cases {
        let mut core = opened("public", "users");
        let before = rows(&mut core, OPEN_REQUEST, 0, 200);
        let changes = by_identity(vec![
            update(3, 1, script),
            RowChange::Delete { row: 0 },
            update(4, 1, "fine"),
        ]);

        let events = apply(&mut core, 2, changes);

        check_one_terminal(&events, RequestId(2)).unwrap();
        assert_eq!(shapes(&events), [shape]);
        assert!(matches!(
            events.last(),
            Some(Event::ChangesApplied {
                outcome: ApplyOutcome::RolledBack {
                    change: Some(0),
                    ..
                },
                ..
            })
        ));
        assert_eq!(rows(&mut core, OPEN_REQUEST, 0, 200), before);
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        std::thread::yield_now();
    }
}

#[test]
fn browse_requests_keep_their_shape_over_the_bridge() {
    let (ui_link, core_link) = bridge(64, 64);
    let server = std::thread::spawn(move || block_on(connected().serve(core_link)));
    let changes = by_identity(vec![update(0, 1, "x")]);
    let script = [
        (
            2,
            open_command(RequestId(2), "public", "users"),
            "BrowseOpened(MoreAvailable)",
        ),
        (
            3,
            Command::BrowseMore {
                request: RequestId(3),
                browse: BROWSE,
            },
            "BrowseRows(MoreAvailable)",
        ),
        (
            4,
            Command::PreviewChanges {
                request: RequestId(4),
                browse: BROWSE,
                changes: changes.clone(),
            },
            "ChangesPreview",
        ),
        (
            5,
            Command::ApplyChanges {
                request: RequestId(5),
                browse: BROWSE,
                changes,
                confirmed: false,
            },
            "ChangesApplied(Applied)",
        ),
        (
            6,
            Command::ApplyChanges {
                request: RequestId(6),
                browse: BROWSE,
                changes: by_identity(Vec::new()),
                confirmed: false,
            },
            "RequestFailed(InvalidChange)",
        ),
    ];
    block_on(async {
        // @NOTE: the connection list the fake sends on start.
        ui_link.events.recv().await.unwrap();
        for (request, command, expected) in script {
            let events = send_and_collect(
                &ui_link.commands,
                &ui_link.events,
                command,
                RequestId(request),
            )
            .await;
            check_one_terminal(&events, RequestId(request)).unwrap();
            assert_eq!(shapes(&events), [expected]);
        }
    });
    drop(ui_link);
    server.join().unwrap();
}

#[test]
fn browse_types_are_plain_comparable_data() {
    let column = BrowseColumn {
        meta: crate::ColumnMeta {
            name: "total".to_string(),
            type_name: "numeric".to_string(),
            nullable: None,
        },
        has_default: false,
        read_only: Some(ColumnReadOnly::Generated),
    };
    assert_eq!(column.clone(), column);
    let command = Command::ApplyChanges {
        request: RequestId(1),
        browse: BROWSE,
        changes: by_identity(vec![update(0, 1, "x")]),
        confirmed: false,
    };
    assert!(format!("{:?}", command.clone()).contains("ApplyChanges"));
}

#[test]
fn saving_another_database_marks_the_browse_stale() {
    let mut core = opened("public", "users");
    let Some(mut settings) = core
        .connections
        .iter()
        .find(|known| known.id == POSTGRES)
        .map(|known| known.settings.clone())
    else {
        panic!("the fake has its Postgres connection");
    };
    let Endpoint::Server(server) = &mut settings.endpoint else {
        panic!("a server connection");
    };
    server.database = "elsewhere".to_string();

    let events = core.handle(Command::SaveConnection {
        request: RequestId(2),
        id: Some(POSTGRES),
        settings,
        password: PasswordUpdate::Keep,
        ssh_secret: PasswordUpdate::Keep,
        folder: None,
    });

    assert!(
        shapes(&events).contains(&"BrowseStale".to_string()),
        "{events:?}"
    );
    connect(&mut core, POSTGRES);
    let change = by_identity(vec![update(0, 1, "x")]);
    assert_eq!(
        shapes(&apply(&mut core, 3, change.clone())),
        ["RequestFailed(StaleBrowse)"]
    );
    assert_eq!(
        shapes(&preview(&mut core, 4, change)),
        ["RequestFailed(StaleBrowse)"]
    );
    assert_eq!(shapes(&more(&mut core, 5)), ["RequestFailed(StaleBrowse)"]);
}

#[test]
fn a_lost_commit_answer_leaves_an_unknown_outcome() {
    let mut core = opened("public", "users");
    let change = by_identity(vec![update(0, 1, "lost")]);

    assert_eq!(
        shapes(&apply(&mut core, 3, change.clone())),
        ["ChangesApplied(Unknown)"]
    );
    assert_eq!(
        shapes(&apply(&mut core, 4, change)),
        ["RequestFailed(StaleBrowse)"]
    );
}

#[test]
fn a_delete_of_a_row_changed_elsewhere_is_a_conflict() {
    let mut core = opened("public", "users");
    core.handle(Command::OpenBrowse {
        request: RequestId(3),
        browse: BrowseId(2),
        connection: POSTGRES,
        table: table("public", "users"),
        filter: None,
    });
    apply(&mut core, 4, by_identity(vec![update(0, 1, "changed")]));

    let events = core.handle(Command::ApplyChanges {
        request: RequestId(5),
        browse: BrowseId(2),
        changes: by_identity(vec![RowChange::Delete { row: 0 }]),
        confirmed: false,
    });

    assert_eq!(shapes(&events), ["ChangesApplied(Conflict(0))"]);
}

fn filtered(column: &str, value: Value) -> Option<RowFilter> {
    Some(RowFilter {
        conditions: vec![FilterCondition {
            column: column.to_string(),
            value,
        }],
    })
}

fn open_filtered(core: &mut FakeCore, name: &str, filter: Option<RowFilter>) -> Vec<Event> {
    core.handle(Command::OpenBrowse {
        request: RequestId(70),
        browse: BrowseId(7),
        connection: POSTGRES,
        table: TableName {
            schema: "public".to_string(),
            name: name.to_string(),
        },
        filter,
    })
}

fn failure(events: &[Event]) -> ErrorKind {
    match events.last() {
        Some(Event::RequestFailed { error, .. }) => error.kind.clone(),
        other => panic!("expected a failure, got {other:?}"),
    }
}

#[test]
fn a_filter_keeps_its_rows_in_the_browse_count_and_export() {
    let mut core = connected();
    let filter = filtered("user_id", Value::Int(3));

    let events = open_filtered(&mut core, "orders", filter);

    let Some(Event::BrowseOpened { info, rows, .. }) = events.last() else {
        panic!("{events:?}");
    };
    assert_eq!((rows.count, info.row_estimate), (1, None));
    let counted = core.handle(Command::CountRows {
        request: RequestId(71),
        target: CountTarget::Table {
            browse: BrowseId(7),
        },
    });
    assert!(matches!(
        &counted[..],
        [Event::RowsCounted {
            outcome: CountOutcome::Counted(count),
            ..
        }] if count.rows == 1
    ));
    let exported = core.handle(Command::ExportBrowse {
        request: RequestId(72),
        browse: BrowseId(7),
        path: "unused.json".into(),
        format: ExportFormat::Json,
    });
    assert!(matches!(
        exported.last(),
        Some(Event::ExportFinished {
            rows_written: 1,
            ..
        })
    ));
}

#[test]
fn a_filter_that_does_not_fit_is_refused() {
    let mut core = connected();
    for filter in [
        filtered("nothing", Value::Int(1)),
        filtered("user_id", Value::Null),
        filtered("user_id", Value::Text("' OR 1=1".into())),
        Some(RowFilter {
            conditions: Vec::new(),
        }),
    ] {
        let events = open_filtered(&mut core, "orders", filter);

        assert_eq!(failure(&events), ErrorKind::InvalidFilter);
    }
}

#[test]
fn a_slow_filtered_read_waits_for_its_cancel() {
    let mut core = connected();
    let filter = filtered("id", Value::Int(1));
    assert!(open_filtered(&mut core, "sleep", filter).is_empty());

    let events = core.handle(Command::CancelBrowse {
        request: RequestId(70),
    });

    assert_eq!(failure(&events), ErrorKind::BrowseCancelled);
    let again = core.handle(Command::CancelBrowse {
        request: RequestId(70),
    });
    assert!(again.is_empty());
}
