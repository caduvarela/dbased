//! Checking, downloading and installing new versions (docs/PROJECT.md 33.5). The Core does
//! nothing of this unless one of these commands reaches it.

use dbased_commands::{
    AvailableUpdate, Command, DownloadedUpdate, ErrorInfo, ErrorKind, RequestId, SettingValue,
    SettingsTable, UpdateProblem,
};

use super::UiState;
use crate::state::updates::{CheckAnswer, Checking, Consent, DownloadEnd, Stage};

/// In `[general]` of the config file.
pub const CHECK_UPDATES_KEY: &str = "check_updates";
pub const SKIPPED_UPDATE_KEY: &str = "skipped_update";

impl UiState {
    /// What the config file holds; `allowed` is `None` while the question was not answered.
    pub fn load_update_settings(&mut self, allowed: Option<bool>, skipped: Option<String>) {
        self.updates.consent = match allowed {
            Some(true) => Consent::Allowed,
            Some(false) => Consent::Declined,
            None => Consent::Unanswered,
        };
        self.updates.skipped = skipped;
    }

    /// The answer to the question, or the switch in the settings.
    pub fn allow_update_checks(&mut self, allowed: bool) -> Vec<Command> {
        self.updates.consent = match allowed {
            true => Consent::Allowed,
            false => Consent::Declined,
        };
        vec![self.save_general(CHECK_UPDATES_KEY, SettingValue::Boolean(allowed))]
    }

    fn save_general(&mut self, key: &str, value: SettingValue) -> Command {
        let request = self.ids.request();
        self.setting_saves.insert(request);
        Command::SaveSetting {
            request,
            table: SettingsTable::General,
            key: key.to_string(),
            value,
        }
    }

    /// Nothing is sent while a check runs or a file is on its way; a check asked by hand
    /// then shows what there already is.
    pub fn check_for_update(&mut self, by_hand: bool) -> Vec<Command> {
        if by_hand {
            self.updates.put_off = None;
            self.updates.answer = None;
        }
        let busy = matches!(
            self.updates.stage,
            Stage::Downloading { .. } | Stage::Installing { .. }
        );
        if busy {
            self.updates.to_show |= by_hand;
            return Vec::new();
        }
        if let Some(checking) = &mut self.updates.checking {
            checking.by_hand |= by_hand;
            return Vec::new();
        }
        let request = self.ids.request();
        self.updates.checking = Some(Checking { request, by_hand });
        self.updates.checked = true;
        vec![Command::CheckForUpdate { request }]
    }

    pub(super) fn update_checked(
        &mut self,
        request: RequestId,
        available: Option<AvailableUpdate>,
    ) {
        let Some(by_hand) = self.end_check(request) else {
            return;
        };
        let updates = &mut self.updates;
        let skipped = |found: &AvailableUpdate| {
            !by_hand && updates.skipped.as_deref() == Some(found.version.as_str())
        };
        let found = available.filter(|found| !skipped(found));
        let same = found.as_ref().map(|found| &found.version)
            == updates.available.as_ref().map(|known| &known.version);
        // @NOTE: a file already downloaded stays ready only for the version it is of.
        if !same {
            updates.stage = Stage::Offered;
            updates.failure = None;
        }
        updates.available = found;
        if by_hand {
            updates.answer = updates.available.is_none().then_some(CheckAnswer::Newest);
            updates.to_show = true;
        }
    }

    /// Whether the check of `request` was asked by hand; `None` when it is not the one waited
    /// for.
    fn end_check(&mut self, request: RequestId) -> Option<bool> {
        let checking = self.updates.checking?;
        if checking.request != request {
            return None;
        }
        self.updates.checking = None;
        Some(checking.by_hand)
    }

    pub fn download_update(&mut self) -> Vec<Command> {
        let offered = matches!(self.updates.stage, Stage::Offered);
        if !offered || !self.updates.can_download() {
            return Vec::new();
        }
        let total = self
            .updates
            .available
            .as_ref()
            .and_then(|available| available.bytes)
            .unwrap_or_default();
        let request = self.ids.request();
        self.updates.failure = None;
        self.updates.stage = Stage::Downloading {
            request,
            bytes: 0,
            total,
            cancelling: false,
        };
        vec![Command::DownloadUpdate { request }]
    }

    pub fn cancel_download(&mut self) -> Vec<Command> {
        match &mut self.updates.stage {
            Stage::Downloading {
                request,
                cancelling,
                ..
            } if !*cancelling => {
                *cancelling = true;
                vec![Command::CancelUpdate { request: *request }]
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn update_progress(&mut self, of: RequestId, received: u64, expected: u64) {
        if let Stage::Downloading {
            request,
            bytes,
            total,
            ..
        } = &mut self.updates.stage
            && *request == of
        {
            *bytes = received;
            *total = expected;
        }
    }

    pub(super) fn update_downloaded(&mut self, of: RequestId, update: DownloadedUpdate) {
        if !matches!(self.updates.stage, Stage::Downloading { request, .. } if request == of) {
            return;
        }
        self.updates.ended = Some((of, DownloadEnd::Completed));
        self.updates.stage = Stage::Downloaded(update);
        // @NOTE: a version put off while it was downloading is ready, which is news.
        self.updates.put_off = None;
    }

    pub fn install_update(&mut self) -> Vec<Command> {
        let Stage::Downloaded(update) = &self.updates.stage else {
            return Vec::new();
        };
        let update = update.clone();
        let request = self.ids.request();
        self.updates.failure = None;
        self.updates.stage = Stage::Installing { request, update };
        vec![Command::InstallUpdate { request }]
    }

    /// "Skip this version": remembered in the config file.
    pub fn skip_update(&mut self) -> Vec<Command> {
        let Some(available) = self.updates.available.take() else {
            return Vec::new();
        };
        self.updates.stage = Stage::Offered;
        self.updates.failure = None;
        self.updates.skipped = Some(available.version.clone());
        let value = SettingValue::Text(available.version);
        vec![self.save_general(SKIPPED_UPDATE_KEY, value)]
    }

    /// "Later": quiet until the next start, or until asked by hand.
    pub fn put_update_off(&mut self) {
        let available = self.updates.available.as_ref();
        self.updates.put_off = available.map(|available| available.version.clone());
    }

    /// True when `request` was the install, which then ends here.
    pub(super) fn update_completed(&mut self, of: RequestId) -> bool {
        if !matches!(self.updates.stage, Stage::Installing { request, .. } if request == of) {
            return false;
        }
        let available = self.updates.available.as_ref();
        self.updates.installed = available.map(|available| available.install);
        true
    }

    /// True when `request` was one of these.
    pub(super) fn update_failed(&mut self, of: RequestId, error: &ErrorInfo) -> bool {
        let message = crate::i18n::error_message(error);
        if let Some(by_hand) = self.end_check(of) {
            // @NOTE: a check nobody asked for fails without a word.
            if by_hand {
                self.updates.answer = Some(CheckAnswer::Failed(message));
                self.updates.to_show = true;
            }
            return true;
        }
        match &self.updates.stage {
            Stage::Downloading { request, .. } if *request == of => {
                self.download_failed(of, error, message);
                true
            }
            Stage::Installing { request, update } if *request == of => {
                let gone = matches!(
                    error.kind,
                    ErrorKind::Update(UpdateProblem::NothingToInstall | UpdateProblem::NotVerified)
                );
                self.updates.stage = match gone {
                    true => Stage::Offered,
                    false => Stage::Downloaded(update.clone()),
                };
                self.updates.failure = Some(message);
                self.updates.to_show = true;
                true
            }
            _ => false,
        }
    }

    fn download_failed(&mut self, request: RequestId, error: &ErrorInfo, message: String) {
        self.updates.stage = Stage::Offered;
        if error.kind == ErrorKind::Update(UpdateProblem::Cancelled) {
            self.updates.ended = Some((request, DownloadEnd::Cancelled));
            return;
        }
        self.updates.ended = Some((request, DownloadEnd::Failed(message.clone())));
        self.updates.failure = Some(message);
        self.updates.put_off = None;
    }

    /// What would be cut off by closing the window, one sentence for each kind.
    pub fn running_work(&self) -> Vec<String> {
        let exports: Vec<String> = self
            .exports
            .jobs()
            .iter()
            .filter(|job| job.is_active())
            .map(|job| {
                let name = job.path.file_name().unwrap_or(job.path.as_os_str());
                name.to_string_lossy().into_owned()
            })
            .collect();
        let runs = self
            .tabs
            .iter()
            .filter(|tab| tab.activity.request().is_some())
            .count();
        let mut sentences = Vec::new();
        if !exports.is_empty() {
            let files = exports.join(", ");
            sentences.push(tr!("update.running_export", files = files));
        }
        if runs > 0 {
            sentences.push(tr_count!("update.running_queries", runs));
        }
        sentences
    }
}
