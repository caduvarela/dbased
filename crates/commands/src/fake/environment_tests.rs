#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use super::{FakeCore, contract::is_terminal};
use crate::{
    BrowseId, ChangeSet, Command, ConnectionId, CsvOptions, Environment, EnvironmentColor,
    ErrorKind, Event, ExecuteTarget, ExportFormat, KeyMode, PasswordSource, PasswordUpdate,
    RequestId, TabId, TableName,
};

const PRODUCTION: ConnectionId = ConnectionId(1);
const STAGING: ConnectionId = ConnectionId(2);
const TAB: TabId = TabId(1);
const REQUEST: RequestId = RequestId(9);

fn opened(connection: ConnectionId) -> FakeCore {
    let mut core = FakeCore::with_production();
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

fn run(core: &mut FakeCore, script: &str, confirmed: bool) -> Vec<Event> {
    core.handle(Command::Execute {
        parameters: crate::Parameters::AsWritten,
        request: REQUEST,
        tab: TAB,
        script: script.to_owned(),
        target: ExecuteTarget::All,
        confirmed,
    })
}

fn refused(events: &[Event]) -> bool {
    matches!(
        events,
        [Event::RequestFailed { error, .. }] if error.kind == ErrorKind::WriteNotConfirmed
    )
}

#[test]
fn one_possible_write_refuses_the_whole_run_until_confirmed() {
    let mut core = opened(PRODUCTION);
    let script = "select 1; delete from t";

    assert!(refused(&run(&mut core, script, false)));
    let events = run(&mut core, script, true);

    assert!(events.iter().any(|event| is_terminal(event, REQUEST)));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::ExecutionStarted { .. }))
    );
}

#[test]
fn reads_and_transaction_control_run_unasked() {
    let mut core = opened(PRODUCTION);

    assert!(!refused(&run(&mut core, "begin; select 1; commit", false)));
}

#[test]
fn a_connection_that_does_not_ask_takes_any_statement() {
    let mut core = opened(STAGING);

    assert!(!refused(&run(&mut core, "delete from t", false)));
}

#[test]
fn an_export_of_a_possible_write_needs_the_confirmation() {
    let mut core = opened(PRODUCTION);
    let export = |confirmed| Command::Export {
        parameters: crate::Parameters::AsWritten,
        request: REQUEST,
        connection: PRODUCTION,
        tab: None,
        sql: "delete from t returning *".to_owned(),
        path: PathBuf::from("out.csv"),
        format: ExportFormat::Csv(CsvOptions::default()),
        confirmed,
    };

    assert!(refused(&core.handle(export(false))));
    assert!(!refused(&core.handle(export(true))));
}

#[test]
fn an_apply_needs_the_confirmation() {
    let mut core = opened(PRODUCTION);
    let browse = BrowseId(1);
    core.handle(Command::OpenBrowse {
        request: RequestId(2),
        browse,
        connection: PRODUCTION,
        table: TableName {
            schema: "public".to_owned(),
            name: "users".to_owned(),
        },
        filter: None,
    });
    let apply = |confirmed| Command::ApplyChanges {
        request: REQUEST,
        browse,
        changes: ChangeSet {
            key: KeyMode::Identity,
            changes: Vec::new(),
        },
        confirmed,
    };

    assert!(refused(&core.handle(apply(false))));
    assert!(!refused(&core.handle(apply(true))));
}

fn save(core: &mut FakeCore, environment: Environment) -> Vec<Event> {
    let mut settings = core.connections[2].settings.clone();
    settings.environment = Some(environment);
    core.handle(Command::SaveConnection {
        request: REQUEST,
        id: Some(ConnectionId(3)),
        settings,
        password: PasswordUpdate::Keep,
        ssh_secret: PasswordUpdate::Keep,
        folder: None,
    })
}

fn custom(name: &str) -> Environment {
    Environment::Custom {
        name: name.to_owned(),
        color: EnvironmentColor::Purple,
    }
}

#[test]
fn a_custom_name_is_trimmed_and_limited() {
    let mut core = FakeCore::new();

    for name in ["  ", "a name much too long to fit"] {
        let events = save(&mut core, custom(name));
        assert!(matches!(
            events.as_slice(),
            [Event::RequestFailed { error, .. }] if error.kind == ErrorKind::Configuration
        ));
    }
    save(&mut core, custom(" QA "));

    assert_eq!(core.connections[2].settings.environment, Some(custom("QA")));
}
