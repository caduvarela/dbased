use dbased_commands::{Command, RequestId};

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

    /// True when `request` was saving a setting, which then ends here.
    pub(super) fn end_setting_save(&mut self, request: RequestId) -> bool {
        self.setting_saves.remove(&request)
    }
}
