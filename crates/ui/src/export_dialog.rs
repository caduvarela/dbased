//! The export dialog (docs/PROJECT.md 3.3, 25.3): format, destination, options, and what the
//! user must accept before the statement runs again.

mod options;
mod statement;

use std::{
    cell::Cell,
    path::{Path, PathBuf},
};

use dbased_commands::{BrowseId, ConnectionId, RequestId, ResultId};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription,
    UniformListScrollHandle, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
    button::ButtonVariants as _,
    h_flex,
    input::{InputEvent, InputState},
    v_flex,
};

use crate::{
    client::CommandSink,
    environment, modal,
    state::{Delimiter, ExportForm, ExportKind, ResultOrigin, UiState, with_extension},
};
use statement::{PREVIEW_ROWS, Statement};

const DIALOG_WIDTH: f32 = 520.0;
/// The most rows of the open statement, fewer in a low window.
const OPEN_ROWS: usize = 10;
const MIN_OPEN_ROWS: usize = 3;
/// What the dialog takes besides the statement, so its buttons stay on screen.
const HEIGHT_AROUND_STATEMENT: f32 = 500.0;

/// What the dialog exports.
enum Source {
    /// The statement of a result, which runs again.
    Statement(ResultOrigin),
    /// The rows of a table tab, with its filter. Only reads.
    Table {
        browse: BrowseId,
        connection: ConnectionId,
        columns: u32,
    },
}

impl Source {
    fn connection(&self) -> ConnectionId {
        match self {
            Self::Statement(origin) => origin.connection,
            Self::Table { connection, .. } => *connection,
        }
    }
}

pub struct ExportDialog {
    state: Entity<UiState>,
    sink: CommandSink,
    source: Source,
    /// The result being exported, when it is one the Core holds.
    result: Option<ResultId>,
    form: ExportForm,
    path: Entity<InputState>,
    table: Entity<InputState>,
    /// A name the user typed is never replaced by the looked up one.
    table_typed: bool,
    lookup: Option<RequestId>,
    statement: Option<Statement>,
    statement_open: bool,
    statement_scroll: UniformListScrollHandle,
    /// The last path the native prompt returned; it already asked about replacing it.
    picked: Option<PathBuf>,
    error: Option<String>,
    /// Non-empty while waiting for the user to accept these.
    risks: Vec<&'static str>,
    /// Where the focus goes when something must be accepted.
    cancel_focus: FocusHandle,
    _subscriptions: [Subscription; 3],
}

pub fn open(
    state: Entity<UiState>,
    sink: CommandSink,
    origin: ResultOrigin,
    result: Option<ResultId>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ExportDialog> {
    let source = Source::Statement(origin);
    show(state, sink, source, result, window, cx)
}

/// The same dialog for the rows of a table tab.
pub fn open_table(
    state: Entity<UiState>,
    sink: CommandSink,
    browse: BrowseId,
    window: &mut Window,
    cx: &mut App,
) -> Option<Entity<ExportDialog>> {
    let model = state.read(cx).browse(browse)?;
    let columns = u32::try_from(model.info.as_ref()?.columns.len()).ok()?;
    let source = Source::Table {
        browse,
        connection: model.connection,
        columns,
    };
    let dialog = show(state.clone(), sink, source, None, window, cx);
    let table = &state.read(cx).browse(browse)?.table;
    let typable = !table.schema.contains('.') && !table.name.contains('.');
    if typable {
        let name = format!("{}.{}", table.schema, table.name);
        dialog.update(cx, |dialog, cx| {
            dialog
                .table
                .update(cx, |input, cx| input.set_value(name, window, cx));
        });
    }
    Some(dialog)
}

fn show(
    state: Entity<UiState>,
    sink: CommandSink,
    source: Source,
    result: Option<ResultId>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ExportDialog> {
    let dialog = cx.new(|cx| ExportDialog::new(state, sink, source, result, window, cx));
    let content = dialog.clone();
    let on_ok = dialog.clone();
    let initial_focus = Cell::new(true);
    modal::open(window, cx, move |shell, window, cx| {
        if initial_focus.replace(false) {
            content.update(cx, |dialog, cx| dialog.focus(window, cx));
        }
        let on_ok = on_ok.clone();
        // @NOTE: the footer stays put while the body scrolls, so the buttons never leave.
        let footer = content.update(cx, |dialog, cx| dialog.render_footer(window, cx));
        shell
            .title(crate::i18n::text("export.title"))
            .w(px(DIALOG_WIDTH))
            .overlay_closable(false)
            .on_ok(move |_, window, cx| on_ok.update(cx, |dialog, cx| dialog.submit(window, cx)))
            .child(content.clone())
            .footer(footer)
    });
    dialog
}

pub(crate) fn default_directory() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

fn default_file_name(kind: ExportKind) -> String {
    format!("export.{}", kind.extension())
}

impl ExportDialog {
    fn new(
        state: Entity<UiState>,
        sink: CommandSink,
        source: Source,
        result: Option<ResultId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let kind = state.read(cx).export_format;
        let suggested = default_directory().join(default_file_name(kind));
        let mut form = ExportForm::new(suggested.display().to_string());
        form.kind = kind;
        let value = form.path.clone();
        let path = cx.new(|cx| InputState::new(window, cx).default_value(value));
        let table = cx.new(|cx| InputState::new(window, cx));
        let subscriptions = [
            cx.subscribe_in(&path, window, |dialog, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    dialog.edited(cx);
                }
            }),
            cx.subscribe_in(&table, window, |dialog, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    dialog.table_typed = true;
                    dialog.edited(cx);
                }
            }),
            cx.observe_in(&state, window, |dialog, _, window, cx| {
                dialog.fill_table(window, cx);
            }),
        ];
        let columns = statement::columns_that_fit(window, cx);
        let (statement, statement_open) = match &source {
            Source::Statement(origin) => {
                // @NOTE: where this is the question before a write, the whole text starts
                // open.
                let asks = state
                    .read(cx)
                    .write_needs_confirmation(origin.connection, &origin.sql);
                (Some(Statement::new(origin.sql.clone(), columns)), asks)
            }
            Source::Table { .. } => (None, false),
        };
        let mut dialog = Self {
            state,
            sink,
            source,
            result,
            form,
            path,
            table,
            table_typed: false,
            lookup: None,
            statement,
            statement_open,
            statement_scroll: UniformListScrollHandle::new(),
            picked: None,
            error: None,
            risks: Vec::new(),
            cancel_focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        dialog.look_up_table(cx);
        dialog
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.path.update(cx, |input, cx| input.focus(window, cx));
    }

    fn statement(&self) -> Option<&Statement> {
        self.statement.as_ref()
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
        form.table = self.table.read(cx).value().to_string();
        form
    }

    pub fn set_kind(&mut self, kind: ExportKind, window: &mut Window, cx: &mut Context<Self>) {
        if kind == self.form.kind {
            return;
        }
        self.form.kind = kind;
        let path = self.path.read(cx).value().to_string();
        if let Some(renamed) = with_extension(&path, kind).filter(|renamed| *renamed != path) {
            // @NOTE: the prompt asked about the file of the old name only.
            self.picked = None;
            self.path
                .update(cx, |input, cx| input.set_value(renamed, window, cx));
        }
        self.edited(cx);
        self.look_up_table(cx);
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

    fn show_statement(&mut self, cx: &mut Context<Self>) {
        self.statement_open = true;
        cx.notify();
    }

    /// Asks once which table an `INSERT` would write into.
    fn look_up_table(&mut self, cx: &mut Context<Self>) {
        if self.form.kind != ExportKind::SqlInsert || self.lookup.is_some() {
            return;
        }
        let Some(result) = self.result else {
            return;
        };
        let sink = self.sink.clone();
        self.lookup = Some(self.state.update(cx, |state, cx| {
            let (request, command) = state.ask_source_table(result);
            if let Err(failure) = sink.send(command) {
                state.end_table_lookup(request);
                state.send_failed(failure);
                cx.notify();
            }
            request
        }));
    }

    fn fill_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let untouched = !self.table_typed && self.table.read(cx).value().is_empty();
        let found = self
            .lookup
            .filter(|_| untouched)
            .and_then(|request| self.state.read(cx).source_table(request))
            .flatten()
            .map(str::to_string);
        if let Some(name) = found {
            self.table
                .update(cx, |input, cx| input.set_value(name, window, cx));
        }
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
            .map_or_else(|| default_file_name(self.form.kind), str::to_string);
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
        // @NOTE: a pending confirmation is accepted only by its own button.
        if !self.risks.is_empty() {
            return false;
        }
        let form = self.collect(cx);
        if form.table_problem().is_some() {
            cx.notify();
            return false;
        }
        let target = match form.target() {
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
        self.risks = match &self.source {
            Source::Statement(origin) => self.state.read(cx).export_risks(origin, replaces_file),
            Source::Table { .. } if replaces_file => vec![crate::i18n::text("export.replaces")],
            Source::Table { .. } => Vec::new(),
        };
        if !self.risks.is_empty() {
            self.error = None;
            // @NOTE: the button that accepts appears where Export was, so the focus goes to
            // Cancel and a second Enter or Space cannot accept.
            self.cancel_focus.focus(window, cx);
            cx.notify();
            return false;
        }
        self.start(form, target, false, cx);
        true
    }

    /// The user accepted the risks shown. True once the dialog can close.
    pub fn confirm(&mut self, cx: &mut Context<Self>) -> bool {
        if self.risks.is_empty() {
            return false;
        }
        let form = self.collect(cx);
        let (None, Ok(target)) = (form.table_problem(), form.target()) else {
            return false;
        };
        let confirmed = self.asks_to_write(cx);
        self.start(form, target, confirmed, cx);
        true
    }

    /// Whether running the statement again needs the user's agreement to write.
    fn asks_to_write(&self, cx: &App) -> bool {
        match &self.source {
            Source::Statement(origin) => self
                .state
                .read(cx)
                .write_needs_confirmation(origin.connection, &origin.sql),
            Source::Table { .. } => false,
        }
    }

    fn start(
        &mut self,
        form: ExportForm,
        target: PathBuf,
        confirmed: bool,
        cx: &mut Context<Self>,
    ) {
        let source = match &self.source {
            Source::Statement(origin) => Ok(origin.clone()),
            Source::Table {
                browse, columns, ..
            } => Err((*browse, *columns)),
        };
        let sink = self.sink.clone();
        let result = self.result;
        self.state.update(cx, |state, cx| {
            let remember = state.remember_export_format(form.kind);
            if let Some(Err(failure)) = remember.map(|command| sink.send(command)) {
                state.send_failed(failure);
            }
            let columns = result
                .and_then(|result| state.result(result))
                .and_then(|result| u32::try_from(result.columns.len()).ok());
            let (request, command) = match source {
                Ok(origin) => {
                    let format = form.format(columns);
                    state.start_export(origin, target, format, confirmed)
                }
                Err((browse, columns)) => {
                    let format = form.format(Some(columns));
                    state.start_table_export(browse, target, format)
                }
            };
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
    pub fn table_input(&self) -> &Entity<InputState> {
        &self.table
    }

    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    #[cfg(test)]
    pub fn risks(&self) -> &[&'static str] {
        &self.risks
    }

    fn render_statement(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let statement = self.statement()?;
        let connections = &self.state.read(cx).connections;
        let heading = connections
            .get(self.source.connection())
            .map(|connection| environment::connection_heading(connection, cx));
        let connection = connections.name(self.source.connection());
        let long = statement.rows() > PREVIEW_ROWS;
        let text = if self.statement_open {
            let spare = window.viewport_size().height - px(HEIGHT_AROUND_STATEMENT);
            let fitting = (spare / statement::row_height(window)).max(0.0) as usize;
            statement::scrolling(
                statement,
                fitting.clamp(MIN_OPEN_ROWS, OPEN_ROWS),
                &self.statement_scroll,
                window,
                cx,
            )
        } else {
            statement::preview(statement, window, cx)
        };
        let block = v_flex()
            .gap_1()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .children(heading.map(|heading| heading.text_color(cx.theme().foreground)))
            .child(SharedString::from(tr!(
                "export.statement",
                connection = connection
            )))
            .child(text.debug_selector(|| "statement-text".to_string()))
            .children(long.then(|| self.render_line_count(cx)))
            .into_any_element();
        Some(block)
    }

    /// "3,214 lines", with the way to see them all while they are not.
    fn render_line_count(&self, cx: &mut Context<Self>) -> AnyElement {
        let lines = self.statement().map_or(0, Statement::lines) as u64;
        let count = tr_count!("export.lines", lines);
        let show = (!self.statement_open).then(|| {
            div().debug_selector(|| "show-statement".to_string()).child(
                crate::focus::button("show-statement", cx)
                    .label(crate::i18n::text("export.show_all"))
                    .link()
                    .xsmall()
                    .on_click(cx.listener(|dialog, _, _, cx| dialog.show_statement(cx))),
            )
        });
        h_flex()
            .gap_1()
            .items_center()
            .text_xs()
            .child(SharedString::from(count))
            .children(show.map(|show| h_flex().gap_1().child("·").child(show)))
            .into_any_element()
    }

    /// What stands in the way, and the buttons.
    fn render_footer(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let waits = self.collect(cx).table_problem().is_some();
        let accept = if self.risks.is_empty() {
            div().debug_selector(|| "start-export".to_string()).child(
                crate::focus::button("start-export", cx)
                    .label(crate::i18n::text("common.export"))
                    .primary()
                    .small()
                    .disabled(waits)
                    .on_click(cx.listener(|dialog, _, window, cx| {
                        if dialog.submit(window, cx) {
                            window.close_dialog(cx);
                        }
                    })),
            )
        } else {
            let anyway = crate::focus::button("confirm-export", cx)
                .label(crate::i18n::text("export.anyway"))
                .danger()
                .small()
                .on_click(cx.listener(|dialog, _, window, cx| {
                    if dialog.confirm(cx) {
                        window.close_dialog(cx);
                    }
                }));
            modal::no_enter(anyway).debug_selector(|| "confirm-export".to_string())
        };
        let buttons = h_flex()
            .justify_end()
            .gap_2()
            .pt_2()
            .child(crate::focus::marked(
                crate::focus::button("close-export", cx)
                    .label(crate::i18n::text("common.cancel"))
                    .outline()
                    .small()
                    .track_focus(&self.cancel_focus)
                    .on_click(|_, window, cx| window.close_dialog(cx)),
                &self.cancel_focus,
                window,
                cx,
            ))
            .child(accept);
        let warning = cx.theme().warning;
        let danger = cx.theme().danger;
        v_flex()
            .w_full()
            .gap_1()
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
            .into_any_element()
    }
}

impl Render for ExportDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = self.collect(cx);
        let format = self.render_format(cx);
        let destination = self.render_destination(cx);
        let options = self.render_options(&form, cx);
        let statement = self.render_statement(window, cx);
        modal::answer_from_fields(v_flex())
            .gap_2()
            .child(format)
            .child(destination)
            .child(options)
            .children(statement)
    }
}
