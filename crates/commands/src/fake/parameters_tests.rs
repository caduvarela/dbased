use secrecy::SecretString;

use super::FakeCore;
use super::contract::check_one_terminal;
use crate::{
    Command, ConnectionId, CountTarget, ErrorKind, Event, ExecuteTarget, ExportFormat,
    HistoryEntry, HistoryOutcome, HistoryQuery, Parameter, ParameterKind, ParameterRefusal,
    ParameterText, ParameterValue, Parameters, RequestId, SavedValue, TabId,
};

const TAB: TabId = TabId(1);
const REQUEST: RequestId = RequestId(9);

fn core_with_tab(mut core: FakeCore, connection: u64) -> FakeCore {
    core.handle(Command::OpenTab {
        tab: TAB,
        connection: ConnectionId(connection),
    });
    core
}

fn text(text: &str) -> ParameterText {
    ParameterText {
        text: SecretString::from(text),
        kind: ParameterKind::Automatic,
    }
}

fn one(name: &str, value: &str) -> Parameter {
    Parameter {
        name: name.to_owned(),
        value: ParameterValue::One(text(value)),
        secret: false,
    }
}

fn many(name: &str, values: &[&str]) -> Parameter {
    Parameter {
        value: ParameterValue::Many(values.iter().map(|value| text(value)).collect()),
        ..one(name, "")
    }
}

fn execute(core: &mut FakeCore, script: &str, parameters: Parameters) -> Vec<Event> {
    core.handle(Command::Execute {
        request: REQUEST,
        tab: TAB,
        script: script.to_owned(),
        target: ExecuteTarget::All,
        confirmed: true,
        parameters,
    })
}

fn refused(events: &[Event]) -> ErrorKind {
    match events {
        [Event::RequestFailed { error, .. }] => error.kind.clone(),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn started(events: &[Event]) -> bool {
    events
        .iter()
        .any(|event| matches!(event, Event::ExecutionStarted { .. }))
}

fn entries(core: &mut FakeCore) -> Vec<HistoryEntry> {
    let events = core.handle(Command::SearchHistory {
        request: REQUEST,
        query: HistoryQuery::default(),
    });
    check_one_terminal(&events, REQUEST).unwrap();
    match events.into_iter().next() {
        Some(Event::HistoryLoaded { page, .. }) => page.entries,
        other => panic!("expected a page, got {other:?}"),
    }
}

#[test]
fn a_marker_without_a_value_runs_nothing() {
    let mut core = core_with_tab(FakeCore::new(), 1);
    let script = "select 1; select :b, :a; select :b";

    let events = execute(&mut core, script, Parameters::Values(Vec::new()));

    let names = vec![":b".to_owned(), ":a".to_owned()];
    assert_eq!(refused(&events), ErrorKind::ParametersMissing { names });
    assert!(entries(&mut core).is_empty());
}

#[test]
fn a_run_as_written_or_with_every_value_runs() {
    let script = "select 3 where id = :id";
    for parameters in [
        Parameters::AsWritten,
        Parameters::Values(vec![one(":id", "1"), one(":unused", "2")]),
    ] {
        let mut core = core_with_tab(FakeCore::new(), 1);

        assert!(started(&execute(&mut core, script, parameters)));
    }
}

#[test]
fn statements_and_values_that_cannot_be_sent_are_refused() {
    let invalid = |name: &str| ErrorKind::ParameterInvalid {
        name: name.to_owned(),
    };
    let cases = [
        (
            "select 1; set search_path = :a",
            vec![one(":a", "x")],
            ErrorKind::ParametersNotAllowed {
                statement: 1,
                reason: ParameterRefusal::Statement,
            },
        ),
        ("select $1, :a", vec![one(":a", "x")], invalid("$1")),
        (
            "select 1 where a in (:a)",
            vec![many(":a", &[])],
            invalid(":a"),
        ),
        ("select :a", vec![many(":a", &["1", "2"])], invalid(":a")),
        ("select :a", vec![one(":a", "x\0y")], invalid(":a")),
    ];
    for (script, values, expected) in cases {
        let mut core = core_with_tab(FakeCore::new(), 1);

        let events = execute(&mut core, script, Parameters::Values(values));

        assert_eq!(refused(&events), expected, "{script}");
    }
}

#[test]
fn writes_ask_before_values_are_missed() {
    let mut core = core_with_tab(FakeCore::with_production(), 1);

    let events = core.handle(Command::Execute {
        request: REQUEST,
        tab: TAB,
        script: "delete from t where id = :id".to_owned(),
        target: ExecuteTarget::All,
        confirmed: false,
        parameters: Parameters::Values(Vec::new()),
    });

    assert_eq!(refused(&events), ErrorKind::WriteNotConfirmed);
}

#[test]
fn exports_and_counts_need_the_values_too() {
    let mut core = core_with_tab(FakeCore::new(), 1);
    execute(&mut core, "select 1", Parameters::AsWritten);
    let sql = "select 5 where id = :id";
    let export = |core: &mut FakeCore, parameters| {
        core.handle(Command::Export {
            request: REQUEST,
            connection: ConnectionId(1),
            tab: Some(TAB),
            sql: sql.to_owned(),
            path: "out.csv".into(),
            format: ExportFormat::Json,
            confirmed: true,
            parameters,
        })
    };
    let count = |core: &mut FakeCore, parameters| {
        core.handle(Command::CountRows {
            request: REQUEST,
            target: CountTarget::Statement {
                connection: ConnectionId(1),
                tab: None,
                sql: sql.to_owned(),
                parameters,
            },
        })
    };
    let missing = ErrorKind::ParametersMissing {
        names: vec![":id".to_owned()],
    };

    let events = export(&mut core, Parameters::Values(Vec::new()));
    assert_eq!(refused(&events), missing);
    let events = count(&mut core, Parameters::Values(Vec::new()));
    assert_eq!(refused(&events), missing);

    let values = Parameters::Values(vec![one(":id", "1")]);
    let events = export(&mut core, values.clone());
    assert!(matches!(events.last(), Some(Event::ExportFinished { .. })));
    let events = count(&mut core, values);
    assert!(matches!(events.as_slice(), [Event::RowsCounted { .. }]));
}

#[test]
fn the_history_keeps_the_values_of_the_last_run_but_not_secret_ones() {
    let mut core = core_with_tab(FakeCore::new(), 1);
    let script = "select 1 where a = :a and b = :password";
    let secret = Parameter {
        secret: true,
        ..one(":password", "hunter2")
    };
    for value in ["first", "second"] {
        let values = vec![one(":a", value), secret.clone(), one(":other", "x")];
        execute(&mut core, script, Parameters::Values(values));
    }

    let entries = entries(&mut core);

    let [entry] = entries.as_slice() else {
        panic!("expected one entry, got {entries:?}");
    };
    let names: Vec<&str> = entry
        .parameters
        .iter()
        .map(|parameter| parameter.name.as_str())
        .collect();
    assert_eq!(names, [":a", ":password"]);
    assert!(matches!(
        &entry.parameters[0].value,
        Some(SavedValue::One(value)) if value.text == "second"
    ));
    assert_eq!(entry.parameters[1].value, None);
    assert!(!format!("{entry:?}").contains("hunter2"));
}

#[test]
fn a_message_quoting_a_secret_is_not_kept() {
    let script = "fail where a = :password";
    for (value, kept) in [("syntax error", ""), ("hunter2", "syntax error")] {
        let mut core = core_with_tab(FakeCore::new(), 1);
        let secret = Parameter {
            secret: true,
            ..one(":password", value)
        };

        execute(&mut core, script, Parameters::Values(vec![secret]));

        let entries = entries(&mut core);
        assert!(
            matches!(&entries[0].outcome, HistoryOutcome::Failed { message, .. } if message == kept),
            "{entries:?}"
        );
    }
}

#[test]
fn the_sample_history_has_every_kind_of_value() {
    let mut core = FakeCore::with_parameter_history();

    let entries = entries(&mut core);

    let entry = &entries[0];
    assert_eq!(entry.parameters.len(), 4);
    assert!(entry.parameters.iter().any(|value| value.value.is_none()));
}
