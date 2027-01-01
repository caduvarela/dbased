//! The settings (docs/PROJECT.md 6.4): few options, each applied and saved as it is picked.
//! The upstream `setting` page brings a sidebar and a search box, too much for this list.

use std::cell::Cell;

use gpui::{
    App, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, WindowExt as _,
    button::{ButtonGroup, ButtonVariants as _},
    h_flex,
    switch::Switch,
    v_flex,
};
use gpui_kit_assets::IconName;

use crate::{
    history_dialog::texts,
    limits_page::LimitsPage,
    look::{Density, ValueColors},
    modal,
    settings::{EDITOR_FONT_SIZES, InterfaceSize, Language, Setting, Settings},
    state::{HistoryModel, updates::Consent},
    theme::ThemeChoice,
    toolbar,
    workspace::Workspace,
};

mod format;

const WIDTH: f32 = 520.0;
const LIMITS_WIDTH: f32 = 620.0;

pub struct SettingsDialog {
    workspace: Entity<Workspace>,
    /// Shown in place of the usual settings.
    limits: Option<Entity<LimitsPage>>,
    _observe_workspace: Subscription,
}

pub fn open(workspace: Entity<Workspace>, window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|cx| SettingsDialog {
        _observe_workspace: cx.observe(&workspace, |_, _, cx| cx.notify()),
        workspace,
        limits: None,
    });
    // @NOTE: no control is chosen on opening, so an Enter being typed changes no setting. The
    // library would give the focus to the first one.
    let body_focus = cx.focus_handle();
    let first_build = Cell::new(true);
    modal::open(window, cx, move |shell, window, cx| {
        modal::focus_on_open(&first_build, &body_focus, window, cx);
        let on_limits = dialog.read(cx).limits.is_some();
        let title = title(&dialog, on_limits, cx);
        let width = if on_limits { LIMITS_WIDTH } else { WIDTH };
        let closing = dialog.clone();
        shell
            .title(title)
            .w(px(width))
            // @NOTE: Enter in a field takes its value and must not close the dialog.
            .on_ok(move |_, _, _| !on_limits)
            .on_close(move |_, window, cx| {
                closing.update(cx, |dialog, cx| dialog.commit_limits(window, cx));
            })
            .child(div().track_focus(&body_focus).child(dialog.clone()))
    });
}

fn title(dialog: &Entity<SettingsDialog>, on_limits: bool, cx: &App) -> Div {
    if !on_limits {
        return div().child(crate::i18n::text("settings.title"));
    }
    let dialog = dialog.clone();
    let back = crate::focus::button("limits-back", cx)
        .icon(IconName::ChevronLeft)
        .ghost()
        .small()
        .tooltip(crate::i18n::text("limits.back"))
        .on_click(move |_, window, cx| {
            dialog.update(cx, |dialog, cx| dialog.close_limits(window, cx));
        });
    h_flex()
        .gap_2()
        .items_center()
        .child(toolbar::tagged("limits-back", back))
        .child(crate::i18n::text("limits.title"))
}

impl SettingsDialog {
    fn open_limits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.clone();
        self.limits = Some(cx.new(|cx| LimitsPage::new(workspace, window, cx)));
        cx.notify();
        window.refresh();
    }

    fn close_limits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_limits(window, cx);
        self.limits = None;
        cx.notify();
        window.refresh();
    }

    fn commit_limits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = &self.limits {
            page.update(cx, |page, cx| page.commit_all(window, cx));
        }
    }

    /// Where `Ctrl+S` writes a query that has no file yet (docs/PROJECT.md 32.7).
    fn query_rows(&self, settings: Settings, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ask = Switch::new("settings-ask-query-name")
            .checked(settings.ask_query_name)
            .on_click(cx.listener(|dialog, ask: &bool, window, cx| {
                dialog.change(Setting::AskQueryName(*ask), window, cx);
            }));
        let workspace = self.workspace.read(cx);
        let folder = workspace.query_folder(cx);
        let chosen = workspace.state().read(cx).query_folder.is_some();
        let folder = folder.map(|folder| folder.display().to_string());
        let choose = crate::focus::button("settings-query-folder", cx)
            .label(crate::i18n::text("settings.choose_folder"))
            .outline()
            .small()
            .on_click(cx.listener(|dialog, _, _, cx| {
                dialog
                    .workspace
                    .update(cx, |workspace, cx| workspace.choose_query_folder(cx));
            }));
        let reset = crate::focus::button("settings-query-folder-default", cx)
            .label(crate::i18n::text("settings.default_folder"))
            .ghost()
            .small()
            .on_click(cx.listener(|dialog, _, _, cx| {
                dialog
                    .workspace
                    .update(cx, |workspace, cx| workspace.set_query_folder(None, cx));
            }));
        let path = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(SharedString::from(folder.unwrap_or_default()));
        v_flex()
            .gap_1()
            .child(section(crate::i18n::text("settings.queries"), cx))
            .child(row(
                crate::i18n::text("settings.ask_query_name"),
                toolbar::tagged(
                    "settings-ask-query-name",
                    crate::focus::switch("settings-ask-query-name", ask),
                ),
            ))
            .child(row(
                crate::i18n::text("settings.query_folder"),
                h_flex()
                    .gap_2()
                    .children(
                        chosen.then(|| toolbar::tagged("settings-query-folder-default", reset)),
                    )
                    .child(toolbar::tagged("settings-query-folder", choose)),
            ))
            .child(path)
    }

    fn limits_row(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let open = crate::focus::button("settings-limits", cx)
            .label(crate::i18n::text("limits.open"))
            .outline()
            .small()
            .on_click(cx.listener(|dialog, _, window, cx| dialog.open_limits(window, cx)));
        v_flex()
            .gap_1()
            .child(section(crate::i18n::text("limits.title"), cx))
            .child(row(
                crate::i18n::text("limits.summary"),
                toolbar::tagged("settings-limits", open),
            ))
    }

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
            crate::focus::button(index, cx)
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
                crate::focus::button(id, cx)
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
                toolbar::tagged(
                    "settings-restore-session",
                    crate::focus::switch("settings-restore-session", switch),
                ),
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
                toolbar::tagged(
                    "settings-adapt-indentation",
                    crate::focus::switch("settings-adapt-indentation", adapt),
                ),
            ))
            .child(self.format_rows(settings, cx))
    }

    /// Whether new versions are asked for, and what that sends (docs/PROJECT.md 33.5).
    fn update_rows(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let allowed = self.workspace.read(cx).state().read(cx).updates.consent == Consent::Allowed;
        let switch = Switch::new("settings-check-updates")
            .checked(allowed)
            .on_click(cx.listener(|dialog, allowed: &bool, _, cx| {
                let allowed = *allowed;
                dialog.workspace.update(cx, |workspace, cx| {
                    workspace.allow_update_checks(allowed, cx);
                });
                cx.notify();
            }));
        let check = crate::focus::button("settings-check-now", cx)
            .label(crate::i18n::text("update.check_now"))
            .outline()
            .small()
            .on_click(cx.listener(|dialog, _, window, cx| {
                // @NOTE: the answer shows in the main window.
                window.close_dialog(cx);
                let workspace = dialog.workspace.clone();
                window.defer(cx, move |window, cx| {
                    workspace.update(cx, |workspace, cx| {
                        workspace.check_for_update_now(window, cx);
                    });
                });
            }));
        let sent = div()
            .flex_1()
            .min_w_0()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(crate::i18n::text("update.what_is_sent"));
        v_flex()
            .gap_1()
            .child(section(crate::i18n::text("update.section"), cx))
            .child(row(
                crate::i18n::text("update.check_daily"),
                toolbar::tagged(
                    "settings-check-updates",
                    crate::focus::switch("settings-check-updates", switch),
                ),
            ))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_4()
                    .child(sent)
                    .child(toolbar::tagged("settings-check-now", check)),
            )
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
        let clear = crate::focus::button("settings-clear-history", cx)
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
                toolbar::tagged(
                    "settings-keep-history",
                    crate::focus::switch("settings-keep-history", switch),
                ),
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
        if let Some(page) = &self.limits {
            return div().child(page.clone());
        }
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
        let densities = Density::ALL.map(|density| (density, density.label()));
        let density = self.choices(
            "settings-density",
            &densities,
            settings.density,
            Setting::Density,
            cx,
        );
        let colorings = ValueColors::ALL.map(|colors| (colors, colors.label()));
        let value_colors = self.choices(
            "settings-value-colors",
            &colorings,
            settings.value_colors,
            Setting::ValueColors,
            cx,
        );
        let editor_font = self.font_size_stepper(settings.editor_font_size, cx);
        let restore_session = self.restore_session_row(cx);
        let history = self.history_rows(cx);
        let indentation = self.indentation_rows(settings, cx);
        let queries = self.query_rows(settings, cx);
        let limits = self.limits_row(cx);
        let updates = self.update_rows(cx);
        let general = v_flex()
            .gap_3()
            .text_sm()
            .child(row(crate::i18n::text("settings.language"), language))
            .child(section(crate::i18n::text("settings.appearance"), cx))
            .child(row(crate::i18n::text("settings.theme"), theme))
            .child(row(crate::i18n::text("settings.interface_size"), interface))
            .child(row(crate::i18n::text("settings.density"), density))
            .child(row(
                crate::i18n::text("settings.value_colors"),
                value_colors,
            ))
            .child(row(
                crate::i18n::text("settings.editor_font_size"),
                editor_font,
            ))
            .child(indentation)
            .child(queries)
            .child(restore_session)
            .child(history)
            .child(updates)
            .child(limits);
        div().child(general)
    }
}
