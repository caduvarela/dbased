//! New versions of DBased (docs/PROJECT.md 33.5): what the user allowed, what the last check
//! found and how far the download of it is.

use dbased_commands::{AvailableUpdate, DownloadedUpdate, InstallKind, RequestId};

/// Whether the app may ask for new versions on its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Consent {
    /// The settings were not read, so nothing is asked and nothing is sent.
    #[default]
    Unread,
    /// Not answered yet: the question is on screen.
    Unanswered,
    Allowed,
    Declined,
}

/// How far the version found has got.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Offered,
    Downloading {
        request: RequestId,
        bytes: u64,
        total: u64,
        cancelling: bool,
    },
    Downloaded(DownloadedUpdate),
    Installing {
        request: RequestId,
        update: DownloadedUpdate,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct Checking {
    pub request: RequestId,
    /// The user asked for it, so the answer is shown whatever it is.
    pub by_hand: bool,
}

/// What a check asked by hand said when there is no version to offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckAnswer {
    Newest,
    Failed(String),
}

/// How the last download stopped, for the list of background tasks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadEnd {
    Completed,
    Cancelled,
    Failed(String),
}

#[derive(Debug, Default)]
pub struct UpdateModel {
    pub consent: Consent,
    /// The version the user does not want to hear of again.
    pub skipped: Option<String>,
    pub available: Option<AvailableUpdate>,
    pub stage: Stage,
    pub checking: Option<Checking>,
    pub answer: Option<CheckAnswer>,
    /// Why the last download or install did not work.
    pub failure: Option<String>,
    /// The version put off until the next start.
    pub put_off: Option<String>,
    /// A check was sent since the app started.
    pub checked: bool,
    /// The answer of a check asked by hand is waiting to be shown.
    pub to_show: bool,
    /// The installer or the new binary is in place, and the window has to close.
    pub installed: Option<InstallKind>,
    pub ended: Option<(RequestId, DownloadEnd)>,
}

impl UpdateModel {
    /// The version the status bar speaks of.
    pub fn announced(&self) -> Option<&str> {
        let version = self.available.as_ref()?.version.as_str();
        (self.put_off.as_deref() != Some(version)).then_some(version)
    }

    /// Whether this build can download what was found.
    pub fn can_download(&self) -> bool {
        self.available
            .as_ref()
            .is_some_and(|available| available.bytes.is_some())
    }
}
