//! What an import would do, the choices for each connection, and what was done.

use std::path::{Path, PathBuf};

use dbased_commands::{
    ConnectionSettings, Endpoint, ImportAction, ImportCounts, ImportFound, ImportInvalid,
    ImportWarning, PathProblem, PlannedConnection, RequestId,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, ListAlignment, ListSizingBehavior, ListState, ParentElement as _,
    PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, list, px,
};
use gpui_component::{
    ActiveTheme as _, WindowExt as _, h_flex, radio::Radio, scroll::ScrollableElement as _, v_flex,
};

use super::{
    MAX_LIST_HEIGHT, ShareContent, close_button, footer, line, list_frame, list_height, moved,
    open_dialog, primary_button,
};
use crate::{
    client::{self, CommandSink},
    state::{ImportChoices, ShareReply, UiState, allowed_actions, kind_label},
    toolbar,
};

/// A guess at a row not yet drawn, for the scrollbar.
const ROW_HEIGHT_GUESS: f32 = 96.0;
/// The most folder names the dialog spells out.
const NAMED_FOLDERS: usize = 8;

pub struct ImportShareDialog {
    state: Entity<UiState>,
    sink: CommandSink,
    path: PathBuf,
    /// `None` while the file is read, and when it cannot be.
    choices: Option<ImportChoices>,
    done: Option<ImportCounts>,
    /// Waiting for the Core to read or to write.
    waiting: bool,
    /// The plan on screen replaced the one the user agreed to.
    changed: bool,
    error: Option<String>,
    request: Option<RequestId>,
    highlighted: usize,
    list: ListState,
    list_focus: FocusHandle,
    close_focus: FocusHandle,
    _observe_state: Subscription,
}

/// Asks for the file, and opens the dialog on it.
pub fn start_import(state: Entity<UiState>, sink: CommandSink, window: &mut Window, cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: None,
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(answer) = picked.await else {
                return;
            };
            cx.update(|window, cx| match answer {
                Ok(paths) => {
                    let path = paths.and_then(|paths| paths.into_iter().next());
                    // @NOTE: something else may have opened while the chooser was up.
                    if let Some(path) = path.filter(|_| !window.has_active_dialog(cx)) {
                        open_import(state, sink, path, window, cx);
                    }
                }
                Err(error) => state.update(cx, |state, cx| {
                    state.raise_notice(tr!("share.no_chooser", reason = error));
                    cx.notify();
                }),
            })
            .ok();
        })
        .detach();
}

/// The dialog on a file already picked.
pub fn open_import(
    state: Entity<UiState>,
    sink: CommandSink,
    path: PathBuf,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ImportShareDialog> {
    let dialog = cx.new(|cx| ImportShareDialog::new(state, sink, path, window, cx));
    open_dialog(dialog.clone(), window, cx);
    dialog
}

impl ImportShareDialog {
    fn new(
        state: Entity<UiState>,
        sink: CommandSink,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe_state = cx.observe_in(&state, window, |dialog, _, window, cx| {
            dialog.state_changed(window, cx);
        });
        cx.on_release(|dialog, cx| {
            let Some(request) = dialog.request else {
                return;
            };
            dialog
                .state
                .update(cx, |state, _| state.share.forget(request));
        })
        .detach();
        let mut dialog = Self {
            state,
            sink,
            path,
            choices: None,
            done: None,
            waiting: false,
            changed: false,
            error: None,
            request: None,
            highlighted: 0,
            list: ListState::new(0, ListAlignment::Top, px(MAX_LIST_HEIGHT)),
            list_focus: cx.focus_handle().tab_stop(true),
            close_focus: cx.focus_handle().tab_stop(true),
            _observe_state: observe_state,
        };
        dialog.read_file(cx);
        dialog
    }

    fn read_file(&mut self, cx: &mut Context<Self>) {
        let path = self.path.clone();
        let command = self
            .state
            .update(cx, |state, _| state.read_connections_file(path));
        self.request = self.state.read(cx).share.awaited();
        self.waiting = true;
        client::dispatch(&self.sink, &self.state, vec![command], cx);
    }

    fn state_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.read(cx).share.has_reply() {
            return;
        }
        let Some(reply) = self.state.update(cx, |state, _| state.share.take()) else {
            return;
        };
        self.waiting = false;
        match reply {
            ShareReply::Plan(plan) => {
                // @NOTE: a second plan comes in place of the import it no longer allows.
                self.changed = self.choices.is_some();
                self.error = None;
                let count = plan.connections.len();
                self.choices = Some(ImportChoices::new(*plan));
                self.highlighted = 0;
                self.list
                    .reset_with_uniform_height(count, px(ROW_HEIGHT_GUESS));
                self.list_focus.focus(window, cx);
            }
            ShareReply::Imported(counts) => {
                self.done = Some(counts);
                self.close_focus.focus(window, cx);
            }
            ShareReply::Failed(error) => {
                self.error = Some(crate::i18n::error_message(&error));
                if self.choices.is_none() {
                    self.close_focus.focus(window, cx);
                }
            }
            ShareReply::Exported => {}
        }
        cx.notify();
    }

    fn can_import(&self) -> bool {
        let changes = self.choices.as_ref();
        !self.waiting
            && self.done.is_none()
            && changes.is_some_and(ImportChoices::changes_something)
    }

    /// Nothing is left to choose: it was imported, or the file cannot be read.
    fn is_finished(&self) -> bool {
        self.done.is_some() || (self.choices.is_none() && self.error.is_some())
    }

    pub fn import(&mut self, cx: &mut Context<Self>) {
        if !self.can_import() {
            return;
        }
        let Some(choices) = &self.choices else {
            return;
        };
        let (path, plan) = (self.path.clone(), choices.id());
        let actions = choices.actions().to_vec();
        let command = self
            .state
            .update(cx, |state, _| state.import_connections(path, plan, actions));
        self.request = self.state.read(cx).share.awaited();
        self.waiting = true;
        self.changed = false;
        self.error = None;
        client::dispatch(&self.sink, &self.state, vec![command], cx);
        cx.notify();
    }

    fn change(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut ImportChoices),
    ) {
        if self.waiting {
            return;
        }
        let Some(choices) = &mut self.choices else {
            return;
        };
        change(choices);
        self.highlighted = index;
        // @NOTE: a choice can add or take away a line of the row.
        self.list.remeasure_items(index..index + 1);
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(choices) = &self.choices else {
            return;
        };
        let count = choices.plan().connections.len();
        let index = self.highlighted;
        match event.keystroke.key.as_str() {
            "space" | "right" => self.change(index, cx, |choices| choices.step(index, true)),
            "left" => self.change(index, cx, |choices| choices.step(index, false)),
            key => {
                let Some(row) = moved(key, index, count) else {
                    return;
                };
                self.highlighted = row;
                // @NOTE: rows not yet drawn have only a guessed height, so revealing the
                // last one can stop short of it.
                if row + 1 == count {
                    self.list.scroll_to_end();
                } else {
                    self.list.scroll_to_reveal_item(row);
                }
                cx.notify();
            }
        }
        cx.stop_propagation();
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(choices) = &self.choices else {
            return div().into_any_element();
        };
        let Some(connection) = choices.plan().connections.get(index) else {
            return div().into_any_element();
        };
        let muted = cx.theme().muted_foreground;
        let chosen = choices.action(index);
        let row = v_flex()
            .id(("import-row", index))
            .debug_selector(move || format!("import-row-{index}"))
            .w_full()
            .px_3()
            .py_2()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .text_sm()
            .on_click(cx.listener(move |dialog, _, window, cx| {
                dialog.highlighted = index;
                dialog.list_focus.focus(window, cx);
                cx.notify();
            }));
        let row = if index == self.highlighted {
            row.bg(cx.theme().list_active)
        } else {
            row
        };
        row.child(heading(connection, muted))
            .children(
                settings_of(&connection.found)
                    .map(|settings| line(destination(settings)).text_xs().text_color(muted)),
            )
            .child(line(found_text(&connection.found)).text_xs())
            .children(self.render_choices(index, connection, chosen, cx))
            .children(notes(&connection.found, chosen, cx))
            .into_any_element()
    }

    fn render_choices(
        &self,
        index: usize,
        connection: &PlannedConnection,
        chosen: ImportAction,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let allowed = allowed_actions(&connection.found);
        if allowed.is_empty() {
            return None;
        }
        let radios = allowed.iter().enumerate().map(|(position, action)| {
            let action = *action;
            let selector = choice_selector(index, action);
            let radio = Radio::new(("import-choice", index * 3 + position))
                .label(choice_label(&connection.found, action))
                .checked(action == chosen)
                .tab_stop(false)
                .on_click(cx.listener(move |dialog, _, window, cx| {
                    dialog.change(index, cx, |choices| choices.choose(index, action));
                    dialog.list_focus.focus(window, cx);
                }));
            div().debug_selector(move || selector.clone()).child(radio)
        });
        Some(h_flex().flex_wrap().gap_x_4().gap_y_1().children(radios))
    }

    fn render_plan(&self, choices: &ImportChoices, window: &Window, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let plan = choices.plan();
        let file = line(self.path.display().to_string())
            .truncate()
            .text_xs()
            .text_color(muted);
        let changed = self.changed.then(|| {
            line(crate::i18n::text("share.changed"))
                .debug_selector(|| "share-changed".to_string())
                .text_color(cx.theme().warning)
        });
        let ignored = (plan.unknown_keys > 0).then(|| {
            line(tr_count!("share.unknown_keys", plan.unknown_keys))
                .debug_selector(|| "share-unknown-keys".to_string())
                .text_color(muted)
        });
        let folders = (!choices.new_folders().is_empty()).then(|| {
            line(folders_text(choices.new_folders()))
                .debug_selector(|| "share-new-folders".to_string())
        });
        let rows: AnyElement = if plan.connections.is_empty() {
            line(crate::i18n::text("share.no_connections")).into_any_element()
        } else {
            self.render_list(window, cx)
        };
        v_flex()
            .gap_2()
            .text_sm()
            .child(file)
            .children(changed)
            .child(rows)
            .children(folders)
            .children(ignored)
            .child(summary(choices, muted))
    }

    fn render_list(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let dialog = cx.entity();
        let rows = list(self.list.clone(), move |index, _, cx| {
            dialog.update(cx, |dialog, cx| dialog.render_row(index, cx))
        })
        .with_sizing_behavior(ListSizingBehavior::Infer)
        .max_h(list_height(window))
        .w_full();
        list_frame(&self.list_focus, window, cx)
            .on_key_down(cx.listener(Self::on_key))
            .child(div().relative().child(rows).vertical_scrollbar(&self.list))
            .into_any_element()
    }
}

fn settings_of(found: &ImportFound) -> Option<&ConnectionSettings> {
    match found {
        ImportFound::New { settings, .. }
        | ImportFound::Same { settings }
        | ImportFound::NameTaken { settings, .. } => Some(settings),
        ImportFound::Invalid(_) => None,
    }
}

fn heading(connection: &PlannedConnection, muted: gpui::Hsla) -> Div {
    let kind =
        settings_of(&connection.found).map(|settings| kind_label(settings.kind()).to_string());
    let folder = connection.folder.clone();
    let beside: Vec<String> = folder.into_iter().chain(kind).collect();
    h_flex()
        .gap_2()
        .items_baseline()
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(SharedString::from(connection.name.clone())),
        )
        .child(
            line(beside.join(" · "))
                .flex_shrink_0()
                .text_xs()
                .text_color(muted),
        )
}

/// Where the connection leads.
fn destination(settings: &ConnectionSettings) -> String {
    let server = match &settings.endpoint {
        Endpoint::File(file) => return Path::display(&file.path).to_string(),
        Endpoint::Server(server) => server,
    };
    let address = format!(
        "{}@{}:{}/{}",
        server.user, server.host, server.port, server.database
    );
    let Some(tunnel) = &server.ssh else {
        return address;
    };
    let through = tr!("share.via_ssh", host = tunnel.host);
    format!("{address} · {through}")
}

fn found_text(found: &ImportFound) -> String {
    match found {
        ImportFound::New { .. } => tr!("share.found_new"),
        ImportFound::Same { .. } => tr!("share.found_same"),
        ImportFound::NameTaken { .. } => tr!("share.found_taken"),
        ImportFound::Invalid(reason) => {
            let reason = invalid_text(reason);
            tr!("share.found_invalid", reason = reason)
        }
    }
}

fn invalid_text(reason: &ImportInvalid) -> String {
    match reason {
        ImportInvalid::Missing { field } => tr!("share.missing", field = field),
        ImportInvalid::BadValue { field } => tr!("share.bad_value", field = field),
        ImportInvalid::UnknownFolder { name } => tr!("share.unknown_folder", name = name),
        ImportInvalid::Path(problem) => {
            let key = match problem {
                PathProblem::Empty => "share.path_empty",
                PathProblem::NotUtf8 => "share.path_not_utf8",
                PathProblem::InMemory => "share.path_in_memory",
                PathProblem::Uri => "share.path_uri",
                PathProblem::Relative => "share.path_relative",
            };
            crate::i18n::text(key).to_string()
        }
    }
}

fn choice_label(found: &ImportFound, action: ImportAction) -> String {
    match (action, found) {
        (ImportAction::Skip, _) => tr!("share.skip"),
        (ImportAction::Replace, _) => tr!("share.replace"),
        (ImportAction::Add, ImportFound::Same { .. }) => tr!("share.add_copy"),
        (ImportAction::Add, ImportFound::NameTaken { renamed, .. }) => {
            tr!("share.add_as", name = renamed)
        }
        (ImportAction::Add, _) => tr!("share.add"),
    }
}

fn choice_selector(index: usize, action: ImportAction) -> String {
    let action = match action {
        ImportAction::Add => "add",
        ImportAction::Skip => "skip",
        ImportAction::Replace => "replace",
    };
    format!("import-choice-{index}-{action}")
}

/// Looser settings, and what replacing would forget.
fn notes(found: &ImportFound, chosen: ImportAction, cx: &App) -> Vec<Div> {
    let (warnings, forgets) = match found {
        ImportFound::New { warnings, .. } => (warnings.as_slice(), false),
        ImportFound::NameTaken {
            warnings,
            forgets_secrets,
            ..
        } => (warnings.as_slice(), *forgets_secrets),
        ImportFound::Same { .. } | ImportFound::Invalid(_) => (&[][..], false),
    };
    let warnings = warnings.iter().map(|warning| {
        let key = match warning {
            ImportWarning::WeakTls => "share.weak_tls",
            ImportWarning::WritesNotConfirmed => "share.writes_not_confirmed",
        };
        line(crate::i18n::text(key))
            .text_xs()
            .text_color(cx.theme().warning)
    });
    let forgets = forgets.then(|| {
        let key = if chosen == ImportAction::Replace {
            "share.asked_again"
        } else {
            "share.asked_again_if_replaced"
        };
        line(crate::i18n::text(key)).text_xs()
    });
    warnings.chain(forgets).collect()
}

fn folders_text(folders: &[String]) -> String {
    let named = folders.len().min(NAMED_FOLDERS);
    let names = folders[..named].join(", ");
    let rest = folders.len() - named;
    if rest == 0 {
        tr!("share.new_folders", names = names)
    } else {
        tr!("share.new_folders_and_more", names = names, count = rest)
    }
}

fn summary(choices: &ImportChoices, muted: gpui::Hsla) -> Div {
    let counts = choices.counts();
    let text = tr!(
        "share.summary",
        added = counts.added,
        replaced = counts.replaced,
        skipped = counts.skipped
    );
    let invalid = (choices.invalid() > 0).then(|| {
        line(tr_count!("share.invalid", choices.invalid()))
            .text_xs()
            .text_color(muted)
    });
    v_flex()
        .child(line(text).debug_selector(|| "share-summary".to_string()))
        .children(invalid)
}

impl ShareContent for ImportShareDialog {
    fn title(&self) -> &'static str {
        crate::i18n::text("share.import_title")
    }

    fn first_focus(&self) -> FocusHandle {
        // @NOTE: the Core can answer before the dialog is first drawn.
        if self.is_finished() {
            self.close_focus.clone()
        } else {
            self.list_focus.clone()
        }
    }

    fn submit(&mut self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.done.is_some() {
            return true;
        }
        self.import(cx);
        false
    }

    fn render_footer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let buttons = if self.is_finished() {
            let close = crate::i18n::text("share.close");
            vec![close_button(close, &self.close_focus, window, cx)]
        } else {
            let cancel = crate::i18n::text("common.cancel");
            let label = crate::i18n::text("share.import_button");
            let import = primary_button("share-import", label, !self.can_import(), cx)
                .on_click(cx.listener(|dialog, _, _, cx| dialog.import(cx)));
            vec![
                close_button(cancel, &self.close_focus, window, cx),
                toolbar::tagged("share-import", import).into_any_element(),
            ]
        };
        footer(self.error.as_deref(), buttons, cx)
    }
}

impl Render for ImportShareDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(counts) = self.done {
            let message = tr!(
                "share.imported",
                added = counts.added,
                replaced = counts.replaced,
                skipped = counts.skipped
            );
            let done = line(message).debug_selector(|| "share-done".to_string());
            return v_flex().text_sm().child(done);
        }
        if let Some(choices) = self.choices.take() {
            let plan = self.render_plan(&choices, window, cx);
            self.choices = Some(choices);
            return plan;
        }
        // @NOTE: keeps the focus of the dialog, and Escape, while there is no list yet.
        let reading = self.waiting.then(|| {
            line(crate::i18n::text("share.reading")).debug_selector(|| "share-reading".to_string())
        });
        v_flex()
            .text_sm()
            .track_focus(&self.list_focus)
            .children(reading)
    }
}
