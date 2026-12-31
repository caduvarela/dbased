use std::path::PathBuf;

use super::FakeCore;
use crate::{
    Command, ConnectionsFileProblem, ErrorKind, Event, ImportAction, ImportFound, ImportPlan,
    ImportWarning, RequestId,
};

fn read(core: &mut FakeCore) -> ImportPlan {
    let events = core.handle(Command::ReadConnectionsFile {
        request: RequestId(1),
        path: PathBuf::from("shared.toml"),
    });
    match events.into_iter().next() {
        Some(Event::ConnectionsFileRead { plan, .. }) => *plan,
        other => panic!("expected a plan, got {other:?}"),
    }
}

fn import(core: &mut FakeCore, plan: &ImportPlan, actions: Vec<ImportAction>) -> Vec<Event> {
    core.handle(Command::ImportConnections {
        request: RequestId(2),
        path: PathBuf::from("shared.toml"),
        plan: plan.id,
        actions,
    })
}

#[test]
fn the_sample_shows_every_finding_and_warning_and_importing_it_settles_them() {
    let mut core = FakeCore::new();
    let plan = read(&mut core);
    let has =
        |wanted: fn(&ImportFound) -> bool| plan.connections.iter().any(|one| wanted(&one.found));
    assert!(has(|found| matches!(found, ImportFound::Same { .. })));
    assert!(has(|found| matches!(found, ImportFound::Invalid(_))));
    assert!(has(|found| matches!(
        found,
        ImportFound::NameTaken {
            forgets_secrets: true,
            ..
        }
    )));
    assert!(has(|found| matches!(
        found,
        ImportFound::New { warnings, .. }
            if warnings.contains(&ImportWarning::WeakTls)
                && warnings.contains(&ImportWarning::WritesNotConfirmed)
    )));

    let actions = plan.connections.iter().map(|one| match one.found {
        ImportFound::New { .. } => ImportAction::Add,
        ImportFound::NameTaken { .. } => ImportAction::Replace,
        ImportFound::Same { .. } | ImportFound::Invalid(_) => ImportAction::Skip,
    });
    let events = import(&mut core, &plan, actions.collect());

    let Some(Event::ConnectionsImported { counts, .. }) = events.last() else {
        panic!("{events:?}");
    };
    assert_eq!((counts.added, counts.replaced, counts.skipped), (2, 1, 5));
    let again = read(&mut core);
    let settled = again
        .connections
        .iter()
        .filter(|one| matches!(one.found, ImportFound::Same { .. }));
    assert_eq!(settled.count(), 4);
}

#[test]
fn a_stale_plan_and_wrong_answers_are_not_imported() {
    let mut core = FakeCore::new();
    let plan = read(&mut core);
    let wrong = import(&mut core, &plan, Vec::new());
    assert!(matches!(
        &wrong[..],
        [Event::RequestFailed { error, .. }]
            if error.kind == ErrorKind::ConnectionsFile(ConnectionsFileProblem::AnswersMismatch)
    ));

    core.handle(Command::DeleteConnection {
        request: RequestId(3),
        id: crate::ConnectionId(3),
    });
    let stale = import(&mut core, &plan, Vec::new());

    assert!(matches!(&stale[..], [Event::ConnectionsFileRead { .. }]));
}
