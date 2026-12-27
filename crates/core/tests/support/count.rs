//! Counting rows through the Core, as the UI does it.

use std::time::Duration;

use dbased_commands::{
    BrowseId, CellEdit, ChangeSet, Command, ConnectionId, CountOutcome, CountTarget, EditValue,
    ErrorInfo, Event, ExecuteTarget, KeyMode, LocalTime, RowChange, TabId,
};

use super::rig::Rig;

/// Long enough for a count to reach the server; one cancelled earlier ends the same way.
const BEFORE_CANCEL: Duration = Duration::from_millis(500);

pub fn statement(connection: ConnectionId, tab: Option<TabId>, sql: &str) -> CountTarget {
    CountTarget::Statement {
        parameters: dbased_commands::Parameters::AsWritten,
        connection,
        tab,
        sql: sql.to_owned(),
    }
}

pub fn table(browse: u64) -> CountTarget {
    CountTarget::Table {
        browse: BrowseId(browse),
    }
}

fn outcome(events: &[Event]) -> CountOutcome {
    match events.last() {
        Some(Event::RowsCounted { outcome, .. }) => *outcome,
        other => panic!("expected RowsCounted, got {other:?}"),
    }
}

fn rows_of(events: &[Event]) -> u64 {
    match outcome(events) {
        CountOutcome::Counted(count) => {
            assert_ne!(
                count.counted_at,
                LocalTime {
                    year: 0,
                    month: 0,
                    day: 0,
                    hour: 0,
                    minute: 0
                }
            );
            count.rows
        }
        CountOutcome::Cancelled => panic!("the count was cancelled"),
    }
}

impl Rig {
    pub async fn count(&mut self, target: CountTarget) -> u64 {
        let events = self
            .ask(|request| Command::CountRows { request, target })
            .await;
        rows_of(&events)
    }

    pub async fn count_error(&mut self, target: CountTarget) -> ErrorInfo {
        let events = self
            .ask(|request| Command::CountRows { request, target })
            .await;
        match events.last() {
            Some(Event::RequestFailed { error, .. }) => error.clone(),
            other => panic!("expected RequestFailed, got {other:?}"),
        }
    }

    pub async fn cancelled_count(&mut self, target: CountTarget) -> CountOutcome {
        let request = self.request_id();
        self.send(Command::CountRows { request, target }).await;
        tokio::time::sleep(BEFORE_CANCEL).await;
        let events = self
            .request(Command::CancelCount { request }, request)
            .await;
        outcome(&events)
    }

    /// Runs a script in a tab, to prepare data or its session.
    pub async fn run(&mut self, tab: TabId, script: &str) {
        let events = self
            .ask(|request| Command::Execute {
                parameters: dbased_commands::Parameters::AsWritten,
                request,
                tab,
                script: script.to_owned(),
                target: ExecuteTarget::All,
                confirmed: true,
            })
            .await;
        assert!(
            events.iter().any(|event| matches!(
                event,
                Event::ExecutionFinished {
                    status: dbased_commands::ExecutionStatus::Completed,
                    ..
                }
            )),
            "{script}: {events:?}"
        );
    }

    pub async fn open_tab(&mut self, tab: TabId, connection: ConnectionId) {
        self.send(Command::OpenTab { tab, connection }).await;
    }
}

/// An update and an insert that are staged and not applied.
pub fn staged_changes() -> ChangeSet {
    let text = |value: &str| EditValue::Text(value.to_owned());
    ChangeSet {
        key: KeyMode::Identity,
        changes: vec![
            RowChange::Delete { row: 0 },
            RowChange::Insert {
                cells: vec![CellEdit {
                    column: 0,
                    value: text("1000"),
                }],
            },
        ],
    }
}
