//! Running a statement with values straight against a session.

use std::time::Duration;

use dbased_commands::{ColumnMeta, Parameter, ParameterKind, ParameterText, ParameterValue, Value};
use dbased_core::{
    Portion, Resume, RowSink, RowSinkMessage, Session, StatementOutcome, StatementStatus, UserSql,
};
use dbased_sql::Dialect;
use secrecy::SecretString;
use tokio_util::sync::CancellationToken;

fn parameter(name: &str, value: ParameterValue) -> Parameter {
    Parameter {
        name: name.to_owned(),
        value,
        secret: false,
    }
}

fn text(value: &str, kind: ParameterKind) -> ParameterText {
    ParameterText {
        text: SecretString::from(value),
        kind,
    }
}

pub fn one(name: &str, value: &str) -> Parameter {
    of_kind(name, value, ParameterKind::Automatic)
}

pub fn of_kind(name: &str, value: &str, kind: ParameterKind) -> Parameter {
    parameter(name, ParameterValue::One(text(value, kind)))
}

pub fn null(name: &str) -> Parameter {
    parameter(name, ParameterValue::Null)
}

pub fn list<T: ToString>(name: &str, values: impl IntoIterator<Item = T>) -> Parameter {
    let automatic = |value: T| text(&value.to_string(), ParameterKind::Automatic);
    parameter(
        name,
        ParameterValue::Many(values.into_iter().map(automatic).collect()),
    )
}

#[derive(Debug)]
pub struct Ran {
    pub columns: Vec<ColumnMeta>,
    pub rows: Vec<Vec<Value>>,
    pub outcome: StatementOutcome,
    /// How often it stopped at a portion.
    pub pauses: u32,
}

impl Ran {
    pub fn message(&self) -> &str {
        &self
            .outcome
            .server_error
            .as_ref()
            .expect("an error")
            .message
    }
}

/// Runs to the end, reading `portion` rows at a time when there is one.
pub async fn run_sql(
    session: &mut Box<dyn Session>,
    sql: UserSql,
    token: CancellationToken,
    portion: Option<u64>,
) -> Ran {
    let (sink, mut receiver, resume) = match portion {
        Some(rows) => {
            let portion = Portion {
                rows,
                keep_open: true,
                pause: Duration::from_secs(60),
            };
            let (sink, receiver, resume) = RowSink::portioned(64, portion);
            (sink, receiver, Some((rows, resume)))
        }
        None => {
            let (sink, receiver) = RowSink::channel(64);
            (sink, receiver, None)
        }
    };
    let collect = async {
        let (mut columns, mut rows, mut pauses) = (Vec::new(), Vec::new(), 0);
        while let Some(message) = receiver.recv().await {
            match message {
                RowSinkMessage::Columns(found) => columns = found,
                RowSinkMessage::Row(values) => rows.push(values),
                RowSinkMessage::Origins(_) | RowSinkMessage::Outcome(_) => {}
                RowSinkMessage::Paused => {
                    let (wanted, resume) = resume.as_ref().expect("a portion was asked for");
                    pauses += 1;
                    let token = token.clone();
                    let more = Resume::More {
                        rows: *wanted,
                        token,
                    };
                    resume.send(more).expect("the statement waits");
                }
            }
        }
        (columns, rows, pauses)
    };
    let (executed, (columns, rows, pauses)) =
        tokio::join!(session.execute(sql, sink, token.clone()), collect);
    Ran {
        columns,
        rows,
        outcome: executed.expect("the session holds"),
        pauses,
    }
}

pub async fn run_values(
    session: &mut Box<dyn Session>,
    dialect: Dialect,
    statement: &str,
    values: &[Parameter],
) -> Ran {
    let sql = UserSql::with_parameters(statement, dialect, values).expect("values can be sent");
    run_sql(session, sql, CancellationToken::new(), None).await
}

/// Runs a statement with values that must succeed.
pub async fn done(
    session: &mut Box<dyn Session>,
    dialect: Dialect,
    statement: &str,
    values: &[Parameter],
) -> Ran {
    let ran = run_values(session, dialect, statement, values).await;
    assert_eq!(
        ran.outcome.status,
        StatementStatus::Completed,
        "{statement}: {:?}",
        ran.outcome.server_error
    );
    ran
}
