use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use secrecy::SecretString;

use super::contract::{
    check_execution_order, check_one_terminal, collect_until_terminal, event_shape, is_terminal,
    send_and_collect,
};
use super::*;
use crate::{
    COMMAND_CAPACITY, ConnectionSettings, CsvOptions, DatabaseKind, EVENT_CAPACITY, Endpoint,
    ErrorKind, ExportFormat, ExportStatus, FileEndpoint, ServerEndpoint, ServerKind, TlsMode,
    bridge,
};

const TAB: TabId = TabId(1);
const POSTGRES: ConnectionId = ConnectionId(1);

fn opened() -> FakeCore {
    let mut core = FakeCore::new();
    core.handle(Command::OpenTab {
        tab: TAB,
        connection: POSTGRES,
    });
    core
}

fn execute(core: &mut FakeCore, request: u64, script: &str) -> Vec<Event> {
    core.handle(Command::Execute {
        parameters: crate::Parameters::AsWritten,
        request: RequestId(request),
        tab: TAB,
        script: script.to_string(),
        target: ExecuteTarget::All,
        confirmed: false,
    })
}

fn shapes(events: &[Event]) -> Vec<String> {
    events.iter().map(event_shape).collect()
}

/// Execution events only, without connect and session noise.
fn execution_shapes(events: &[Event]) -> Vec<String> {
    shapes(events)
        .into_iter()
        .filter(|shape| {
            shape.starts_with("Execution")
                || shape.starts_with("Result")
                || shape.starts_with("RequestFailed")
        })
        .collect()
}

#[test]
fn scripts_produce_the_expected_event_sequences() {
    let cases: [(&str, &[&str]); 6] = [
        (
            "select 3",
            &[
                "ExecutionStarted(1)",
                "ResultStarted",
                "ResultProgress",
                "ResultFinished(Completed)",
                "ExecutionFinished(Completed)",
            ],
        ),
        (
            "select 1; select 2",
            &[
                "ExecutionStarted(2)",
                "ResultStarted",
                "ResultProgress",
                "ResultFinished(Completed)",
                "ResultStarted",
                "ResultProgress",
                "ResultFinished(Completed)",
                "ExecutionFinished(Completed)",
            ],
        ),
        (
            "select 1; fail; select 2",
            &[
                "ExecutionStarted(3)",
                "ResultStarted",
                "ResultProgress",
                "ResultFinished(Completed)",
                "ResultStarted",
                "ResultFinished(Failed)",
                "ExecutionFinished(StoppedOnError { statement: 1 })",
            ],
        ),
        (
            "update t set a = 1",
            &[
                "ExecutionStarted(1)",
                "ResultStarted",
                "ResultFinished(Completed)",
                "ExecutionFinished(Completed)",
            ],
        ),
        (
            "select 6000000",
            &[
                "ExecutionStarted(1)",
                "ResultStarted",
                "ResultProgress",
                "ResultFinished(Truncated)",
                "ExecutionFinished(Completed)",
            ],
        ),
        (
            "select 1; sleep; select 2",
            &[
                "ExecutionStarted(3)",
                "ResultStarted",
                "ResultProgress",
                "ResultFinished(Completed)",
                "ResultStarted",
            ],
        ),
    ];
    for (script, expected) in cases {
        let mut core = opened();
        let events = execute(&mut core, 10, script);
        assert_eq!(execution_shapes(&events), expected, "script: {script}");
        check_execution_order(&events)
            .or_else(|message| {
                // @NOTE: a sleeping script is still running, so it has no ExecutionFinished yet.
                if script.contains("sleep") {
                    Ok(())
                } else {
                    Err(message)
                }
            })
            .unwrap();
    }
}

#[test]
fn every_request_ends_with_exactly_one_terminal_event() {
    let mut core = opened();
    let settings = ConnectionSettings {
        name: "new".into(),
        endpoint: Endpoint::Server(ServerEndpoint {
            kind: ServerKind::MySql,
            host: "h".into(),
            port: 1,
            user: "u".into(),
            database: "d".into(),
            tls: TlsMode::Disable,
            ca_file: None,
            ssh: None,
        }),
        environment: None,
        confirm_writes: false,
        transaction_mode: Default::default(),
        read_only: false,
    };
    let requests: Vec<(u64, Command)> = vec![
        (
            1,
            Command::SaveConnection {
                request: RequestId(1),
                id: None,
                settings: settings.clone(),
                password: PasswordUpdate::Save(SecretString::from("pw")),
                ssh_secret: PasswordUpdate::Keep,
                folder: None,
            },
        ),
        (
            2,
            Command::TestConnection {
                request: RequestId(2),
                id: None,
                settings,
                password: PasswordSource::Typed(SecretString::from("pw")),
                ssh_secret: PasswordSource::Saved,
            },
        ),
        (
            3,
            Command::Connect {
                request: RequestId(3),
                id: POSTGRES,
                password: PasswordSource::Saved,
                ssh_secret: PasswordSource::Saved,
            },
        ),
        (
            4,
            Command::LoadChildren {
                request: RequestId(4),
                connection: POSTGRES,
                node: MetadataNode::Connection,
            },
        ),
        (
            5,
            Command::Execute {
                parameters: crate::Parameters::AsWritten,
                request: RequestId(5),
                tab: TAB,
                script: "select 2".into(),
                target: ExecuteTarget::All,
                confirmed: false,
            },
        ),
        (
            6,
            Command::Execute {
                parameters: crate::Parameters::AsWritten,
                request: RequestId(6),
                tab: TabId(99),
                script: "select 2".into(),
                target: ExecuteTarget::All,
                confirmed: false,
            },
        ),
        (
            7,
            Command::Execute {
                parameters: crate::Parameters::AsWritten,
                request: RequestId(7),
                tab: TAB,
                script: "  ".into(),
                target: ExecuteTarget::All,
                confirmed: false,
            },
        ),
        (
            8,
            Command::Disconnect {
                request: RequestId(8),
                id: POSTGRES,
            },
        ),
        (
            9,
            Command::DeleteConnection {
                request: RequestId(9),
                id: ConnectionId(77),
            },
        ),
    ];
    for (request, command) in requests {
        let events = core.handle(command);
        check_one_terminal(&events, RequestId(request)).unwrap();
    }
}

fn fetch(core: &mut FakeCore, start: u64, count: u32) -> (u64, Vec<Vec<Value>>) {
    let events = core.handle(Command::FetchRows {
        result: ResultId {
            request: RequestId(1),
            statement: 0,
        },
        start,
        count,
        whole: true,
    });
    match events.into_iter().next() {
        Some(Event::RowsWindow { start, rows, .. }) => (start, rows),
        other => panic!("expected RowsWindow, got {other:?}"),
    }
}

#[test]
fn rows_window_respects_bounds_at_start_middle_and_end() {
    let mut core = opened();
    execute(&mut core, 1, "select 1000");

    let (start, rows) = fetch(&mut core, 0, 200);
    assert_eq!((start, rows.len()), (0, 200));
    assert_eq!(rows[0][0], Value::Int(0));

    let (start, rows) = fetch(&mut core, 500, 200);
    assert_eq!((start, rows.len()), (500, 200));
    assert_eq!(rows[0][0], Value::Int(500));
    assert_eq!(rows[199][0], Value::Int(699));

    let (_, rows) = fetch(&mut core, 900, 200);
    assert_eq!(rows.len(), 100);
    assert_eq!(rows[99][0], Value::Int(999));

    let (_, rows) = fetch(&mut core, 1000, 200);
    assert!(rows.is_empty());
    let (_, rows) = fetch(&mut core, 5000, 200);
    assert!(rows.is_empty());
}

#[test]
fn rows_are_deterministic_and_cover_every_value_variant() {
    let mut core = opened();
    execute(&mut core, 1, "select 10");
    let (_, first) = fetch(&mut core, 0, 10);
    let (_, second) = fetch(&mut core, 0, 10);
    assert_eq!(first, second);

    let discriminants: std::collections::HashSet<_> =
        first.iter().flatten().map(std::mem::discriminant).collect();
    assert_eq!(discriminants.len(), 13);
    assert_eq!(first[0].len(), rows::column_count("select 1"));
}

#[test]
fn five_million_rows_cost_nothing_to_serve() {
    let mut core = opened();
    let events = execute(&mut core, 1, "select 5000000");
    assert!(shapes(&events).contains(&"ResultFinished(Completed)".to_string()));
    let (_, rows) = fetch(&mut core, 4_999_900, 200);
    assert_eq!(rows.len(), 100);
    assert_eq!(rows[99][0], Value::Int(4_999_999));
}

#[test]
fn sleep_runs_until_cancelled() {
    let mut core = opened();
    let events = execute(&mut core, 5, "sleep; select 1");
    assert!(
        !shapes(&events)
            .iter()
            .any(|shape| shape.starts_with("ExecutionFinished"))
    );

    let busy = execute(&mut core, 6, "select 1");
    assert_eq!(shapes(&busy), ["RequestFailed(TabBusy)"]);

    let cancelled = core.handle(Command::Cancel {
        tab: TAB,
        request: RequestId(5),
    });
    assert_eq!(
        shapes(&cancelled),
        [
            "ResultFinished(Cancelled)",
            "ExecutionFinished(Cancelled { statement: 0 })"
        ]
    );
    let mut all = events;
    all.extend(cancelled);
    check_execution_order(&all).unwrap();
    check_one_terminal(&all, RequestId(5)).unwrap();

    let after = execute(&mut core, 7, "select 1");
    assert!(shapes(&after).contains(&"ExecutionFinished(Completed)".to_string()));
}

#[test]
fn cancel_of_another_request_is_ignored() {
    let mut core = opened();
    execute(&mut core, 5, "sleep");
    let events = core.handle(Command::Cancel {
        tab: TAB,
        request: RequestId(99),
    });
    assert!(events.is_empty());
}

#[test]
fn closing_a_sleeping_tab_cancels_then_closes() {
    let mut core = opened();
    execute(&mut core, 5, "sleep");
    let events = core.handle(Command::CloseTab { tab: TAB });
    assert_eq!(
        shapes(&events),
        [
            "ResultFinished(Cancelled)",
            "ExecutionFinished(Cancelled { statement: 0 })",
            "TabClosed"
        ]
    );
}

#[test]
fn fail_carries_a_position() {
    let mut core = opened();
    let events = execute(&mut core, 1, "fail");
    let position = |events: &[Event]| {
        events.iter().find_map(|event| match event {
            Event::ResultFinished { outcome, .. } => {
                outcome.error.as_ref().and_then(|error| error.position)
            }
            _ => None,
        })
    };
    assert_eq!(position(&events), Some(1));

    let events = execute(&mut core, 2, "fail here");
    assert_eq!(position(&events), Some(6));
}

#[test]
fn failed_statement_starts_with_empty_columns() {
    let mut core = opened();
    let events = execute(&mut core, 1, "fail");
    assert!(events.iter().any(|event| matches!(
        event,
        Event::ResultStarted { columns, .. } if columns.is_empty()
    )));
}

#[test]
fn execute_failures_use_the_documented_kinds() {
    let mut core = opened();
    let kind = |events: Vec<Event>| match events.into_iter().next() {
        Some(Event::RequestFailed { error, .. }) => error.kind,
        other => panic!("expected RequestFailed, got {other:?}"),
    };
    let unknown_tab = core.handle(Command::Execute {
        parameters: crate::Parameters::AsWritten,
        request: RequestId(1),
        tab: TabId(42),
        script: "select 1".into(),
        target: ExecuteTarget::All,
        confirmed: false,
    });
    assert_eq!(kind(unknown_tab), ErrorKind::UnknownTab);
    assert_eq!(kind(execute(&mut core, 2, " ; ")), ErrorKind::EmptyScript);
    execute(&mut core, 3, "sleep");
    assert_eq!(kind(execute(&mut core, 4, "select 1")), ErrorKind::TabBusy);
}

#[test]
fn execute_targets_pick_statements_with_script_offsets() {
    let script = "select 1; select 22; select 333";
    let mut core = opened();
    let spans = |events: &[Event]| {
        events.iter().find_map(|event| match event {
            Event::ExecutionStarted { statements, .. } => Some(statements.clone()),
            _ => None,
        })
    };

    let current = core.handle(Command::Execute {
        parameters: crate::Parameters::AsWritten,
        request: RequestId(1),
        tab: TAB,
        script: script.into(),
        target: ExecuteTarget::Current { cursor: 12 },
        confirmed: false,
    });
    let statements = spans(&current).unwrap();
    assert_eq!(statements.len(), 1);
    assert_eq!(&script[statements[0].start..statements[0].end], "select 22");

    let selection = core.handle(Command::Execute {
        parameters: crate::Parameters::AsWritten,
        request: RequestId(2),
        tab: TAB,
        script: script.into(),
        target: ExecuteTarget::Selection { start: 10, end: 31 },
        confirmed: false,
    });
    let statements = spans(&selection).unwrap();
    assert_eq!(statements.len(), 2);
    assert_eq!(
        &script[statements[1].start..statements[1].end],
        "select 333"
    );
}

#[test]
fn execute_connects_the_connection_first() {
    let mut core = opened();
    let events = execute(&mut core, 1, "select 1");
    let shapes = shapes(&events);
    assert_eq!(shapes[0], "ConnectionStateChanged(Connecting)");
    assert_eq!(shapes[1], "ConnectionStateChanged(Connected)");
    assert_eq!(shapes[2], "SessionStateChanged(Open)");
    let again = execute(&mut core, 2, "select 1");
    assert_eq!(shapes_first(&again), "ExecutionStarted(1)");
}

fn shapes_first(events: &[Event]) -> String {
    event_shape(&events[0])
}

#[test]
fn connection_crud_and_metadata() {
    let mut core = FakeCore::new();
    let initial = core.initial_events();
    assert!(matches!(
        &initial[0],
        Event::ConnectionsChanged { connections, .. } if connections.len() == 3
    ));

    let settings = match &initial[0] {
        Event::ConnectionsChanged { connections, .. } => connections[0].settings.clone(),
        _ => unreachable!(),
    };
    let saved = core.handle(Command::SaveConnection {
        request: RequestId(1),
        id: None,
        settings,
        password: PasswordUpdate::Forget,
        ssh_secret: PasswordUpdate::Keep,
        folder: None,
    });
    assert!(matches!(
        saved[1],
        Event::ConnectionSaved {
            id: ConnectionId(4),
            ..
        }
    ));

    let password_required = core.handle(Command::Connect {
        request: RequestId(2),
        id: ConnectionId(4),
        password: PasswordSource::Saved,
        ssh_secret: PasswordSource::Saved,
    });
    assert_eq!(
        shapes(&password_required),
        ["RequestFailed(PasswordRequired)"]
    );

    let refused = core.handle(Command::LoadChildren {
        request: RequestId(5),
        connection: ConnectionId(4),
        node: MetadataNode::Connection,
    });
    assert_eq!(shapes(&refused), ["RequestFailed(Connection)"]);

    connect(&mut core);
    let children = core.handle(Command::LoadChildren {
        request: RequestId(3),
        connection: POSTGRES,
        node: MetadataNode::Schema {
            schema: "public".into(),
        },
    });
    assert!(matches!(
        &children[0],
        Event::ChildrenLoaded { items, .. } if items.len() == 3
    ));

    let deleted = core.handle(Command::DeleteConnection {
        request: RequestId(4),
        id: ConnectionId(4),
    });
    assert_eq!(shapes(&deleted), ["ConnectionsChanged", "RequestCompleted"]);
}

const SQLITE: ConnectionId = ConnectionId(3);

#[test]
fn the_sqlite_connection_splits_scripts_with_the_sqlite_dialect() {
    // @NOTE: each script holds two statements for SQLite and more for the other dialects.
    let scripts = [
        "select 1 as [a;b]; select 2",
        "create trigger t after insert on notes begin select 1; select 2; end; select 3",
    ];
    for script in scripts {
        let mut core = FakeCore::new();
        core.handle(Command::OpenTab {
            tab: TAB,
            connection: SQLITE,
        });

        let events = execute(&mut core, 1, script);

        assert_eq!(
            execution_shapes(&events)[0],
            "ExecutionStarted(2)",
            "script: {script}"
        );
    }
}

#[test]
fn the_sqlite_connection_needs_no_password() {
    let mut core = FakeCore::new();
    let Event::ConnectionsChanged { connections, .. } = core.initial_events().remove(0) else {
        panic!("the first event is the connection list");
    };
    let sqlite = connections
        .into_iter()
        .find(|connection| connection.id == SQLITE)
        .unwrap();
    assert_eq!(sqlite.settings.kind(), DatabaseKind::Sqlite);
    assert!(!sqlite.password_saved);

    let tested = core.handle(Command::TestConnection {
        request: RequestId(1),
        id: Some(SQLITE),
        settings: sqlite.settings.clone(),
        password: PasswordSource::Saved,
        ssh_secret: PasswordSource::Saved,
    });
    assert_eq!(shapes(&tested), ["RequestCompleted"]);

    let connected = core.handle(Command::Connect {
        request: RequestId(2),
        id: SQLITE,
        password: PasswordSource::Saved,
        ssh_secret: PasswordSource::Saved,
    });
    assert_eq!(shapes(&connected).last().unwrap(), "RequestCompleted");

    let saved = core.handle(Command::SaveConnection {
        request: RequestId(3),
        id: Some(SQLITE),
        settings: sqlite.settings,
        password: PasswordUpdate::Save(SecretString::from("pw")),
        ssh_secret: PasswordUpdate::Keep,
        folder: None,
    });
    assert_eq!(shapes(&saved), ["RequestFailed(Configuration)"]);

    let invalid = core.handle(Command::SaveConnection {
        request: RequestId(4),
        id: None,
        settings: ConnectionSettings {
            name: "scratch".into(),
            endpoint: Endpoint::File(FileEndpoint {
                path: ":memory:".into(),
            }),
            environment: None,
            confirm_writes: false,
            transaction_mode: Default::default(),
            read_only: false,
        },
        password: PasswordUpdate::Keep,
        ssh_secret: PasswordUpdate::Keep,
        folder: None,
    });
    assert_eq!(shapes(&invalid), ["RequestFailed(Configuration)"]);
}

#[test]
fn the_sqlite_catalog_has_the_main_schema_only() {
    let mut core = FakeCore::new();
    core.handle(Command::Connect {
        request: RequestId(2),
        id: SQLITE,
        password: PasswordSource::None,
        ssh_secret: PasswordSource::Saved,
    });

    let children = core.handle(Command::LoadChildren {
        request: RequestId(1),
        connection: SQLITE,
        node: MetadataNode::Connection,
    });

    assert!(matches!(
        &children[0],
        Event::ChildrenLoaded { items, .. } if items.len() == 1 && items[0].name == "main"
    ));
}

fn block_on<F: Future>(future: F) -> F::Output {
    struct ThreadWaker(Thread);
    impl Wake for ThreadWaker {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        thread::park();
    }
}

#[test]
fn serve_answers_over_the_bridge_and_stops_when_the_ui_leaves() {
    let (ui_link, core_link) = bridge(COMMAND_CAPACITY, EVENT_CAPACITY);
    let server = thread::spawn(move || block_on(FakeCore::new().serve(core_link)));

    block_on(async {
        let first = ui_link.events.recv().await.unwrap();
        assert_eq!(event_shape(&first), "ConnectionsChanged");

        ui_link
            .commands
            .send(Command::OpenTab {
                tab: TAB,
                connection: POSTGRES,
            })
            .await
            .unwrap();
        let events = send_and_collect(
            &ui_link.commands,
            &ui_link.events,
            Command::Execute {
                parameters: crate::Parameters::AsWritten,
                request: RequestId(1),
                tab: TAB,
                script: "select 5; select 6".into(),
                target: ExecuteTarget::All,
                confirmed: false,
            },
            RequestId(1),
        )
        .await;
        check_one_terminal(&events, RequestId(1)).unwrap();
        check_execution_order(&events).unwrap();

        ui_link
            .commands
            .send(Command::Disconnect {
                request: RequestId(2),
                id: POSTGRES,
            })
            .await
            .unwrap();
        let events = collect_until_terminal(&ui_link.events, RequestId(2)).await;
        check_one_terminal(&events, RequestId(2)).unwrap();
    });

    drop(ui_link);
    server.join().unwrap();
}

fn export(core: &mut FakeCore, request: u64, sql: &str) -> Vec<Event> {
    core.handle(Command::Export {
        parameters: crate::Parameters::AsWritten,
        request: RequestId(request),
        connection: POSTGRES,
        tab: None,
        sql: sql.to_string(),
        path: "never-written.csv".into(),
        format: ExportFormat::Csv(CsvOptions::default()),
        confirmed: false,
    })
}

fn connect(core: &mut FakeCore) {
    core.handle(Command::Connect {
        request: RequestId(1),
        id: POSTGRES,
        password: PasswordSource::Typed(SecretString::from("secret".to_string())),
        ssh_secret: PasswordSource::Saved,
    });
}

#[test]
fn an_export_needs_an_open_connection_and_ends_once() {
    let mut core = FakeCore::new();
    let refused = export(&mut core, 2, "select 3");
    assert_eq!(shapes(&refused), ["RequestFailed(Connection)"]);

    connect(&mut core);
    let finished = export(&mut core, 3, "select 3");
    check_one_terminal(&finished, RequestId(3)).unwrap();
    assert!(matches!(
        finished.last(),
        Some(Event::ExportFinished {
            status: ExportStatus::Completed,
            rows_written: 3,
            ..
        })
    ));
}

#[test]
fn a_running_export_ends_cancelled_on_cancel_and_on_disconnect() {
    let mut core = FakeCore::new();
    connect(&mut core);

    assert!(export(&mut core, 2, "sleep").is_empty());
    let cancelled = core.handle(Command::CancelExport {
        request: RequestId(2),
    });
    check_one_terminal(&cancelled, RequestId(2)).unwrap();
    assert!(
        core.handle(Command::CancelExport {
            request: RequestId(2),
        })
        .is_empty()
    );

    assert!(export(&mut core, 3, "sleep").is_empty());
    let disconnected = core.handle(Command::Disconnect {
        request: RequestId(4),
        id: POSTGRES,
    });
    let export_terminals = disconnected
        .iter()
        .filter(|event| is_terminal(event, RequestId(3)))
        .count();
    assert_eq!(export_terminals, 1);
    check_one_terminal(&disconnected, RequestId(4)).unwrap();
}

#[test]
fn creating_a_database_file_succeeds_once_and_never_overwrites() {
    let mut core = FakeCore::new();
    let mut create = |request: u64, path: &str| {
        let events = core.handle(Command::CreateDatabaseFile {
            request: RequestId(request),
            path: path.into(),
        });
        match events.as_slice() {
            [Event::RequestCompleted { .. }] => None,
            [Event::RequestFailed { error, .. }] => Some(error.kind.clone()),
            other => panic!("expected one terminal event: {other:?}"),
        }
    };
    // @NOTE: a leading double slash is absolute on Windows too (a UNC path).
    assert_eq!(create(1, "//nas/data/new.sqlite"), None);
    assert_eq!(create(2, "//nas/data/new.sqlite"), Some(ErrorKind::Storage));
    assert_eq!(
        create(3, "//dbased-fake/data/local.sqlite"),
        Some(ErrorKind::Storage)
    );
    assert_eq!(create(4, "relative.sqlite"), Some(ErrorKind::Configuration));
}

fn invalidations(events: &[Event]) -> usize {
    events
        .iter()
        .filter(|event| matches!(event, Event::MetadataInvalidated { .. }))
        .count()
}

fn tables_of(core: &mut FakeCore, request: u64, schema: &str) -> Vec<String> {
    let events = core.handle(Command::LoadChildren {
        request: RequestId(request),
        connection: POSTGRES,
        node: MetadataNode::Schema {
            schema: schema.to_string(),
        },
    });
    let Some(Event::ChildrenLoaded { items, .. }) = events.last() else {
        panic!("expected children: {events:?}");
    };
    items.iter().map(|item| item.name.clone()).collect()
}

#[test]
fn ddl_scripts_invalidate_once_before_the_execution_finishes() {
    let mut core = opened();
    let events = execute(
        &mut core,
        1,
        "create table fresh (a int); drop table orders",
    );
    assert_eq!(invalidations(&events), 1);
    assert!(matches!(
        events.last(),
        Some(Event::ExecutionFinished { .. })
    ));
    assert!(matches!(
        events[events.len() - 2],
        Event::MetadataInvalidated { .. }
    ));
}

#[test]
fn reads_and_fake_cues_do_not_invalidate() {
    let mut core = opened();
    assert_eq!(invalidations(&execute(&mut core, 1, "select 3")), 0);
    assert_eq!(invalidations(&execute(&mut core, 2, "fail now")), 0);
}

#[test]
fn a_created_table_shows_in_the_catalog_and_a_dropped_one_leaves_it() {
    let mut core = opened();
    execute(&mut core, 1, "create table fresh (a int)");
    execute(&mut core, 2, "drop table public.orders");
    let tables = tables_of(&mut core, 3, "public");
    assert!(tables.contains(&"fresh".to_string()), "{tables:?}");
    assert!(!tables.contains(&"orders".to_string()), "{tables:?}");
}

#[test]
fn a_sleeping_script_reports_its_change_when_cancelled() {
    let mut core = opened();
    let started = execute(&mut core, 1, "create table fresh (a int); sleep");
    assert_eq!(invalidations(&started), 0);
    let ended = core.handle(Command::Cancel {
        tab: TAB,
        request: RequestId(1),
    });
    assert_eq!(invalidations(&ended), 1);
    assert!(matches!(
        ended.last(),
        Some(Event::ExecutionFinished { .. })
    ));
}

#[test]
fn require_against_the_no_tls_host_fails_with_tls_unsupported() {
    let mut core = opened();
    let server = |tls| ServerEndpoint {
        kind: ServerKind::Postgres,
        host: NO_TLS_HOST.into(),
        port: 5432,
        user: "u".into(),
        database: "d".into(),
        tls,
        ca_file: None,
        ssh: None,
    };
    let test = |core: &mut FakeCore, request: u64, tls| {
        core.handle(Command::TestConnection {
            request: RequestId(request),
            id: None,
            settings: ConnectionSettings {
                name: "n".into(),
                endpoint: Endpoint::Server(server(tls)),
                environment: None,
                confirm_writes: false,
                transaction_mode: Default::default(),
                read_only: false,
            },
            password: PasswordSource::Typed(SecretString::from("pw")),
            ssh_secret: PasswordSource::Saved,
        })
    };

    let refused = test(&mut core, 1, TlsMode::Require);
    assert!(matches!(
        refused.as_slice(),
        [Event::RequestFailed { error, .. }] if error.kind == ErrorKind::TlsUnsupported
    ));
    let accepted = test(&mut core, 2, TlsMode::Disable);
    assert!(matches!(
        accepted.as_slice(),
        [Event::RequestCompleted { .. }]
    ));
}

#[test]
fn transaction_statements_change_the_session_state_and_disconnecting_ends_it() {
    let mut core = opened();
    let states = |events: &[Event]| -> Vec<SessionState> {
        events
            .iter()
            .filter_map(|event| match event {
                Event::SessionStateChanged { state, .. } => Some(*state),
                _ => None,
            })
            .collect()
    };
    let begun = execute(&mut core, 1, "begin; select 1");
    assert_eq!(
        states(&begun),
        [SessionState::Open, SessionState::InTransaction]
    );
    assert_eq!(
        states(&execute(&mut core, 2, "rollback to savepoint s")),
        []
    );
    assert_eq!(
        states(&execute(&mut core, 3, "commit")),
        [SessionState::Open]
    );
    assert_eq!(
        states(&execute(&mut core, 4, "START TRANSACTION")),
        [SessionState::InTransaction]
    );
    let disconnected = core.handle(Command::Disconnect {
        request: RequestId(5),
        id: ConnectionId(1),
    });
    assert_eq!(states(&disconnected), [SessionState::NotOpen]);
}

#[test]
fn a_blank_line_separates_statements_for_every_target() {
    let script = "begin\n\nselect 2";
    let targets = [
        (ExecuteTarget::All, 2),
        (ExecuteTarget::Current { cursor: 6 }, 1),
        (
            ExecuteTarget::Selection {
                start: 0,
                end: script.len(),
            },
            2,
        ),
    ];
    for (target, expected) in targets {
        let statements = resolve_statements(script, target, DatabaseKind::Postgres);
        assert_eq!(statements.len(), expected, "{target:?}");
    }
    let current = resolve_statements(
        script,
        ExecuteTarget::Current { cursor: 6 },
        DatabaseKind::Postgres,
    );
    assert_eq!(current[0].text, "begin");
}

#[test]
fn a_third_word_sets_the_width_of_a_select() {
    let columns = rows::select_columns(rows::column_count("select 5 40"));
    assert_eq!(columns.len(), 40);
    assert_eq!(columns[13].name, "id_1");
    assert_eq!(rows::select_row(2, 40).len(), 40);
}

fn export_as(core: &mut FakeCore, request: u64, format: ExportFormat) -> Vec<Event> {
    core.handle(Command::Export {
        parameters: crate::Parameters::AsWritten,
        request: RequestId(request),
        connection: POSTGRES,
        tab: None,
        sql: "select 3".to_string(),
        path: "never-written".into(),
        format,
        confirmed: false,
    })
}

#[test]
fn a_format_that_cannot_be_written_is_refused() {
    let mut core = FakeCore::new();
    connect(&mut core);
    let too_wide = ExportFormat::Excel {
        header: true,
        columns: Some(crate::EXCEL_MAX_COLUMNS + 1),
    };
    let refused = export_as(&mut core, 2, too_wide);
    assert_eq!(shapes(&refused), ["RequestFailed(Unsupported)"]);
    for table in ["", "  ", "public.", ".users"] {
        let format = ExportFormat::SqlInsert {
            table: table.to_string(),
        };
        let refused = export_as(&mut core, 3, format);
        assert_eq!(
            shapes(&refused),
            ["RequestFailed(Configuration)"],
            "{table}"
        );
    }
    let insert = ExportFormat::SqlInsert {
        table: "public.users".to_string(),
    };
    let finished = export_as(&mut core, 4, insert);
    check_one_terminal(&finished, RequestId(4)).unwrap();
}

#[test]
fn the_source_table_of_an_unknown_result_is_refused() {
    let mut core = FakeCore::new();
    let events = core.handle(Command::LoadSourceTable {
        request: RequestId(1),
        result: crate::ResultId {
            request: RequestId(99),
            statement: 0,
        },
    });
    assert_eq!(shapes(&events), ["RequestFailed(UnknownResult)"]);
}
