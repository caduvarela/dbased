//! Applying and keeping the settings, and the dialogs about the application.

use gpui::{Context, ParentElement as _, Window, WindowAppearance};
use gpui_component::{Sizable as _, WindowExt as _, button::Button, h_flex};

use super::Workspace;
use crate::{
    i18n, modal,
    settings::{Setting, Settings, SettingsStore},
    settings_dialog, share_dialog,
    startup::StartupNotice,
    theme::{self, ThemeChoice},
    toolbar,
};

impl Workspace {
    pub fn settings(&self) -> Settings {
        self.settings
    }

    /// Applies what the config file holds.
    pub fn load_settings(
        &mut self,
        store: &SettingsStore,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let loaded = store.load();
        self.settings = loaded.settings;
        self.limit_corrections = loaded.corrections;
        self.session.tracker.set_limits(loaded.limits);
        self.state.update(cx, |state, _| {
            state.export_format = loaded.export_format;
            state.query_folder = loaded.query_folder;
            state.history.set_keeping(loaded.keep_history);
            state.limits = loaded.limits;
            // @NOTE: a file that cannot be read cannot keep the answer either.
            if loaded.problem.is_none() {
                state.load_update_settings(loaded.check_updates, loaded.skipped_update);
            }
        });
        self.apply_settings(window.appearance(), cx);
        self.schedule_update_checks(cx);
        if let Some(problem) = loaded.problem {
            self.notify_user(tr!("settings.not_loaded", problem = problem), cx);
        }
    }

    pub fn show_startup_notices(
        &mut self,
        notices: &[StartupNotice],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if notices.is_empty() {
            return;
        }
        // @NOTE: without a config directory nothing has applied the language yet.
        self.apply_settings(window.appearance(), cx);
        let mut messages: Vec<String> = self.state.read(cx).notice.iter().cloned().collect();
        messages.extend(notices.iter().map(StartupNotice::message));
        self.notify_user(messages.join(" "), cx);
    }

    pub fn change_setting(
        &mut self,
        setting: Setting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.apply(setting);
        self.apply_settings(window.appearance(), cx);
        // @NOTE: a zoom still waiting would write its older size over this one.
        if matches!(setting, Setting::EditorFontSize(_)) {
            self.pending_zoom_save = None;
        }
        self.save_setting(setting, cx);
    }

    pub(super) fn save_setting(&mut self, setting: Setting, cx: &mut Context<Self>) {
        let command = self
            .state
            .update(cx, |state, _| state.save_setting(setting));
        self.dispatch(vec![command], cx);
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
        self.apply_language(cx);
        theme::apply(self.settings, system, cx);
        self.apply_indentation(cx);
        self.apply_format(cx);
        cx.notify();
    }

    fn apply_indentation(&mut self, cx: &mut Context<Self>) {
        let indentation = self.settings.indentation();
        self.state.update(cx, |state, cx| {
            if state.indentation != indentation {
                state.indentation = indentation;
                cx.notify();
            }
        });
    }

    // @NOTE: only the next "Format SQL" reads it, so nothing has to be drawn again.
    fn apply_format(&mut self, cx: &mut Context<Self>) {
        let format = self.settings.format;
        self.state.update(cx, |state, _| state.format = format);
    }

    /// Switches the texts, and writes again the ones that are kept rather than drawn.
    fn apply_language(&mut self, cx: &mut Context<Self>) {
        let locale = self.settings.language.locale();
        if locale == i18n::current() {
            return;
        }
        i18n::set_locale(locale);
        self.state.update(cx, |state, cx| {
            state.tabs.retitle();
            cx.notify();
        });
        super::install_native_menus(cx);
    }

    fn notify_user(&mut self, message: String, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.raise_notice(message);
            cx.notify();
        });
    }

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        settings_dialog::open(cx.entity(), window, cx);
    }

    pub(super) fn export_connections(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let (state, sink) = (self.state.clone(), self.sink.clone());
        share_dialog::open_export(state, sink, window, cx);
    }

    pub(super) fn import_connections(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let (state, sink) = (self.state.clone(), self.sink.clone());
        share_dialog::start_import(state, sink, window, cx);
    }

    pub(super) fn show_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = cx.weak_entity();
        modal::message(window, cx, move |alert, _, _| {
            let workspace = workspace.clone();
            let check = Button::new("about-check-updates")
                .label(crate::i18n::text("action.check_updates"))
                .outline()
                .small()
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let workspace = workspace.clone();
                    window.defer(cx, move |window, cx| {
                        workspace
                            .update(cx, |workspace, cx| {
                                workspace.check_for_update_now(window, cx);
                            })
                            .ok();
                    });
                });
            alert
                .title(crate::i18n::text("action.about"))
                .description(tr!("about.text", version = env!("CARGO_PKG_VERSION")))
                .child(h_flex().child(toolbar::tagged("about-check-updates", check)))
        });
    }
}
