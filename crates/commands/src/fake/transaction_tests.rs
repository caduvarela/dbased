use super::FakeCore;
use crate::{
    Command, ConnectionId, ErrorKind, Event, ExecuteTarget, RequestId, TabId, TransactionEnd,
    TransactionMode,
};

const TAB: TabId = TabId(1);

/// A tab of the sample connection of `kind_index`, in `mode`.
fn tab(connection: u64, mode: TransactionMode) -> FakeCore {
    let mut core = FakeCore::new();
    core.handle(Command::OpenTab {
        tab: TAB,
        connection: ConnectionId(connection),
    });
    core.handle(Command::SetTransactionMode {
        tab: TAB,
        mode: Some(mode),
    });
    core
}

fn run(core: &mut FakeCore, script: &str) -> Vec<Event> {
    core.handle(Command::Execute {
        parameters: crate::Parameters::AsWritten,
        request: RequestId(1),
        tab: TAB,
        script: script.to_owned(),
        target: ExecuteTarget::All,
        confirmed: true,
    })
}

fn end(core: &mut FakeCore, end: TransactionEnd) -> Vec<Event> {
    core.handle(Command::EndTransaction {
        request: RequestId(2),
        tab: TAB,
        end,
    })
}

/// The statements waiting and whether it is aborted, as last said.
fn said(events: &[Event]) -> Option<Option<(u32, bool)>> {
    events.iter().rev().find_map(|event| match event {
        Event::TransactionChanged { transaction, .. } => {
            Some(transaction.map(|open| (open.statements, open.aborted)))
        }
        _ => None,
    })
}

fn refused(events: &[Event]) -> Option<ErrorKind> {
    events.iter().find_map(|event| match event {
        Event::RequestFailed { error, .. } => Some(error.kind.clone()),
        _ => None,
    })
}

#[test]
fn off_opens_nothing_smart_waits_for_a_write_and_manual_does_not() {
    let mut off = tab(1, TransactionMode::Off);
    assert_eq!(said(&run(&mut off, "update t")), None);

    let mut smart = tab(1, TransactionMode::Smart);
    assert_eq!(said(&run(&mut smart, "select 1")), None);
    let events = run(&mut smart, "update t; select 1; delete from t");
    assert_eq!(said(&events), Some(Some((2, false))));

    let mut manual = tab(1, TransactionMode::Manual);
    assert_eq!(said(&run(&mut manual, "select 1")), Some(Some((1, false))));
}

#[test]
fn commit_and_rollback_end_it_and_say_when_there_is_none() {
    for how in [TransactionEnd::Commit, TransactionEnd::Rollback] {
        let mut core = tab(1, TransactionMode::Smart);
        assert_eq!(
            refused(&end(&mut core, how)),
            Some(ErrorKind::NoTransaction)
        );
        run(&mut core, "update t");

        let events = end(&mut core, how);

        assert_eq!(said(&events), Some(None));
        assert!(matches!(
            events.last(),
            Some(Event::RequestCompleted { .. })
        ));
    }
}

#[test]
fn an_aborted_transaction_can_only_be_rolled_back() {
    let mut core = tab(1, TransactionMode::Smart);
    let events = run(&mut core, "update t; fail here");
    assert_eq!(said(&events), Some(Some((1, true))));

    let commit = end(&mut core, TransactionEnd::Commit);

    assert_eq!(refused(&commit), Some(ErrorKind::TransactionAborted));
    assert_eq!(said(&end(&mut core, TransactionEnd::Rollback)), Some(None));
}

#[test]
fn a_failed_commit_keeps_the_transaction() {
    let mut core = tab(1, TransactionMode::Smart).with_failing_commit();
    run(&mut core, "update t");

    let events = end(&mut core, TransactionEnd::Commit);

    assert_eq!(refused(&events), Some(ErrorKind::Database));
    assert_eq!(said(&events), None);
    assert_eq!(said(&end(&mut core, TransactionEnd::Rollback)), Some(None));
}

#[test]
fn closing_or_disconnecting_with_changes_waiting_says_they_are_lost() {
    let lost = |events: Vec<Event>| {
        events
            .iter()
            .any(|event| matches!(event, Event::ChangesLost { statements: 1, .. }))
    };
    let mut closing = tab(1, TransactionMode::Smart);
    run(&mut closing, "update t");
    assert!(lost(closing.handle(Command::CloseTab { tab: TAB })));

    let mut disconnecting = tab(1, TransactionMode::Smart);
    run(&mut disconnecting, "update t");
    let events = disconnecting.handle(Command::Disconnect {
        request: RequestId(3),
        id: ConnectionId(1),
    });
    assert!(lost(events));
}

#[test]
fn a_statement_that_saves_by_itself_on_mysql_asks_with_the_count() {
    let mut core = tab(2, TransactionMode::Smart);
    run(&mut core, "update t; update t; update t");

    let asked = run(&mut core, "drop table t");

    let question = ErrorKind::ImplicitCommit { statements: 3 };
    assert_eq!(refused(&asked), Some(question));
    assert_eq!(asked.len(), 1, "nothing ran: {asked:?}");
    core.handle(Command::AllowImplicitCommit {
        tab: TAB,
        statements: 3,
    });
    assert_eq!(said(&run(&mut core, "drop table t")), Some(None));
}
