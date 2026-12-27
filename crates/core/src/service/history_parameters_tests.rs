//! From a run's values to the history file: what is secret never gets there.

use std::fs;
use std::path::Path;

use dbased_commands::{
    ConnectionId, ConnectionSettings, Endpoint, ExecuteTarget, ExecutionStatus, FileEndpoint,
    HistoryOutcome, Parameter, ParameterKind, ParameterText, ParameterValue, Parameters,
    StatementSpan,
};
use dbased_sql::Dialect;
use secrecy::SecretString;
use tempfile::TempDir;

use super::history_task::{RunContext, RunTrace};
use crate::history::{HistoryStore, NewRun};

const SECRET: &str = "hunter2-and-a-rather-long-tail";

fn parameter(name: &str, value: &str, secret: bool) -> Parameter {
    Parameter {
        name: name.to_owned(),
        value: ParameterValue::One(ParameterText {
            text: SecretString::from(value),
            kind: ParameterKind::Automatic,
        }),
        secret,
    }
}

/// The entry of a run that failed with `message`.
fn failed_run(script: &str, message: &str) -> NewRun {
    let file = FileEndpoint {
        path: "shop.sqlite".into(),
        read_only: false,
    };
    let settings = ConnectionSettings::new("shop", Endpoint::File(file));
    let span = StatementSpan {
        index: 0,
        start: 0,
        end: script.len(),
    };
    let values = Parameters::Values(vec![
        parameter(":id", "forty-two", false),
        parameter(":api_token", SECRET, true),
        parameter(":unused", "not-in-the-text", false),
    ]);
    let context = RunContext::new(
        ConnectionId(1),
        &settings,
        script,
        ExecuteTarget::All,
        &[span],
    )
    .with_parameters(&values, script, Dialect::Sqlite);
    let mut trace = RunTrace::start(None);
    trace.sent = true;
    trace.message = message.to_owned();
    let status = ExecutionStatus::StoppedOnError { statement: 0 };
    trace
        .finish(&context, script, Dialect::Sqlite, 1, &status)
        .unwrap()
}

fn holds(directory: &Path, wanted: &str) -> bool {
    fs::read_dir(directory).unwrap().any(|entry| {
        let bytes = fs::read(entry.unwrap().path()).unwrap();
        bytes
            .windows(wanted.len())
            .any(|window| window == wanted.as_bytes())
    })
}

#[tokio::test]
async fn a_secret_value_reaches_no_byte_of_the_history() {
    let directory = TempDir::new().unwrap();
    let history = directory.path().join("history");
    let mut store = HistoryStore::new(Some(history.clone()));
    let script = "select * from t where id = :id and token = :api_token";
    // @NOTE: as a server quotes a value, the second time cut.
    let quoting = format!("invalid value \"{SECRET}\"");
    let cut = format!("duplicate entry '{}'", &SECRET[..20]);

    for message in [quoting, cut] {
        store
            .record(vec![failed_run(script, &message)])
            .await
            .unwrap();
        let entries = store.search(&Default::default()).await.unwrap().entries;
        assert!(
            matches!(&entries[0].outcome, HistoryOutcome::Failed { message, .. } if message.is_empty()),
            "{entries:?}"
        );
    }

    // @NOTE: while open, the write-ahead log holds the writes too.
    assert!(holds(&history, "forty-two"));
    assert!(!holds(&history, "hunter2"));
    store.close().await;
    assert!(holds(&history, "forty-two"));
    assert!(holds(&history, ":api_token"));
    assert!(!holds(&history, "hunter2"));
    assert!(!holds(&history, "not-in-the-text"));
}

#[tokio::test]
async fn a_message_that_quotes_no_secret_is_kept() {
    let run = failed_run("select :id, :api_token", "no such column: forty-two");

    assert!(
        matches!(&run.outcome, HistoryOutcome::Failed { message, .. } if message.ends_with("forty-two")),
    );
}
