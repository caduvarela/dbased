//! The settings (docs/PROJECT.md 6.4): few options, each applied and saved as it is picked.
//! The upstream `setting` page brings a sidebar and a search box, too much for this list.

use gpui::{
    App, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonGroup},
    h_flex,
    switch::Switch,
    v_flex,
};
use gpui_kit_assets::IconName;

use crate::{
    history_dialog::texts,
    settings::{EDITOR_FONT_SIZES, InterfaceSize, Language, Setting, Settings},
    state::HistoryModel,
    theme::ThemeChoice,
    toolbar,
    workspace::Workspace,
};

const WIDTH: f32 = 520.0;

pub struct SettingsDialog {
    workspace: Entity<Workspace>,
    _observe_workspace: Subscription,
}

pub fn open(workspace: Entity<Workspace>, window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|cx| SettingsDialog {
        _observe_workspace: cx.observe(&workspace, |_, _, cx| cx.notify()),
        workspace,
    });
    window.open_dialog(cx, move |shell, _, _| {
        shell
            .title(crate::i18n::text("settings.title"))
            .w(px(WIDTH))
            .child(dialog.clone())
    });
}

impl SettingsDialog {
    fn change(&mut self, setting: Setting, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace.update(cx, |workspace, cx| {
            workspace.change_setting(setting, window, cx);
        });
    }

    /// One button per choice, the current one pressed.
    fn choices<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        choices: &[(T, &'static str)],
        current: T,
        setting: fn(T) -> Setting,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<T> {
        let values: Vec<T> = choices.iter().map(|(value, _)| *value).collect();
        let buttons = choices.iter().enumerate().map(|(index, (value, label))| {
            Button::new(index)
                .label(SharedString::from(*label))
                .selected(*value == current)
        });
        let group = ButtonGroup::new(id)
            .outline()
            .small()
            .children(buttons)
            .on_click(
                cx.listener(move |dialog, selected: &Vec<usize>, window, cx| {
                    if let Some(value) = selected.first().and_then(|index| values.get(*index)) {
                        dialog.change(setting(*value), window, cx);
                    }
                }),
            );
        toolbar::tagged(id, group)
    }

    fn font_size_stepper(&self, size: u16, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let step = |id: &'static str, icon: IconName, next: u16| {
            toolbar::tagged(
                id,
                Button::new(id)
                    .icon(icon)
                    .outline()
                    .small()
                    .disabled(!EDITOR_FONT_SIZES.contains(&next))
                    .on_click(cx.listener(move |dialog, _, window, cx| {
                        dialog.change(Setting::EditorFontSize(next), window, cx);
                    })),
            )
        };
        h_flex()
            .gap_2()
            .items_center()
            .child(step(
                "font-smaller",
                IconName::Minus,
                size.saturating_sub(1),
            ))
            .child(
                div()
                    .w_12()
                    .flex()
                    .justify_center()
                    .child(format!("{size} px")),
            )
            .child(step("font-larger", IconName::Plus, size + 1))
    }
}

impl SettingsDialog {
    /// Kept by the Core, which also deletes the files when it is turned off.
    fn restore_session_row(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let saving = self.workspace.read(cx).session_saving();
        let switch = Switch::new("settings-restore-session")
            .checked(saving)
            .on_click(cx.listener(|dialog, enabled: &bool, window, cx| {
                let enabled = *enabled;
                dialog.workspace.update(cx, |workspace, cx| {
                    workspace.ask_to_set_session_saving(enabled, window, cx);
                });
            }));
        v_flex()
            .gap_1()
            .child(section(crate::i18n::text("settings.session"), cx))
            .child(row(
                crate::i18n::text("settings.restore_session"),
                toolbar::tagged("settings-restore-session", switch),
            ))
    }
}

impl SettingsDialog {
    fn indentation_rows(
        &self,
        settings: Settings,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let sizes = [(2, "2"), (3, "3"), (4, "4"), (8, "8")];
        let tab_size = self.choices(
            "settings-tab-size",
            &sizes,
            settings.tab_size,
            Setting::TabSize,
            cx,
        );
        let adapt = Switch::new("settings-adapt-indentation")
            .checked(settings.adapt_indentation)
            .on_click(cx.listener(|dialog, adapt: &bool, window, cx| {
                dialog.change(Setting::AdaptIndentation(*adapt), window, cx);
            }));
        v_flex()
            .gap_3()
            .child(section(crate::i18n::text("settings.editor"), cx))
            .child(row(crate::i18n::text("settings.tab_size"), tab_size))
            .child(row(
                crate::i18n::text("settings.adapt_indentation"),
                toolbar::tagged("settings-adapt-indentation", adapt),
            ))
    }

    /// The Core writes the setting and deletes the entries (docs/PROJECT.md 20.5).
    fn history_rows(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let history = self.workspace.read(cx).history(cx);
        let keeping = history.keeping();
        let problems = history_problems(history);
        let switch = Switch::new("settings-keep-history")
            .checked(keeping)
            .on_click(cx.listener(|dialog, enabled: &bool, window, cx| {
                let enabled = *enabled;
                dialog.workspace.update(cx, |workspace, cx| {
                    workspace.ask_to_set_history_keeping(enabled, window, cx);
                });
            }));
        let clear = Button::new("settings-clear-history")
            .label(crate::i18n::text("history.clear"))
            .outline()
            .small()
            .on_click(cx.listener(|dialog, _, window, cx| {
                dialog.workspace.update(cx, |workspace, cx| {
                    workspace.ask_to_clear_history(window, cx);
                });
            }));
        let limits = div()
            .flex_1()
            .min_w_0()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(crate::i18n::text("settings.history_limits"));
        let warning = cx.theme().warning;
        v_flex()
            .gap_1()
            .child(section(crate::i18n::text("settings.history"), cx))
            .child(row(
                crate::i18n::text("settings.keep_history"),
                toolbar::tagged("settings-keep-history", switch),
            ))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_4()
                    .child(limits)
                    .child(toolbar::tagged("settings-clear-history", clear)),
            )
            .children(problems.into_iter().map(|problem| {
                div()
                    .debug_selector(|| "settings-history-problem".to_string())
                    .text_xs()
                    .text_color(warning)
                    .child(SharedString::from(problem))
            }))
    }
}

/// Why entries that should be gone are still there.
fn history_problems(history: &HistoryModel) -> Vec<String> {
    let failure = history.change_failure().map(crate::i18n::error_message);
    let leftover = history.leftover().map(texts::leftover);
    failure.into_iter().chain(leftover).collect()
}

fn section(title: &'static str, cx: &App) -> Div {
    div()
        .pt_2()
        .pb_1()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .border_b_1()
        .border_color(cx.theme().border)
        .child(title)
}

fn row(label: &'static str, control: impl IntoElement) -> Div {
    h_flex()
        .justify_between()
        .items_center()
        .gap_4()
        .child(div().child(label))
        .child(control)
}

impl Render for SettingsDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.workspace.read(cx).settings();
        let languages = Language::ALL.map(|language| (language, language.label()));
        let language = self.choices(
            "settings-language",
            &languages,
            settings.language,
            Setting::Language,
            cx,
        );
        let themes = ThemeChoice::ALL.map(|choice| (choice, choice.label()));
        let sizes = InterfaceSize::ALL.map(|size| (size, size.label()));
        let theme = self.choices(
            "settings-theme",
            &themes,
            settings.theme,
            Setting::Theme,
            cx,
        );
        let interface = self.choices(
            "settings-interface-size",
            &sizes,
            settings.interface_size,
            Setting::InterfaceSize,
            cx,
        );
        let editor_font = self.font_size_stepper(settings.editor_font_size, cx);
        let restore_session = self.restore_session_row(cx);
        let history = self.history_rows(cx);
        let indentation = self.indentation_rows(settings, cx);
        v_flex()
            .gap_3()
            .text_sm()
            .child(row(crate::i18n::text("settings.language"), language))
            .child(section(crate::i18n::text("settings.appearance"), cx))
            .child(row(crate::i18n::text("settings.theme"), theme))
            .child(row(crate::i18n::text("settings.interface_size"), interface))
            .child(row(
                crate::i18n::text("settings.editor_font_size"),
                editor_font,
            ))
            .child(indentation)
            .child(restore_session)
            .child(history)
    }
}
