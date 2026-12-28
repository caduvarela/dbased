#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Runs with parameter values through the Core, on the three databases (docs/PROJECT.md 29).

mod support;

use dbased_commands::{
    Command, ConnectionSettings, CountOutcome, CountTarget, CsvOptions, Endpoint, ErrorKind, Event,
    ExecuteTarget, ExecutionStatus, ExportFormat, ExportStatus, FileEndpoint, HistoryQuery,
    LimitKey, Parameter, Parameters, PasswordUpdate, ResultId, ResultStatus, SavedParameter,
    ServerKind, SessionState, TabId, TransactionEnd, TransactionMode,
};
use support::mysql::TestDatabase;
use support::parameters::{list, one};
use support::portions::{finished, first_result, numbers_from, server_settings};
use support::rig::Rig;
use support::sqlite::Database;
use tempfile::TempDir;

const TAB: TabId = TabId(1);
const PORTION: u64 = 50;

/// A tab of a connection over `nums(n)`, holding 1 to 300.
struct Tab {
    rig: Rig,
    connection: dbased_commands::ConnectionId,
    files: TempDir,
}

fn secret(name: &str, value: &str) -> Parameter {
    Parameter {
        secret: true,
        ..one(name, value)
    }
}

fn values(parameters: impl IntoIterator<Item = Parameter>) -> Parameters {
    Parameters::Values(parameters.into_iter().collect())
}

impl Tab {
    async fn open(mut settings: ConnectionSettings, password: PasswordUpdate) -> Self {
        let files = tempfile::tempdir().unwrap();
        let mut rig = Rig::start_with_history(&files.path().join("history")).await;
        let changes = vec![
            (LimitKey::RowsPerQuery, PORTION),
            (LimitKey::PauseSeconds, 2),
        ];
        rig.ask(|request| Command::SetLimits { request, changes })
            .await;
        settings.confirm_writes = true;
        let connection = rig.save(settings, password).await;
        rig.send(Command::OpenTab {
            tab: TAB,
            connection,
        })
        .await;
        let mut tab = Self {
            rig,
            connection,
            files,
        };
        for script in [
            "CREATE TABLE nums (n INT PRIMARY KEY, note VARCHAR(40))",
            "INSERT INTO nums (n) WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 \
             FROM c WHERE x < 300) SELECT x FROM c",
        ] {
            let events = tab
                .run(script, ExecuteTarget::All, Parameters::AsWritten)
                .await;
            assert_eq!(status(&events), ExecutionStatus::Completed, "{events:?}");
        }
        tab
    }

    async fn execute(
        &mut self,
        script: &str,
        target: ExecuteTarget,
        parameters: Parameters,
        confirmed: bool,
    ) -> Vec<Event> {
        let script = script.to_owned();
        self.rig
            .ask(|request| Command::Execute {
                request,
                tab: TAB,
                script,
                target,
                confirmed,
                parameters,
            })
            .await
    }

    async fn run(
        &mut self,
        script: &str,
        target: ExecuteTarget,
        parameters: Parameters,
    ) -> Vec<Event> {
        self.execute(script, target, parameters, true).await
    }

    /// The first column of the rows from `start`.
    async fn column(&self, result: ResultId, start: u64, count: u32) -> Vec<i64> {
        self.rig
            .send(Command::FetchRows {
                result,
                start,
                count,
                whole: true,
            })
            .await;
        let events = self
            .rig
            .until(|event| matches!(event, Event::RowsWindow { .. }))
            .await;
        let Some(Event::RowsWindow { rows, .. }) = events.last() else {
            panic!("no window: {events:?}");
        };
        rows.iter()
            .map(|row| match row[0] {
                dbased_commands::Value::Int(number) => number,
                ref other => panic!("not a number: {other:?}"),
            })
            .collect()
    }

    async fn number(&mut self, sql: &str) -> i64 {
        let events = self
            .run(sql, ExecuteTarget::All, Parameters::AsWritten)
            .await;
        self.column(first_result(&events), 0, 1).await[0]
    }

    async fn more(&mut self, result: ResultId) -> Vec<Event> {
        self.rig
            .ask(|request| Command::LoadMore {
                request,
                tab: TAB,
                result,
                rows: None,
            })
            .await
    }
}

fn status(events: &[Event]) -> ExecutionStatus {
    match events.last() {
        Some(Event::ExecutionFinished { status, .. }) => status.clone(),
        other => panic!("the run did not finish: {other:?}"),
    }
}

fn refused(events: &[Event]) -> ErrorKind {
    match events.last() {
        Some(Event::RequestFailed { error, .. }) => error.kind.clone(),
        other => panic!("not refused: {other:?}"),
    }
}

fn results(events: &[Event]) -> Vec<ResultId> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::ResultStarted { result, .. } => Some(*result),
            _ => None,
        })
        .collect()
}

fn affected(events: &[Event]) -> Vec<Option<u64>> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::ResultFinished { outcome, .. } => Some(outcome.rows_affected),
            _ => None,
        })
        .collect()
}

/// Run All, Run Current and a selection take the values by name; a missing one runs nothing.
async fn every_target(tab: &mut Tab) {
    let script = "SELECT n FROM nums WHERE n = :a; SELECT n FROM nums WHERE n = :b";
    let both = values([one(":a", "7"), one(":b", "9")]);
    let second = script.find("; ").unwrap() + 2;

    let all = tab.run(script, ExecuteTarget::All, both.clone()).await;
    assert_eq!(status(&all), ExecutionStatus::Completed, "{all:?}");
    let ran = results(&all);
    assert_eq!(tab.column(ran[0], 0, 5).await, [7]);
    assert_eq!(tab.column(ran[1], 0, 5).await, [9]);

    let targets = [
        (ExecuteTarget::Current { cursor: second }, 9),
        (
            ExecuteTarget::Selection {
                start: 0,
                end: second - 2,
            },
            7,
        ),
    ];
    for (target, expected) in targets {
        let one_of_them = tab.run(script, target, both.clone()).await;
        let result = results(&one_of_them);
        assert_eq!(result.len(), 1, "{one_of_them:?}");
        assert_eq!(tab.column(result[0], 0, 5).await, [expected]);
    }

    let delete = "DELETE FROM nums WHERE n = :a; SELECT :missing";
    let missing = tab
        .run(delete, ExecuteTarget::All, values([one(":a", "7")]))
        .await;
    assert_eq!(
        refused(&missing),
        ErrorKind::ParametersMissing {
            names: vec![":missing".to_owned()]
        }
    );
    assert_eq!(tab.number("SELECT count(*) FROM nums").await, 300);
}

/// An unconfirmed write runs nothing; counts of rows are those of the statement as written.
async fn writes_and_transactions(tab: &mut Tab) {
    let update = "UPDATE nums SET note = :note WHERE n <= :last";
    let new_values = |note: &str| values([one(":note", note), one(":last", "3")]);

    let unconfirmed = tab
        .execute(update, ExecuteTarget::All, new_values("x"), false)
        .await;
    assert_eq!(refused(&unconfirmed), ErrorKind::WriteNotConfirmed);

    tab.rig
        .send(Command::SetTransactionMode {
            tab: TAB,
            mode: Some(TransactionMode::Smart),
        })
        .await;
    let bound = tab.run(update, ExecuteTarget::All, new_values("y")).await;
    assert_eq!(affected(&bound), [Some(3)], "{bound:?}");
    let open = |event: &Event| {
        matches!(
            event,
            Event::SessionStateChanged {
                state: SessionState::InTransaction,
                ..
            }
        )
    };
    assert!(bound.iter().any(open), "{bound:?}");
    tab.rig
        .ask(|request| Command::EndTransaction {
            request,
            tab: TAB,
            end: TransactionEnd::Rollback,
        })
        .await;
    tab.rig
        .send(Command::SetTransactionMode {
            tab: TAB,
            mode: None,
        })
        .await;
    let written = tab
        .run(
            "UPDATE nums SET note = 'z' WHERE n <= 3",
            ExecuteTarget::All,
            Parameters::AsWritten,
        )
        .await;
    assert_eq!(affected(&written), [Some(3)]);
    let noted = "SELECT count(*) FROM nums WHERE note = 'y'";
    assert_eq!(tab.number(noted).await, 0);
}

const FROM: &str = "SELECT n FROM nums WHERE n > :above ORDER BY n";

/// Load more, count and export take the values of the run.
async fn reading_on_count_and_export(tab: &mut Tab) {
    let above = values([one(":above", "100")]);
    let ran = tab.run(FROM, ExecuteTarget::All, above.clone()).await;
    let result = first_result(&ran);
    assert_eq!(tab.column(result, 0, 3).await, [101, 102, 103]);

    let more = tab.more(result).await;
    assert!(
        matches!(more.last(), Some(Event::RequestCompleted { .. })),
        "{more:?}"
    );
    assert_eq!(tab.column(result, 50, 50).await, numbers_from(151, 50));

    let connection = tab.connection;
    let counted = tab
        .rig
        .ask(|request| Command::CountRows {
            request,
            target: CountTarget::Statement {
                connection,
                tab: Some(TAB),
                sql: FROM.to_owned(),
                parameters: above.clone(),
            },
        })
        .await;
    let Some(Event::RowsCounted {
        outcome: CountOutcome::Counted(count),
        ..
    }) = counted.last()
    else {
        panic!("not counted: {counted:?}");
    };
    assert_eq!(count.rows, 200);

    let path = tab.files.path().join("above.csv");
    let target = path.clone();
    let listed = values([list(":ids", [5, 6])]);
    let exported = tab
        .rig
        .ask(|request| Command::Export {
            request,
            connection,
            tab: Some(TAB),
            sql: "SELECT n FROM nums WHERE n IN (:ids) ORDER BY n".to_owned(),
            path: target,
            format: ExportFormat::Csv(CsvOptions::default()),
            confirmed: true,
            parameters: listed,
        })
        .await;
    assert!(
        matches!(
            exported.last(),
            Some(Event::ExportFinished {
                status: ExportStatus::Completed,
                rows_written: 2,
                ..
            })
        ),
        "{exported:?}"
    );
    let written = std::fs::read_to_string(path).unwrap();
    assert_eq!(written.lines().collect::<Vec<_>>(), ["n", "5", "6"]);
}

/// The history has the values of the run, and of a secret one the name alone.
async fn history(tab: &mut Tab) {
    let sql = "SELECT n FROM nums WHERE n = :id OR note = :api_token";
    let parameters = values([one(":id", "4"), secret(":api_token", "hunter2-secret")]);
    tab.run(sql, ExecuteTarget::All, parameters.clone()).await;

    let query = HistoryQuery {
        text: "api_token".to_owned(),
        ..HistoryQuery::default()
    };
    let searched = tab
        .rig
        .ask(|request| Command::SearchHistory { request, query })
        .await;
    let Some(Event::HistoryLoaded { page, .. }) = searched.last() else {
        panic!("no history: {searched:?}");
    };
    let Parameters::Values(sent) = parameters else {
        unreachable!();
    };
    let expected: Vec<SavedParameter> = sent.iter().map(Parameter::saved).collect();
    assert_eq!(page.entries[0].parameters, expected);
    assert!(expected[1].value.is_none());
}

/// A cancel stops a statement with values, and the tab goes on.
async fn cancelled(tab: &mut Tab, endless: &str) {
    let request = tab.rig.request_id();
    tab.rig
        .send(Command::Execute {
            request,
            tab: TAB,
            script: endless.to_owned(),
            target: ExecuteTarget::All,
            confirmed: true,
            parameters: values([one(":a", "1")]),
        })
        .await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    tab.rig.send(Command::Cancel { tab: TAB, request }).await;
    let events = tab.rig.until_terminal(request).await;

    assert_eq!(status(&events), ExecutionStatus::Cancelled { statement: 0 });
    assert_eq!(tab.number("SELECT count(*) FROM nums").await, 300);
}

async fn flows(tab: &mut Tab, endless: &str) {
    every_target(tab).await;
    writes_and_transactions(tab).await;
    reading_on_count_and_export(tab).await;
    history(tab).await;
    cancelled(tab, endless).await;
}

#[tokio::test]
async fn sqlite_runs_with_values_end_to_end() {
    let database = Database::create().await;
    let file = FileEndpoint {
        path: database.path.clone(),
        read_only: false,
    };
    let settings = ConnectionSettings::new("files", Endpoint::File(file));
    let mut tab = Tab::open(settings, PasswordUpdate::Keep).await;

    let endless = "WITH RECURSIVE c(x) AS (SELECT :a UNION ALL SELECT x + 1 FROM c) \
                   SELECT max(x) FROM c";
    flows(&mut tab, endless).await;
}

async fn mysql_tab() -> (TestDatabase, Tab) {
    let database = TestDatabase::create().await;
    let settings = server_settings(
        ServerKind::MySql,
        database.server.port,
        "root",
        &database.name,
    );
    let password = secrecy::SecretString::from(support::mysql::PASSWORD);
    let tab = Tab::open(settings, PasswordUpdate::Save(password)).await;
    (database, tab)
}

#[tokio::test]
async fn mysql_runs_with_values_end_to_end() {
    let (_database, mut tab) = mysql_tab().await;

    flows(&mut tab, "SELECT SLEEP(30) + :a").await;
}

#[tokio::test]
async fn mysql_runs_again_with_the_runs_values_after_a_pause_ended() {
    let (_database, mut tab) = mysql_tab().await;
    let above = values([one(":above", "10")]);
    let ran = tab.run(FROM, ExecuteTarget::All, above).await;
    let result = first_result(&ran);
    assert_eq!(finished(&ran)[0].0, ResultStatus::Paused, "{ran:?}");
    tab.rig
        .until(|event| matches!(event, Event::PauseEnded { .. }))
        .await;

    let more = tab.more(result).await;

    assert!(
        more.iter()
            .any(|event| matches!(event, Event::RowsReplaced { .. })),
        "{more:?}"
    );
    assert_eq!(tab.column(result, 0, 100).await, numbers_from(11, 100));
}

async fn postgres_tab() -> (support::TestDatabase, Tab) {
    let database = support::TestDatabase::create().await;
    let settings = server_settings(
        ServerKind::Postgres,
        database.server.port,
        "postgres",
        &database.name,
    );
    let password = secrecy::SecretString::from(support::PASSWORD);
    let tab = Tab::open(settings, PasswordUpdate::Save(password)).await;
    (database, tab)
}

/// The server's position is given in the text as typed, not in the text that was sent.
async fn an_error_is_where_it_was_typed(tab: &mut Tab) {
    let sql = "SELECT n FROM nums\nWHERE n = :a_rather_long_name AND nope = 1";
    let parameters = values([one(":a_rather_long_name", "1")]);

    let events = tab.run(sql, ExecuteTarget::All, parameters).await;

    let position = sql.find("nope").unwrap() + 1;
    let shown = format!("{events:?}");
    assert!(
        shown.contains(&format!("position: Some({position})")),
        "{shown}"
    );
}

#[tokio::test]
async fn postgres_runs_with_values_end_to_end() {
    let (_database, mut tab) = postgres_tab().await;

    flows(&mut tab, "SELECT pg_sleep(30) WHERE :a = 1").await;
    an_error_is_where_it_was_typed(&mut tab).await;
}

#[tokio::test]
async fn postgres_runs_again_with_the_runs_values_after_a_pause_ended() {
    let (_database, mut tab) = postgres_tab().await;
    let above = values([one(":above", "10")]);
    let ran = tab.run(FROM, ExecuteTarget::All, above).await;
    let result = first_result(&ran);
    assert_eq!(finished(&ran)[0].0, ResultStatus::Paused, "{ran:?}");
    tab.rig
        .until(|event| matches!(event, Event::PauseEnded { .. }))
        .await;

    let more = tab.more(result).await;

    assert!(
        more.iter()
            .any(|event| matches!(event, Event::RowsReplaced { .. })),
        "{more:?}"
    );
    assert_eq!(tab.column(result, 0, 100).await, numbers_from(11, 100));
}
