//! The CSV export dialog (docs/PROJECT.md 3.3): destination, options, and what the user
//! must accept before the statement runs again.

use std::{
    cell::Cell,
    path::{Path, PathBuf},
};

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};

use crate::{
    client::CommandSink,
    confirm_write, environment, modal,
    state::{Delimiter, ExportForm, ResultOrigin, UiState},
};

const DIALOG_WIDTH: f32 = 520.0;
const LABEL_WIDTH: f32 = 84.0;
const DEFAULT_FILE_NAME: &str = "export.csv";
const PREVIEW_CHARS: usize = 300;
const STATEMENT_HEIGHT: f32 = 200.0;

pub struct ExportDialog {
    state: Entity<UiState>,
    sink: CommandSink,
    origin: ResultOrigin,
    form: ExportForm,
    path: Entity<InputState>,
    /// The last path the native prompt returned; it already asked about replacing it.
    picked: Option<PathBuf>,
    error: Option<String>,
    /// Non-empty while waiting for the user to accept these.
    risks: Vec<&'static str>,
    /// Where the focus goes when a connection that confirms writes is asked about.
    cancel_focus: FocusHandle,
    _path_changes: Subscription,
}

pub fn open(
    state: Entity<UiState>,
    sink: CommandSink,
    origin: ResultOrigin,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ExportDialog> {
    let dialog = cx.new(|cx| ExportDialog::new(state, sink, origin, window, cx));
    let content = dialog.clone();
    let on_ok = dialog.clone();
    let initial_focus = Cell::new(true);
    modal::open(window, cx, move |shell, window, cx| {
        if initial_focus.replace(false) {
            content.update(cx, |dialog, cx| dialog.focus(window, cx));
        }
        let on_ok = on_ok.clone();
        shell
            .title(crate::i18n::text("export.title"))
            .w(px(DIALOG_WIDTH))
            .overlay_closable(false)
            .on_ok(move |_, window, cx| on_ok.update(cx, |dialog, cx| dialog.submit(window, cx)))
            .child(content.clone())
    });
    dialog
}

/// The start of the statement, enough to recognize it.
fn short_statement(sql: &str, cx: &App) -> AnyElement {
    let mut preview: String = sql.chars().take(PREVIEW_CHARS).collect();
    if preview.len() < sql.len() {
        preview.push('…');
    }
    div()
        .p_2()
        .text_xs()
        .font_family(cx.theme().mono_font_family.clone())
        .rounded(cx.theme().radius)
        .bg(cx.theme().muted)
        .max_h(px(96.0))
        .overflow_hidden()
        .child(SharedString::from(preview))
        .into_any_element()
}

pub(crate) fn default_directory() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

impl ExportDialog {
    fn new(
        state: Entity<UiState>,
        sink: CommandSink,
        origin: ResultOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let suggested = default_directory().join(DEFAULT_FILE_NAME);
        let form = ExportForm::new(suggested.display().to_string());
        let value = form.path.clone();
        let path = cx.new(|cx| InputState::new(window, cx).default_value(value));
        let path_changes =
            cx.subscribe_in(&path, window, |dialog, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    dialog.edited(cx);
                }
            });
        Self {
            state,
            sink,
            origin,
            form,
            path,
            picked: None,
            error: None,
            risks: Vec::new(),
            cancel_focus: cx.focus_handle(),
            _path_changes: path_changes,
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.path.update(cx, |input, cx| input.focus(window, cx));
    }

    /// A change makes an earlier error or pending confirmation stale.
    fn edited(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.risks.clear();
        cx.notify();
    }

    fn collect(&self, cx: &App) -> ExportForm {
        let mut form = self.form.clone();
        form.path = self.path.read(cx).value().to_string();
        form
    }

    pub fn set_delimiter(&mut self, delimiter: Delimiter, cx: &mut Context<Self>) {
        self.form.delimiter = delimiter;
        cx.notify();
    }

    pub fn set_header(&mut self, header: bool, cx: &mut Context<Self>) {
        self.form.header = header;
        cx.notify();
    }

    pub fn set_bom(&mut self, bom: bool, cx: &mut Context<Self>) {
        self.form.bom = bom;
        cx.notify();
    }

    /// Asks the platform where to save. The path stays editable if it has no prompt.
    pub fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = PathBuf::from(self.collect(cx).path);
        let directory = current
            .parent()
            .filter(|parent| parent.is_absolute())
            .map_or_else(default_directory, Path::to_path_buf);
        let name = current
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(DEFAULT_FILE_NAME)
            .to_string();
        let selection = cx.prompt_for_new_path(&directory, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = selection.await else {
                return;
            };
            this.update_in(cx, |dialog, window, cx| match answer {
                Ok(Some(path)) => dialog.pick(path, window, cx),
                Ok(None) => {}
                Err(error) => {
                    dialog.error = Some(tr!("export.no_file_chooser", reason = error));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn pick(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let text = path.display().to_string();
        self.picked = Some(path);
        self.path
            .update(cx, |input, cx| input.set_value(text, window, cx));
        self.edited(cx);
    }

    /// Starts the export, or asks for confirmation first. True once the dialog can close.
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // @NOTE: a pending confirmation is accepted only by its own button, not by Enter,
        // which closes the dialog from the focused Cancel.
        if !self.risks.is_empty() {
            return self.cancel_focus.is_focused(window);
        }
        let target = match self.collect(cx).target() {
            Ok(target) => target,
            Err(reason) => {
                self.error = Some(reason.to_string());
                cx.notify();
                return false;
            }
        };
        if target.is_dir() {
            self.error = Some(tr!("export.is_directory"));
            cx.notify();
            return false;
        }
        let replaces_file = target.exists() && self.picked.as_ref() != Some(&target);
        self.risks = self
            .state
            .read(cx)
            .export_risks(&self.origin, replaces_file);
        if !self.risks.is_empty() {
            self.error = None;
            // @NOTE: the button that accepts appears where Export was, so the focus goes to
            // Cancel and a second Enter or Space cannot accept.
            if self.asks_to_write(cx) {
                self.cancel_focus.focus(window, cx);
            }
            cx.notify();
            return false;
        }
        self.start(target, false, cx);
        true
    }

    /// The user accepted the risks shown. True once the dialog can close.
    pub fn confirm(&mut self, cx: &mut Context<Self>) -> bool {
        if self.risks.is_empty() {
            return false;
        }
        let Ok(target) = self.collect(cx).target() else {
            return false;
        };
        let confirmed = self.asks_to_write(cx);
        self.start(target, confirmed, cx);
        true
    }

    /// Whether running the statement again needs the user's agreement to write.
    fn asks_to_write(&self, cx: &App) -> bool {
        self.state
            .read(cx)
            .write_needs_confirmation(self.origin.connection, &self.origin.sql)
    }

    fn start(&mut self, target: PathBuf, confirmed: bool, cx: &mut Context<Self>) {
        let origin = self.origin.clone();
        let options = self.form.options();
        let sink = self.sink.clone();
        self.state.update(cx, |state, cx| {
            let (request, command) = state.start_export(origin, target, options, confirmed);
            if let Err(failure) = sink.send(command) {
                state
                    .exports
                    .failed(request, crate::i18n::text("export.not_sent"));
                state.send_failed(failure);
            }
            cx.notify();
        });
    }

    #[cfg(test)]
    pub fn path_input(&self) -> &Entity<InputState> {
        &self.path
    }

    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    #[cfg(test)]
    pub fn risks(&self) -> &[&'static str] {
        &self.risks
    }

    fn render_row(&self, label: &'static str, content: AnyElement) -> AnyElement {
        h_flex()
            .gap_2()
            .items_center()
            .child(
                div()
                    .w(px(LABEL_WIDTH))
                    .flex_shrink_0()
                    .text_sm()
                    .child(label),
            )
            .child(div().flex_1().min_w_0().child(content))
            .into_any_element()
    }

    fn render_destination(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .gap_2()
            .child(div().flex_1().child(Input::new(&self.path)))
            .child(
                div().debug_selector(|| "browse-export".to_string()).child(
                    Button::new("browse-export")
                        .label(crate::i18n::text("export.browse"))
                        .small()
                        .outline()
                        .on_click(cx.listener(|dialog, _, window, cx| dialog.browse(window, cx))),
                ),
            )
            .into_any_element()
    }

    fn render_delimiters(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut row = h_flex().gap_1();
        for (index, delimiter) in Delimiter::ALL.into_iter().enumerate() {
            let button = Button::new(("delimiter", index))
                .label(delimiter.label())
                .small()
                .on_click(cx.listener(move |dialog, _, _, cx| {
                    dialog.set_delimiter(delimiter, cx);
                }));
            let button = if delimiter == self.form.delimiter {
                button.primary()
            } else {
                button.outline()
            };
            row = row.child(button);
        }
        row.into_any_element()
    }

    fn render_checkboxes(&self, cx: &mut Context<Self>) -> AnyElement {
        let header = Checkbox::new("export-header")
            .label(crate::i18n::text("export.header"))
            .checked(self.form.header)
            .on_click(cx.listener(|dialog, checked: &bool, _, cx| {
                dialog.set_header(*checked, cx);
            }));
        let bom = Checkbox::new("export-bom")
            .label(crate::i18n::text("export.bom"))
            .checked(self.form.bom)
            .on_click(cx.listener(|dialog, checked: &bool, _, cx| {
                dialog.set_bom(*checked, cx);
            }));
        h_flex().gap_4().child(header).child(bom).into_any_element()
    }

    fn render_statement(&self, cx: &App) -> AnyElement {
        let connections = &self.state.read(cx).connections;
        let heading = connections
            .get(self.origin.connection)
            .map(|connection| environment::connection_heading(connection, cx));
        let connection = connections.name(self.origin.connection);
        // @NOTE: where this is the question before a write, the whole text is shown.
        let text = if self.asks_to_write(cx) {
            div()
                .id("export-statement")
                .max_h(px(STATEMENT_HEIGHT))
                .overflow_y_scroll()
                .child(confirm_write::statement_text(&self.origin.sql, cx))
                .into_any_element()
        } else {
            short_statement(&self.origin.sql, cx)
        };
        v_flex()
            .gap_1()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .children(heading.map(|heading| heading.text_color(cx.theme().foreground)))
            .child(SharedString::from(tr!(
                "export.statement",
                connection = connection
            )))
            .child(text)
            .into_any_element()
    }

    fn render_buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        let accept = if self.risks.is_empty() {
            div().debug_selector(|| "start-export".to_string()).child(
                Button::new("start-export")
                    .label(crate::i18n::text("common.export"))
                    .primary()
                    .small()
                    .on_click(cx.listener(|dialog, _, window, cx| {
                        if dialog.submit(window, cx) {
                            window.close_dialog(cx);
                        }
                    })),
            )
        } else {
            div().debug_selector(|| "confirm-export".to_string()).child(
                Button::new("confirm-export")
                    .label(crate::i18n::text("export.anyway"))
                    .danger()
                    .small()
                    .on_click(cx.listener(|dialog, _, window, cx| {
                        if dialog.confirm(cx) {
                            window.close_dialog(cx);
                        }
                    })),
            )
        };
        h_flex()
            .justify_end()
            .gap_2()
            .pt_2()
            .child(
                Button::new("close-export")
                    .label(crate::i18n::text("common.cancel"))
                    .outline()
                    .small()
                    .track_focus(&self.cancel_focus)
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .child(accept)
            .into_any_element()
    }
}

impl Render for ExportDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let statement = self.render_statement(cx);
        let destination = self.render_destination(cx);
        let delimiters = self.render_delimiters(cx);
        let checkboxes = self.render_checkboxes(cx);
        let buttons = self.render_buttons(cx);
        let warning = cx.theme().warning;
        let danger = cx.theme().danger;
        v_flex()
            .gap_2()
            .child(statement)
            .child(self.render_row(crate::i18n::text("export.file"), destination))
            .child(self.render_row(crate::i18n::text("export.delimiter"), delimiters))
            .child(self.render_row(crate::i18n::text("export.options"), checkboxes))
            .children(self.error.clone().map(|message| {
                div()
                    .text_sm()
                    .text_color(danger)
                    .child(SharedString::from(message))
            }))
            .children(
                self.risks
                    .iter()
                    .map(|risk| div().text_sm().text_color(warning).child(*risk)),
            )
            .child(buttons)
    }
}
