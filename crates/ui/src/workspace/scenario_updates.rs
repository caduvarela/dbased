//! The screenshot scenarios of new versions. The state is set directly, so that each way of
//! being installed can be pictured without a Core that pretends it.

use std::path::PathBuf;

use dbased_commands::{AvailableUpdate, DownloadedUpdate, InstallKind, UpdateStep};
use gpui::{Action as _, Context, Window};

use super::{
    Workspace,
    scenario::{Step, scroll_dialog_to_end},
};
use crate::actions::OpenSettings;
use crate::state::{
    UiState,
    updates::{Consent, Stage},
};

const VERSION: &str = "0.4.1";
const BYTES: u64 = 18_400_000;
// @NOTE: release notes are the release's own text, shown as they are.
const NOTES: &str = "- A filtered table keeps its filter after a refresh.\n\
- The split tab area comes back with the same sizes.\n\
- The columns of a result can be copied as a list.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateShot {
    /// The question of the first start.
    Question,
    /// The word in the status bar.
    Announced,
    Offer,
    /// A copy that only the page can help.
    PageOnly,
    Downloading,
    Ready,
    Package,
    Newest,
    /// The end of the settings, where the switch and "Check now" are.
    Settings,
}

impl UpdateShot {
    pub const ALL: [(&'static str, Self); 9] = [
        ("update-question", Self::Question),
        ("update-announced", Self::Announced),
        ("update-offer", Self::Offer),
        ("update-page-only", Self::PageOnly),
        ("update-downloading", Self::Downloading),
        ("update-ready", Self::Ready),
        ("update-package", Self::Package),
        ("update-newest", Self::Newest),
        ("update-settings", Self::Settings),
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|(known, _)| *known == name)
            .map(|(_, shot)| shot)
    }

    pub(super) fn steps(self) -> Vec<Step> {
        let mut steps = vec![Step::Connect, Step::Update(self)];
        if self == Self::Settings {
            steps.extend([
                Step::Do(|window, cx| window.dispatch_action(OpenSettings.boxed_clone(), cx)),
                Step::Do(scroll_dialog_to_end),
            ]);
        }
        steps
    }
}

impl Workspace {
    pub(super) fn apply_update_shot(
        &mut self,
        shot: UpdateShot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.update(cx, |state, cx| {
            cx.notify();
            picture(state, shot);
        });
        match shot {
            UpdateShot::Question | UpdateShot::Announced | UpdateShot::Settings => {}
            _ => self.open_update_panel(window, cx),
        }
    }
}

fn picture(state: &mut UiState, shot: UpdateShot) {
    if shot == UpdateShot::Question {
        state.updates.consent = Consent::Unanswered;
        return;
    }
    if shot == UpdateShot::Newest {
        state.updates.answer = Some(crate::state::updates::CheckAnswer::Newest);
        return;
    }
    if shot == UpdateShot::Settings {
        state.updates.consent = Consent::Allowed;
        // @NOTE: nothing is to be sent for a picture.
        state.updates.checked = true;
        return;
    }
    let install = match shot {
        UpdateShot::PageOnly => InstallKind::Other,
        UpdateShot::Package => InstallKind::Deb,
        _ => InstallKind::WindowsInstaller,
    };
    state.updates.available = Some(AvailableUpdate {
        version: VERSION.to_owned(),
        notes: NOTES.to_owned(),
        page: format!("https://github.com/caduvarela/dbased/releases/tag/v{VERSION}"),
        bytes: (install != InstallKind::Other).then_some(BYTES),
        install,
    });
    let file = PathBuf::from("/home/ana/.cache/dbased/updates/dbased_0.4.1_amd64.deb");
    let downloaded = |next| {
        Stage::Downloaded(DownloadedUpdate {
            version: VERSION.to_owned(),
            file: file.clone(),
            next,
        })
    };
    state.updates.stage = match shot {
        UpdateShot::Downloading => Stage::Downloading {
            request: dbased_commands::RequestId(u64::MAX),
            bytes: BYTES / 3,
            total: BYTES,
            cancelling: false,
        },
        UpdateShot::Ready => downloaded(UpdateStep::Restart),
        UpdateShot::Package => downloaded(UpdateStep::RunCommand {
            command: format!("sudo apt install '{}'", file.display()),
        }),
        _ => Stage::Offered,
    };
}
