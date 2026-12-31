//! Fake settings: they are only remembered.

use super::{FakeCore, failed};
use crate::{ErrorKind, Event, RequestId, SettingValue, SettingsTable};

#[derive(Default)]
pub(super) struct SettingStore {
    saved: Vec<(SettingsTable, String, SettingValue)>,
    pub(super) refuses: bool,
}

impl FakeCore {
    /// Refuses every `SaveSetting`, as a full disk would.
    pub fn with_failing_settings() -> Self {
        let mut core = Self::new();
        core.settings.refuses = true;
        core
    }

    /// The last value of each key, in the order first saved.
    pub fn saved_settings(&self) -> &[(SettingsTable, String, SettingValue)] {
        &self.settings.saved
    }

    pub(super) fn save_setting(
        &mut self,
        request: RequestId,
        table: SettingsTable,
        key: String,
        value: SettingValue,
    ) -> Vec<Event> {
        if self.settings.refuses {
            let message = "cannot write config";
            return vec![failed(request, ErrorKind::Storage, message)];
        }
        let known = self
            .settings
            .saved
            .iter_mut()
            .find(|(other_table, other_key, _)| *other_table == table && *other_key == key);
        match known {
            Some((_, _, old)) => *old = value,
            None => self.settings.saved.push((table, key, value)),
        }
        vec![Event::RequestCompleted { request }]
    }
}
