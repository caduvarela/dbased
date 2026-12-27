use super::FakeCore;
use crate::{
    Command, ConnectionId, Event, ExecuteTarget, LimitKey, RequestId, ResultId, ResultStatus, TabId,
};

const TAB: TabId = TabId(1);
const POSTGRES: ConnectionId = ConnectionId(1);

fn portioned() -> FakeCore {
    let mut core = FakeCore::new().portioned();
    core.handle(Command::SetLimits {
        request: RequestId(100),
        changes: vec![(LimitKey::RowsPerQuery, 100)],
    });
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
        script: script.to_owned(),
        target: ExecuteTarget::All,
        confirmed: true,
    })
}

fn load_more(core: &mut FakeCore, request: u64, result: ResultId) -> Vec<Event> {
    core.handle(Command::LoadMore {
        request: RequestId(request),
        tab: TAB,
        result,
        rows: None,
    })
}

fn result(request: u64, statement: u32) -> ResultId {
    ResultId {
        request: RequestId(request),
        statement,
    }
}

fn statuses(events: &[Event]) -> Vec<(ResultStatus, u64)> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::ResultFinished { outcome, .. } => Some((outcome.status, outcome.rows_received)),
            _ => None,
        })
        .collect()
}

#[test]
fn only_the_last_statement_of_a_script_stays_open() {
    let mut core = portioned();

    let events = execute(&mut core, 1, "select 250; select 250");

    let expected = [(ResultStatus::MoreRows, 100), (ResultStatus::Paused, 100)];
    assert_eq!(statuses(&events), expected);
}

#[test]
fn an_open_result_reads_on_to_its_end() {
    let mut core = portioned();
    execute(&mut core, 1, "select 250");

    let second = load_more(&mut core, 2, result(1, 0));
    let third = load_more(&mut core, 3, result(1, 0));

    assert_eq!(statuses(&second), [(ResultStatus::Paused, 200)]);
    assert_eq!(statuses(&third), [(ResultStatus::Completed, 250)]);
    let replaced = |event: &Event| matches!(event, Event::RowsReplaced { .. });
    assert!(!second.iter().chain(&third).any(replaced));
}

#[test]
fn a_result_that_ends_at_the_portion_is_complete() {
    let mut core = portioned();

    let events = execute(&mut core, 1, "select 100");

    assert_eq!(statuses(&events), [(ResultStatus::Completed, 100)]);
}

#[test]
fn after_a_pause_ended_loading_more_replaces_the_rows() {
    let mut core = portioned();
    execute(&mut core, 1, "select 250");

    let ended = core.expire_pause(TAB);
    let again = load_more(&mut core, 2, result(1, 0));

    let result = result(1, 0);
    assert_eq!(ended, [Event::PauseEnded { result }]);
    assert!(matches!(again.first(), Some(Event::RowsReplaced { .. })));
    assert_eq!(statuses(&again), [(ResultStatus::Paused, 200)]);
}

#[test]
fn another_run_ends_the_pause() {
    let mut core = portioned();
    execute(&mut core, 1, "select 250");

    let events = execute(&mut core, 2, "select 1");

    let result = result(1, 0);
    assert_eq!(events.first(), Some(&Event::PauseEnded { result }));
}
