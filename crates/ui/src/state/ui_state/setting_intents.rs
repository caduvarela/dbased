use dbased_commands::{Command, LimitKey, Limits, RequestId, SettingValue, SettingsTable};

use super::UiState;
use crate::settings::Setting;

/// Settings are applied by the view at once; the Core writes them (docs/PROJECT.md 5.2).
impl UiState {
    pub fn save_setting(&mut self, setting: Setting) -> Command {
        let request = self.ids.request();
        self.setting_saves.insert(request);
        let (table, key, value) = setting.entry();
        Command::SaveSetting {
            request,
            table,
            key: key.to_string(),
            value,
        }
    }

    /// A value of `[general]` that `Setting`, being `Copy`, cannot carry.
    pub fn save_text_setting(&mut self, key: &str, value: String) -> Command {
        let request = self.ids.request();
        self.setting_saves.insert(request);
        Command::SaveSetting {
            request,
            table: SettingsTable::General,
            key: key.to_string(),
            value: SettingValue::Text(value),
        }
    }

    pub fn save_limits(&mut self, changes: Vec<(LimitKey, u64)>) -> Command {
        let request = self.ids.request();
        self.setting_saves.insert(request);
        Command::SetLimits { request, changes }
    }

    /// A failure to count shows as a setting that was not saved.
    pub fn count_history_over(&mut self, limits: Limits) -> (RequestId, Command) {
        let request = self.ids.request();
        self.setting_saves.insert(request);
        (request, Command::CountHistoryOverLimits { request, limits })
    }

    pub fn end_history_count(&mut self, request: RequestId) {
        self.setting_saves.remove(&request);
    }

    /// True when `request` was saving a setting, which then ends here.
    pub(super) fn end_setting_save(&mut self, request: RequestId) -> bool {
        self.setting_saves.remove(&request)
    }
}
