//! New versions of DBased (docs/PROJECT.md 33.5): the one question before the first check,
//! the timer of the next ones, the notice and what it opens. Nothing here is a dialog unless
//! closing the window would lose something.

use std::{cell::Cell, rc::Rc, time::Duration};

use dbased_commands::{Command, InstallKind, LimitKey, UpdateStep};
use gpui::{
    AnyElement, App, ClipboardItem, Context, Div, FocusHandle, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Task, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};

use super::{Workspace, background_list::progress_text};
use crate::{
    actions::{CloseUpdateNotice, UPDATE_CONTEXT},
    discard_alert, look,
    state::{
        Departure, format_bytes,
        updates::{CheckAnswer, Consent, Stage},
    },
    toolbar,
};

const PANEL_WIDTH: f32 = 480.0;
const NOTES_HEIGHT: f32 = 220.0;
const HOUR: Duration = Duration::from_secs(60 * 60);

/// What the workspace keeps of updates, apart from the model.
#[derive(Default)]
pub(super) struct Updates {
    /// The checks after the first, with the hours between them.
    timer: Option<(u64, Task<()>)>,
    pub(super) panel: Option<OpenPanel>,
    /// The window is to be handed to the installer once the last save is done.
    install_on_close: bool,
    /// Read by the binary after the window is gone.
    relaunch: Rc<Cell<bool>>,
}

pub(super) struct OpenPanel {
    pub(super) focus: FocusHandle,
    previous: Option<FocusHandle>,
}

impl Workspace {
    /// The flag raised when the app is to start again once it has ended.
    pub fn set_relaunch_flag(&mut self, flag: Rc<Cell<bool>>) {
        self.updates.relaunch = flag;
    }

    /// Follows the state: checks when allowed, shows answers and leaves after an install.
    pub(super) fn sync_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.schedule_update_checks(cx);
        let (installed, to_show) = self.state.update(cx, |state, _| {
            let installed = state.updates.installed.take();
            let to_show = std::mem::take(&mut state.updates.to_show);
            (installed, to_show)
        });
        if let Some(installed) = installed {
            // @NOTE: the installer opens DBased itself; a replaced binary needs us to.
            self.updates.relaunch.set(installed == InstallKind::TarGz);
            window.remove_window();
            return;
        }
        if window.has_active_dialog(cx) {
            self.close_update_panel(false, window, cx);
            return;
        }
        if to_show {
            self.open_update_panel(window, cx);
        }
    }

    pub(super) fn schedule_update_checks(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        if state.updates.consent != Consent::Allowed {
            self.updates.timer = None;
            return;
        }
        let checked = state.updates.checked;
        let hours = state.limits.get(LimitKey::UpdateCheckHours).max(1);
        let scheduled = self.updates.timer.as_ref().map(|(hours, _)| *hours);
        if scheduled != Some(hours) {
            let wait = HOUR.saturating_mul(u32::try_from(hours).unwrap_or(u32::MAX));
            let timer = cx.spawn(async move |workspace, cx| {
                loop {
                    cx.background_executor().timer(wait).await;
                    let asked =
                        workspace.update(cx, |workspace, cx| workspace.check_for_update(false, cx));
                    if asked.is_err() {
                        return;
                    }
                }
            });
            self.updates.timer = Some((hours, timer));
        }
        if !checked {
            self.check_for_update(false, cx);
        }
    }

    pub fn check_for_update(&mut self, by_hand: bool, cx: &mut Context<Self>) {
        self.update_intent(cx, |state| state.check_for_update(by_hand));
    }

    /// "Check for updates": the panel says it is looking, then what it found.
    pub(crate) fn check_for_update_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.check_for_update(true, cx);
        if !window.has_active_dialog(cx) {
            self.open_update_panel(window, cx);
        }
    }

    pub(crate) fn allow_update_checks(&mut self, allowed: bool, cx: &mut Context<Self>) {
        self.update_intent(cx, |state| state.allow_update_checks(allowed));
    }

    fn update_intent(
        &mut self,
        cx: &mut Context<Self>,
        intent: impl FnOnce(&mut crate::state::UiState) -> Vec<Command>,
    ) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            intent(state)
        });
        self.dispatch(commands, cx);
    }

    pub(super) fn open_update_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.updates.panel.is_some() {
            return;
        }
        self.close_background(false, window, cx);
        let focus = cx.focus_handle();
        let previous = window.focused(cx);
        focus.focus(window, cx);
        self.updates.panel = Some(OpenPanel { focus, previous });
        cx.notify();
    }

    pub(super) fn close_update_panel(
        &mut self,
        restore_focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.updates.panel.take() else {
            return;
        };
        if restore_focus {
            let previous = panel.previous.unwrap_or_else(|| self.focus_handle.clone());
            previous.focus(window, cx);
        }
        self.state
            .update(cx, |state, _| state.updates.answer = None);
        cx.notify();
    }

    fn put_update_off(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.put_update_off();
            cx.notify();
        });
        self.close_update_panel(true, window, cx);
    }

    fn skip_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.update_intent(cx, |state| state.skip_update());
        self.close_update_panel(true, window, cx);
    }

    /// Closing for an update follows the rules of quitting (Part 18), and also names what
    /// runs.
    pub(super) fn ask_to_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking_to_quit || self.is_saving_to_quit() {
            return;
        }
        self.flush_zoom_save(cx);
        self.commit_open_edits(None, window, cx);
        self.close_update_panel(true, window, cx);
        let state = self.state.read(cx);
        let mut at_risk = state.work_at_risk(None);
        let running = state.running_work();
        at_risk.unsaved_texts = self.texts_lost_by_quitting(cx);
        if at_risk.is_empty() && running.is_empty() {
            self.save_and_install(window, cx);
            return;
        }
        self.asking_to_quit = true;
        if at_risk.open_transactions > 0 {
            self.ask_to_leave(Departure::Update, window, cx);
            return;
        }
        let mut sentences = vec![at_risk.consequence()];
        sentences.extend(running);
        sentences.retain(|sentence| !sentence.is_empty());
        let (confirmed, closed) = (cx.weak_entity(), cx.weak_entity());
        discard_alert::confirm_then(
            crate::i18n::text("update.restart_title"),
            sentences.join(" "),
            crate::i18n::text("update.restart"),
            move |window, cx| {
                confirmed
                    .update(cx, |workspace, cx| workspace.save_and_install(window, cx))
                    .ok();
            },
            move |cx| {
                closed
                    .update(cx, |workspace, _| workspace.asking_to_quit = false)
                    .ok();
            },
            window,
            cx,
        );
    }

    /// The last save, then the installer: only once everything was agreed to.
    pub(super) fn save_and_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.updates.install_on_close = true;
        if self.save_before_closing(window, cx) {
            self.leave_window(window, cx);
        }
    }

    /// The user chose to stay, so a later quit is only a quit.
    pub(super) fn forget_install(&mut self) {
        self.updates.install_on_close = false;
    }

    /// Closes the window, or starts the install that closes it.
    pub(super) fn leave_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.updates.install_on_close) {
            self.update_intent(cx, |state| state.install_update());
            return;
        }
        window.remove_window();
    }

    /// The question of the first start, above the status bar.
    pub(super) fn render_update_question(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.state.read(cx).updates.consent != Consent::Unanswered {
            return None;
        }
        let answer = |id: &'static str, label: &'static str, allowed: bool| {
            let button = crate::focus::button(id, cx)
                .label(label)
                .xsmall()
                .outline()
                .on_click(cx.listener(move |workspace, _, _, cx| {
                    workspace.allow_update_checks(allowed, cx);
                }));
            toolbar::tagged(id, button)
        };
        let yes = answer("update-allow", crate::i18n::text("update.accept"), true);
        let no = answer("update-decline", crate::i18n::text("update.decline"), false);
        let strip = h_flex()
            .debug_selector(|| "update-question".to_string())
            .w_full()
            .flex_shrink_0()
            .flex_wrap()
            .px_3()
            .py_1()
            .gap_3()
            .items_center()
            .text_xs()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary)
            .child(crate::i18n::text("update.question"))
            .child(yes)
            .child(no)
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(crate::i18n::text("update.what_is_sent")),
            );
        Some(strip.into_any_element())
    }

    /// The small text of the status bar, there only when there is a version to speak of.
    pub(super) fn render_update_text(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let updates = &self.state.read(cx).updates;
        let version = updates.announced()?.to_string();
        let text = match updates.stage {
            Stage::Offered => tr!("update.available", version = version),
            Stage::Downloading { .. } => tr!("update.downloading", version = version),
            Stage::Downloaded(_) => tr!("update.ready", version = version),
            Stage::Installing { .. } => tr!("update.installing", version = version),
        };
        let button = crate::focus::button("update-text", cx)
            .label(text)
            .xsmall()
            .ghost()
            .on_click(cx.listener(|workspace, _, window, cx| {
                workspace.open_update_panel(window, cx);
            }));
        Some(toolbar::tagged("update-text", button).into_any_element())
    }

    /// What the notice opens, over the panels and above the status bar.
    pub(super) fn render_update_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let focus = self.updates.panel.as_ref()?.focus.clone();
        let updates = &self.state.read(cx).updates;
        let (found, answer) = (updates.available.is_some(), updates.answer.clone());
        let looking = updates.checking.is_some();
        let content = match answer {
            _ if found => self.render_found(cx),
            Some(answer) => self.render_answer(answer, cx),
            None => self.render_looking(looking, cx),
        };
        let panel = v_flex()
            .id("update-panel")
            .debug_selector(|| "update-panel".to_string())
            .key_context(UPDATE_CONTEXT)
            .track_focus(&focus)
            .on_action(cx.listener(|workspace, _: &CloseUpdateNotice, window, cx| {
                workspace.close_update_panel(true, window, cx);
            }))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(PANEL_WIDTH))
            .max_w_full()
            .p_3()
            .gap_2()
            .text_sm()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .shadow_md()
            .child(content);
        let bottom = look::sizes(cx).status_bar + px(4.0);
        let layer = div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|workspace, _, window, cx| {
                    workspace.close_update_panel(true, window, cx);
                }),
            )
            .child(div().absolute().left(px(12.0)).bottom(bottom).child(panel));
        Some(layer.into_any_element())
    }

    fn render_looking(&self, looking: bool, cx: &mut Context<Self>) -> Div {
        let text = match looking {
            true => crate::i18n::text("update.checking"),
            false => crate::i18n::text("update.nothing_new"),
        };
        v_flex()
            .gap_2()
            .child(text)
            .child(buttons().child(self.close_button(cx)))
    }

    fn render_answer(&self, answer: CheckAnswer, cx: &mut Context<Self>) -> Div {
        let (text, failed) = match answer {
            CheckAnswer::Newest => {
                let version = env!("CARGO_PKG_VERSION");
                (tr!("update.newest", version = version), false)
            }
            CheckAnswer::Failed(reason) => (tr!("update.check_failed", reason = reason), true),
        };
        let again = failed.then(|| {
            let button = action_button("update-check-again", "update.try_again", cx)
                .outline()
                .on_click(cx.listener(|workspace, _, _, cx| {
                    workspace.check_for_update(true, cx);
                }));
            toolbar::tagged("update-check-again", button)
        });
        v_flex()
            .gap_2()
            .child(
                div()
                    .debug_selector(|| "update-answer".to_string())
                    .child(SharedString::from(text)),
            )
            .child(buttons().children(again).child(self.close_button(cx)))
    }

    fn render_found(&self, cx: &mut Context<Self>) -> Div {
        let updates = &self.state.read(cx).updates;
        let Some(available) = &updates.available else {
            return div();
        };
        let (version, notes) = (available.version.clone(), available.notes.clone());
        let failure = updates.failure.clone();
        let title = tr!("update.title", version = version);
        let notes = (!notes.trim().is_empty()).then(|| {
            div()
                .id("update-notes")
                .debug_selector(|| "update-notes".to_string())
                .max_h(px(NOTES_HEIGHT))
                .overflow_y_scroll()
                .p_2()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().border)
                .text_xs()
                .child(SharedString::from(notes))
        });
        let failure = failure.map(|failure| {
            div()
                .debug_selector(|| "update-failure".to_string())
                .text_color(cx.theme().danger)
                .child(SharedString::from(failure))
        });
        v_flex()
            .gap_2()
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
            .children(notes)
            .children(failure)
            .child(self.render_stage(cx))
    }

    /// What can be done now, which depends on how far the version has got.
    fn render_stage(&self, cx: &mut Context<Self>) -> Div {
        let updates = &self.state.read(cx).updates;
        match updates.stage.clone() {
            Stage::Offered => self.render_offer(cx),
            Stage::Downloading { bytes, total, .. } => {
                let cancel = action_button("update-cancel", "common.cancel", cx)
                    .outline()
                    .on_click(cx.listener(|workspace, _, _, cx| {
                        workspace.update_intent(cx, |state| state.cancel_download());
                    }));
                v_flex()
                    .gap_2()
                    .child(SharedString::from(progress_text(bytes, total)))
                    .child(
                        buttons()
                            .child(toolbar::tagged("update-cancel", cancel))
                            .child(self.close_button(cx)),
                    )
            }
            Stage::Downloaded(update) => self.render_downloaded(update.next, update.file, cx),
            Stage::Installing { .. } => div().child(crate::i18n::text("update.starting")),
        }
    }

    fn render_offer(&self, cx: &mut Context<Self>) -> Div {
        let updates = &self.state.read(cx).updates;
        let Some(available) = &updates.available else {
            return div();
        };
        let page = available.page.clone();
        let download = available.bytes.map(|bytes| {
            let size = format_bytes(bytes);
            let button = crate::focus::button("update-download", cx)
                .label(tr!("update.download", size = size))
                .small()
                .primary()
                .on_click(cx.listener(|workspace, _, _, cx| {
                    workspace.update_intent(cx, |state| state.download_update());
                }));
            toolbar::tagged("update-download", button)
        });
        let by_page = download.is_none().then(|| {
            div()
                .debug_selector(|| "update-by-page".to_string())
                .text_color(cx.theme().muted_foreground)
                .child(crate::i18n::text("update.by_page"))
        });
        let open = action_button("update-page", "update.open_page", cx)
            .on_click(move |_, _, cx| cx.open_url(&page));
        let open = match download.is_none() {
            true => open.primary(),
            false => open.outline(),
        };
        let skip = action_button("update-skip", "update.skip", cx)
            .ghost()
            .on_click(cx.listener(|workspace, _, window, cx| {
                workspace.skip_update(window, cx);
            }));
        v_flex().gap_2().children(by_page).child(
            buttons()
                .children(download)
                .child(toolbar::tagged("update-page", open))
                .child(toolbar::tagged("update-skip", skip))
                .child(self.later_button(cx)),
        )
    }

    fn render_downloaded(
        &self,
        next: UpdateStep,
        file: std::path::PathBuf,
        cx: &mut Context<Self>,
    ) -> Div {
        match next {
            UpdateStep::Restart => {
                let restart = action_button("update-restart", "update.restart", cx)
                    .primary()
                    .on_click(cx.listener(|workspace, _, window, cx| {
                        workspace.ask_to_install(window, cx);
                    }));
                v_flex().gap_2().child(
                    buttons()
                        .child(toolbar::tagged("update-restart", restart))
                        .child(self.later_button(cx)),
                )
            }
            UpdateStep::ShowInFolder => {
                let path = file.display().to_string();
                let show = action_button("update-show", "update.show_in_folder", cx)
                    .primary()
                    .on_click(move |_, _, cx| cx.reveal_path(&file));
                v_flex()
                    .gap_2()
                    .child(tr!("update.downloaded_to", path = path))
                    .child(
                        buttons()
                            .child(toolbar::tagged("update-show", show))
                            .child(self.later_button(cx)),
                    )
            }
            UpdateStep::RunCommand { command } => self.render_command(command, file, cx),
        }
    }

    /// A package: DBased never asks for the administrator's password.
    fn render_command(
        &self,
        command: String,
        file: std::path::PathBuf,
        cx: &mut Context<Self>,
    ) -> Div {
        let shown = SharedString::from(command.clone());
        let copy = action_button("update-copy", "update.copy", cx)
            .primary()
            .on_click(move |_, _, cx: &mut App| {
                cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
            });
        let open = action_button("update-open", "update.open_file", cx)
            .outline()
            .on_click(move |_, _, cx| cx.open_with_system(&file));
        v_flex()
            .gap_2()
            .child(crate::i18n::text("update.run_command"))
            .child(
                div()
                    .debug_selector(|| "update-command".to_string())
                    .p_2()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().secondary)
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_xs()
                    .child(shown),
            )
            .child(
                buttons()
                    .child(toolbar::tagged("update-copy", copy))
                    .child(toolbar::tagged("update-open", open))
                    .child(self.later_button(cx)),
            )
    }

    fn later_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let later = action_button("update-later", "update.later", cx)
            .ghost()
            .on_click(cx.listener(|workspace, _, window, cx| {
                workspace.put_update_off(window, cx);
            }));
        toolbar::tagged("update-later", later)
    }

    fn close_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let close = action_button("update-close", "common.close", cx)
            .ghost()
            .on_click(cx.listener(|workspace, _, window, cx| {
                workspace.close_update_panel(true, window, cx);
            }));
        toolbar::tagged("update-close", close)
    }
}

fn action_button(id: &'static str, label: &'static str, cx: &App) -> Button {
    crate::focus::button(id, cx)
        .label(crate::i18n::text(label))
        .small()
}

fn buttons() -> Div {
    h_flex().gap_2().flex_wrap().justify_end()
}

#[cfg(test)]
impl Workspace {
    pub fn update_panel_open(&self) -> bool {
        self.updates.panel.is_some()
    }

    pub fn relaunch_asked(&self) -> bool {
        self.updates.relaunch.get()
    }
}
