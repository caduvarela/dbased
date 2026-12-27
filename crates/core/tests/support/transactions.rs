//! Driving a tab's transaction, and reading what was said about it.

use dbased_commands::{
    Command, ErrorKind, Event, ExecuteTarget, ExecutionStatus, TransactionEnd, TransactionMode,
};

use super::portions::{TAB, Tab};

pub async fn set_mode(tab: &Tab, mode: TransactionMode) {
    let mode = Some(mode);
    tab.rig
        .send(Command::SetTransactionMode { tab: TAB, mode })
        .await;
}

/// Runs a script whatever becomes of it.
pub async fn execute(tab: &mut Tab, script: &str) -> Vec<Event> {
    let script = script.to_owned();
    tab.rig
        .ask(|request| Command::Execute {
            parameters: dbased_commands::Parameters::AsWritten,
            request,
            tab: TAB,
            script,
            target: ExecuteTarget::All,
            confirmed: true,
        })
        .await
}

pub async fn end(tab: &mut Tab, end: TransactionEnd) -> Vec<Event> {
    tab.rig
        .ask(|request| Command::EndTransaction {
            request,
            tab: TAB,
            end,
        })
        .await
}

pub async fn commit(tab: &mut Tab) -> Vec<Event> {
    end(tab, TransactionEnd::Commit).await
}

pub async fn roll_back(tab: &mut Tab) -> Vec<Event> {
    end(tab, TransactionEnd::Rollback).await
}

pub async fn allow(tab: &Tab, statements: u32) {
    tab.rig
        .send(Command::AllowImplicitCommit {
            tab: TAB,
            statements,
        })
        .await;
}

/// The statements waiting and whether it is aborted, as last said; `Some(None)` is "ended",
/// `None` is that nothing was said.
pub fn said(events: &[Event]) -> Option<Option<(u32, bool)>> {
    events.iter().rev().find_map(|event| match event {
        Event::TransactionChanged { transaction, .. } => {
            Some(transaction.map(|open| (open.statements, open.aborted)))
        }
        _ => None,
    })
}

pub fn refused(events: &[Event]) -> Option<ErrorKind> {
    match events.last() {
        Some(Event::RequestFailed { error, .. }) => Some(error.kind.clone()),
        _ => None,
    }
}

pub fn done(events: &[Event]) -> bool {
    matches!(
        events.last(),
        Some(
            Event::RequestCompleted { .. }
                | Event::ExecutionFinished {
                    status: ExecutionStatus::Completed,
                    ..
                }
        )
    )
}

pub fn lost(events: &[Event]) -> Option<u32> {
    events.iter().find_map(|event| match event {
        Event::ChangesLost { statements, .. } => Some(*statements),
        _ => None,
    })
}

/// Cancels a script once its first result has started.
pub async fn cancel_while_running(tab: &mut Tab, script: &str) -> Vec<Event> {
    let request = tab.rig.request_id();
    tab.rig
        .send(Command::Execute {
            parameters: dbased_commands::Parameters::AsWritten,
            request,
            tab: TAB,
            script: script.to_owned(),
            target: ExecuteTarget::All,
            confirmed: true,
        })
        .await;
    let mut events = tab
        .rig
        .until(|event| matches!(event, Event::ExecutionStarted { .. }))
        .await;
    // @NOTE: long enough for the statement to reach the server.
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    tab.rig.send(Command::Cancel { tab: TAB, request }).await;
    events.extend(tab.rig.until_terminal(request).await);
    events
}
