//! Applying and keeping the settings, and the dialogs about the application.

use gpui::{Context, Window, WindowAppearance};
use gpui_component::WindowExt as _;

use super::Workspace;
use crate::{
    settings::{Setting, Settings, SettingsStore},
    settings_dialog,
    theme::{self, ThemeChoice},
};

impl Workspace {
    pub fn settings(&self) -> Settings {
        self.settings
    }

    /// Applies what `store` holds and saves later changes there.
    pub fn use_store(&mut self, store: SettingsStore, window: &mut Window, cx: &mut Context<Self>) {
        let loaded = store.load();
        self.settings = loaded.settings;
        self.settings_store = Some(store);
        self.apply_settings(window.appearance(), cx);
        if let Some(problem) = loaded.problem {
            self.notify_user(format!("Settings were not loaded: {problem}"), cx);
        }
    }

    pub fn change_setting(
        &mut self,
        setting: Setting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.apply(setting);
        self.apply_settings(window.appearance(), cx);
        let Some(store) = &self.settings_store else {
            return;
        };
        if let Err(error) = store.save(setting) {
            self.notify_user(format!("The setting was not saved: {error}"), cx);
        }
    }

    pub fn choose_theme(
        &mut self,
        choice: ThemeChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_setting(Setting::Theme(choice), window, cx);
    }

    pub(crate) fn apply_settings(&mut self, system: WindowAppearance, cx: &mut Context<Self>) {
        theme::apply(self.settings, system, cx);
        cx.notify();
    }

    fn notify_user(&mut self, message: String, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.notice = Some(message);
            cx.notify();
        });
    }

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        settings_dialog::open(cx.entity(), window, cx);
    }

    pub(super) fn show_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.open_alert_dialog(cx, |alert, _, _| {
            alert.title("About DBased").description(concat!(
                "DBased ",
                env!("CARGO_PKG_VERSION"),
                ". A fast, predictable desktop SQL client."
            ))
        });
    }
}
