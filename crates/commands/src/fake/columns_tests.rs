use super::FakeCore;
use super::contract::{check_one_terminal, event_shape};
use crate::{
    Command, ConnectionId, ErrorKind, Event, ExecuteTarget, PasswordSource, RequestId, TabId,
    TableColumns, TableName,
};

const POSTGRES: ConnectionId = ConnectionId(1);
const MYSQL: ConnectionId = ConnectionId(2);
const SQLITE: ConnectionId = ConnectionId(3);
const TAB: TabId = TabId(1);

fn connected(mut core: FakeCore, connection: ConnectionId) -> FakeCore {
    core.handle(Command::Connect {
        request: RequestId(1),
        id: connection,
        password: PasswordSource::Saved,
        ssh_secret: PasswordSource::Saved,
    });
    core.handle(Command::OpenTab {
        tab: TAB,
        connection,
    });
    core
}

fn table(schema: &str, name: &str) -> TableName {
    TableName {
        schema: schema.to_owned(),
        name: name.to_owned(),
    }
}

/// The only event of one `LoadColumns`.
fn load(core: &mut FakeCore, connection: ConnectionId, tables: &[TableName]) -> Event {
    let request = RequestId(2);
    let mut events = core.handle(Command::LoadColumns {
        request,
        connection,
        tables: tables.to_vec(),
    });
    check_one_terminal(&events, request).unwrap();
    assert_eq!(events.len(), 1, "{events:?}");
    events.remove(0)
}

fn columns(core: &mut FakeCore, connection: ConnectionId, tables: &[TableName]) -> Vec<String> {
    let Event::ColumnsLoaded { tables, .. } = load(core, connection, tables) else {
        panic!("expected ColumnsLoaded");
    };
    tables.iter().map(described).collect()
}

fn described(table: &TableColumns) -> String {
    let columns: Vec<&str> = table
        .columns
        .iter()
        .map(|column| column.name.as_str())
        .collect();
    format!(
        "{}.{}({})",
        table.table.schema,
        table.table.name,
        columns.join(",")
    )
}

fn failure(event: Event) -> ErrorKind {
    match event {
        Event::RequestFailed { error, .. } => error.kind,
        other => panic!("expected RequestFailed, got {other:?}"),
    }
}

fn run(core: &mut FakeCore, script: &str) -> Vec<String> {
    let events = core.handle(Command::Execute {
        parameters: crate::Parameters::AsWritten,
        request: RequestId(3),
        tab: TAB,
        script: script.to_owned(),
        target: ExecuteTarget::All,
        confirmed: false,
    });
    events.iter().map(event_shape).collect()
}

/// The path events of a script, which must all come before its end.
fn paths(core: &mut FakeCore, script: &str) -> Vec<String> {
    let shapes = run(core, script);
    let finished = shapes
        .iter()
        .position(|shape| shape.starts_with("ExecutionFinished"));
    let paths: Vec<String> = shapes
        .iter()
        .enumerate()
        .filter(|(_, shape)| shape.starts_with("SearchPathChanged"))
        .map(|(position, shape)| {
            assert!(Some(position) < finished, "{shapes:?}");
            shape.clone()
        })
        .collect();
    paths
}

#[test]
fn a_missing_table_is_left_out() {
    let mut core = connected(FakeCore::new(), POSTGRES);

    let found = columns(
        &mut core,
        POSTGRES,
        &[
            table("public", "users"),
            table("public", "nope"),
            table("sales", "invoices"),
        ],
    );

    assert_eq!(
        found,
        [
            "public.users(id,email,nickname)",
            "sales.invoices(id,paid_at)"
        ]
    );
    assert!(columns(&mut core, POSTGRES, &[]).is_empty());
}

#[test]
fn created_and_dropped_tables_are_followed() {
    let mut core = connected(FakeCore::new(), POSTGRES);
    run(&mut core, "create table audit (id int); drop table users");

    let found = columns(
        &mut core,
        POSTGRES,
        &[table("public", "users"), table("public", "audit")],
    );

    assert_eq!(found, ["public.audit(id)"]);
}

#[test]
fn generated_tables_have_ten_columns() {
    let mut core = connected(FakeCore::with_generated_tables(2), POSTGRES);

    let found = columns(
        &mut core,
        POSTGRES,
        &[table("generated", "table_1"), table("generated", "table_2")],
    );

    assert_eq!(found.len(), 1);
    assert_eq!(found[0].split(',').count(), 10);
}

#[test]
fn closed_unknown_and_failing_connections_fail() {
    let users = [table("public", "users")];
    let mut closed = FakeCore::new();
    assert_eq!(
        failure(load(&mut closed, POSTGRES, &users)),
        ErrorKind::Connection
    );
    assert_eq!(
        failure(load(&mut closed, ConnectionId(99), &users)),
        ErrorKind::UnknownConnection
    );

    let mut failing = connected(FakeCore::with_failing_columns(POSTGRES), POSTGRES);
    assert_eq!(
        failure(load(&mut failing, POSTGRES, &users)),
        ErrorKind::Database
    );
}

#[test]
fn a_set_search_path_is_reported_before_the_end() {
    let mut core = connected(FakeCore::new(), POSTGRES);

    assert_eq!(
        paths(&mut core, "set search_path to sales, public; select 1"),
        ["SearchPathChanged(sales,public)"]
    );
    assert_eq!(
        paths(&mut core, "SET search_path = default"),
        ["SearchPathChanged(public)"]
    );
    assert!(paths(&mut core, "select 1").is_empty());
}

#[test]
fn a_rollback_takes_the_path_back() {
    let mut core = connected(FakeCore::new(), POSTGRES);

    paths(&mut core, "begin; set search_path to sales");

    assert_eq!(paths(&mut core, "rollback"), ["SearchPathChanged(public)"]);
}

#[test]
fn use_changes_the_path_on_mysql_and_nothing_does_on_sqlite() {
    let mut mysql = connected(FakeCore::new(), MYSQL);
    assert_eq!(paths(&mut mysql, "use sales"), ["SearchPathChanged(sales)"]);

    let mut sqlite = connected(FakeCore::new(), SQLITE);
    assert!(paths(&mut sqlite, "use sales; set search_path to a").is_empty());
}

#[test]
fn a_cancelled_script_still_reports_its_path() {
    let mut core = connected(FakeCore::new(), POSTGRES);
    run(&mut core, "set search_path to sales; sleep");

    let events = core.handle(Command::Cancel {
        tab: TAB,
        request: RequestId(3),
    });
    let shapes: Vec<String> = events.iter().map(event_shape).collect();

    assert_eq!(shapes[shapes.len() - 2], "SearchPathChanged(sales)");
}

#[test]
fn the_names_carry_the_default_path() {
    for (connection, expected) in [(POSTGRES, "public"), (SQLITE, "main")] {
        let mut core = connected(FakeCore::new(), connection);

        let events = core.handle(Command::LoadObjectNames {
            request: RequestId(2),
            connection,
        });

        let Some(Event::ObjectNamesLoaded { names, .. }) = events.last() else {
            panic!("expected ObjectNamesLoaded");
        };
        assert_eq!(names.search_path, [expected]);
    }
}
