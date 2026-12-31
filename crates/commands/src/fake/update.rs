//! Fake updates: a newer version is always there, a download ends at once unless told to
//! stall, and hooks make each step fail.

use std::path::PathBuf;

use super::FakeCore;
use crate::{
    AvailableUpdate, DownloadedUpdate, ErrorInfo, ErrorKind, Event, InstallKind, RequestId,
    UpdateProblem, UpdateStep,
};

/// The version the fake offers.
pub const FAKE_UPDATE_VERSION: &str = "0.5.0";
const FAKE_BYTES: u64 = 18_000_000;

pub(super) struct UpdateState {
    install: InstallKind,
    newest: bool,
    check_problem: Option<UpdateProblem>,
    download_problem: Option<UpdateProblem>,
    install_problem: Option<UpdateProblem>,
    stalls: bool,
    /// The download that stays running until cancelled.
    stalled: Option<RequestId>,
    checked: bool,
    downloaded: bool,
}

impl Default for UpdateState {
    fn default() -> Self {
        Self {
            install: InstallKind::WindowsInstaller,
            newest: false,
            check_problem: None,
            download_problem: None,
            install_problem: None,
            stalls: false,
            stalled: None,
            checked: false,
            downloaded: false,
        }
    }
}

impl FakeCore {
    /// How this copy pretends to be installed, which decides what follows a download.
    pub fn set_install_kind(&mut self, install: InstallKind) {
        self.update.install = install;
    }

    /// A check then finds nothing newer.
    pub fn set_no_newer_version(&mut self) {
        self.update.newest = true;
    }

    pub fn fail_update_check(&mut self, problem: UpdateProblem) {
        self.update.check_problem = Some(problem);
    }

    pub fn fail_update_download(&mut self, problem: UpdateProblem) {
        self.update.download_problem = Some(problem);
    }

    pub fn fail_update_install(&mut self, problem: UpdateProblem) {
        self.update.install_problem = Some(problem);
    }

    /// Downloads then stop half way until cancelled.
    pub fn stall_update_download(&mut self) {
        self.update.stalls = true;
    }

    pub(super) fn check_for_update(&mut self, request: RequestId) -> Vec<Event> {
        if let Some(problem) = self.update.check_problem {
            return vec![refused(request, problem)];
        }
        self.update.checked = !self.update.newest;
        let install = self.update.install;
        let available = self.update.checked.then(|| AvailableUpdate {
            version: FAKE_UPDATE_VERSION.to_owned(),
            notes: "New in this version:\n- Updating from the app.".to_owned(),
            page: format!(
                "https://github.com/caduvarela/dbased/releases/tag/v{FAKE_UPDATE_VERSION}"
            ),
            bytes: (install != InstallKind::Other).then_some(FAKE_BYTES),
            install,
        });
        vec![Event::UpdateChecked { request, available }]
    }

    pub(super) fn download_update(&mut self, request: RequestId) -> Vec<Event> {
        let mut events: Vec<Event> = self
            .update
            .stalled
            .take()
            .map(|previous| refused(previous, UpdateProblem::Cancelled))
            .into_iter()
            .collect();
        self.update.downloaded = false;
        let file = file_name(self.update.install).filter(|_| self.update.checked);
        let Some(file) = file else {
            events.push(refused(request, UpdateProblem::NoFile));
            return events;
        };
        events.push(progress(request, FAKE_BYTES / 2));
        if let Some(problem) = self.update.download_problem {
            events.push(refused(request, problem));
            return events;
        }
        if self.update.stalls {
            self.update.stalled = Some(request);
            return events;
        }
        self.update.downloaded = true;
        events.push(progress(request, FAKE_BYTES));
        let file = PathBuf::from("/fake/cache/dbased/updates").join(file);
        let update = DownloadedUpdate {
            version: FAKE_UPDATE_VERSION.to_owned(),
            next: next_step(self.update.install, &file),
            file,
        };
        events.push(Event::UpdateDownloaded { request, update });
        events
    }

    pub(super) fn cancel_update(&mut self, request: RequestId) -> Vec<Event> {
        if self.update.stalled != Some(request) {
            return Vec::new();
        }
        self.update.stalled = None;
        vec![refused(request, UpdateProblem::Cancelled)]
    }

    pub(super) fn install_update(&mut self, request: RequestId) -> Vec<Event> {
        let restarts = matches!(
            self.update.install,
            InstallKind::WindowsInstaller | InstallKind::TarGz
        );
        if !self.update.downloaded || !restarts {
            return vec![refused(request, UpdateProblem::NothingToInstall)];
        }
        if let Some(problem) = self.update.install_problem {
            return vec![refused(request, problem)];
        }
        self.update.downloaded = false;
        vec![Event::RequestCompleted { request }]
    }
}

fn file_name(install: InstallKind) -> Option<String> {
    let version = FAKE_UPDATE_VERSION;
    match install {
        InstallKind::WindowsInstaller => Some(format!("dbased-{version}-windows-x64-setup.exe")),
        InstallKind::WindowsPortable => Some(format!("dbased-{version}-windows-x64.zip")),
        InstallKind::Deb => Some(format!("dbased_{version}_amd64.deb")),
        InstallKind::TarGz => Some(format!("dbased-{version}-linux-x64.tar.gz")),
        InstallKind::Other => None,
    }
}

fn next_step(install: InstallKind, file: &std::path::Path) -> UpdateStep {
    match install {
        InstallKind::WindowsInstaller | InstallKind::TarGz => UpdateStep::Restart,
        InstallKind::Deb => UpdateStep::RunCommand {
            command: format!("sudo apt install '{}'", file.display()),
        },
        InstallKind::WindowsPortable | InstallKind::Other => UpdateStep::ShowInFolder,
    }
}

fn progress(request: RequestId, bytes: u64) -> Event {
    Event::UpdateProgress {
        request,
        bytes,
        total: FAKE_BYTES,
    }
}

fn refused(request: RequestId, problem: UpdateProblem) -> Event {
    let error = ErrorInfo {
        kind: ErrorKind::Update(problem),
        message: "the update did not go through".to_owned(),
        database: None,
        identity: None,
    };
    Event::RequestFailed { request, error }
}
