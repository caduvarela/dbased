#![allow(clippy::unwrap_used)]

use super::FakeCore;
use crate::{Command, ErrorKind, Event, InstallKind, RequestId, UpdateProblem, UpdateStep};

const CHECK: Command = Command::CheckForUpdate {
    request: RequestId(1),
};
const DOWNLOAD: Command = Command::DownloadUpdate {
    request: RequestId(2),
};
const INSTALL: Command = Command::InstallUpdate {
    request: RequestId(3),
};

fn problem(events: &[Event]) -> UpdateProblem {
    match events.last() {
        Some(Event::RequestFailed { error, .. }) => match error.kind {
            ErrorKind::Update(problem) => problem,
            ref other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_version_is_offered_downloaded_and_installed() {
    let mut fake = FakeCore::new();
    assert_eq!(
        problem(&fake.handle(INSTALL)),
        UpdateProblem::NothingToInstall
    );
    assert!(matches!(
        fake.handle(CHECK).as_slice(),
        [Event::UpdateChecked {
            available: Some(_),
            ..
        }]
    ));

    let events = fake.handle(DOWNLOAD);

    assert!(matches!(events[0], Event::UpdateProgress { .. }));
    let Some(Event::UpdateDownloaded { update, .. }) = events.last() else {
        panic!("{events:?}");
    };
    assert_eq!(update.next, UpdateStep::Restart);
    assert!(matches!(
        fake.handle(INSTALL).as_slice(),
        [Event::RequestCompleted { .. }]
    ));
}

#[test]
fn each_step_fails_by_its_hook() {
    let mut fake = FakeCore::new();
    fake.fail_update_check(UpdateProblem::RateLimited { seconds: 60 });
    assert_eq!(
        problem(&fake.handle(CHECK)),
        UpdateProblem::RateLimited { seconds: 60 }
    );

    let mut fake = FakeCore::new();
    fake.fail_update_download(UpdateProblem::NotVerified);
    fake.handle(CHECK);
    assert_eq!(problem(&fake.handle(DOWNLOAD)), UpdateProblem::NotVerified);

    let mut fake = FakeCore::new();
    fake.fail_update_install(UpdateProblem::Storage);
    fake.handle(CHECK);
    fake.handle(DOWNLOAD);
    assert_eq!(problem(&fake.handle(INSTALL)), UpdateProblem::Storage);
}

#[test]
fn a_stalled_download_ends_when_cancelled() {
    let mut fake = FakeCore::new();
    fake.stall_update_download();
    fake.handle(CHECK);
    assert_eq!(fake.handle(DOWNLOAD).len(), 1);

    let events = fake.handle(Command::CancelUpdate {
        request: RequestId(2),
    });

    assert_eq!(problem(&events), UpdateProblem::Cancelled);
}

#[test]
fn a_package_gets_a_command_to_run() {
    let mut fake = FakeCore::new();
    fake.set_install_kind(InstallKind::Deb);
    fake.handle(CHECK);

    let events = fake.handle(DOWNLOAD);

    let Some(Event::UpdateDownloaded { update, .. }) = events.last() else {
        panic!("{events:?}");
    };
    assert!(matches!(update.next, UpdateStep::RunCommand { .. }));
}
