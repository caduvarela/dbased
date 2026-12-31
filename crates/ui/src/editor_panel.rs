use std::sync::Arc;

use dbased_commands::{
    ConnectionId, ConnectionState, Environment, ExecuteTarget, SavedTabId, TabId,
};
use gpui::{
    Action, AnyElement, App, AppContext as _, ClickEvent, Context, Div, Entity, EventEmitter,
    FocusHandle, Focusable, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window,
    div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    dock::{BasePanel, Panel, PanelEvent, TabGroup},
    h_flex,
    input::{Editor, EditorState},
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};
use gpui_kit_assets::IconName;

use crate::{
    actions::SQL_EDITOR_CONTEXT,
    actions::{CancelExecution, NewTab, RunAll, RunCurrent},
    client::{self, CommandSink},
    colors::Palette,
    environment,
    icons::with_hint,
    look,
    moved_panel::Placed,
    registry::ActionId,
    state::{TabStatus, UiState, kind_label, state_label},
    toolbar,
};

mod cancel_wait;
mod error_underline;
mod format_command;
mod indentation;
mod line_commands;
mod line_edges;
mod new_line;
mod parameter_strip;
mod session_content;
mod statement_selection;
mod suggestions;
mod transaction_bar;
mod word_motion;

pub use line_commands::LineCommand;
pub use parameter_strip::entry_text;
pub use session_content::{EditorView, TabText};
pub use statement_selection::Step;

/// The connection dot colour, label and engine shown by the selector.
struct ConnectionRow {
    id: ConnectionId,
    /// The explorer folder it is in.
    folder: Option<SharedString>,
    name: String,
    environment: Option<Environment>,
    engine: &'static str,
    state: ConnectionState,
}

impl ConnectionRow {
    fn render(&self, cx: &App) -> Div {
        let dot = match self.state {
            ConnectionState::Connected => cx.theme().success,
            ConnectionState::Connecting => cx.theme().warning,
            ConnectionState::Disconnected => cx.theme().muted_foreground,
        };
        h_flex()
            .gap_2()
            .items_center()
            .child(with_hint(
                ("connection-dot", self.id.0),
                state_label(self.state),
                div().size(px(8.0)).rounded_full().bg(dot),
            ))
            .child(SharedString::from(self.name.clone()))
            .children(
                self.environment
                    .as_ref()
                    .map(|environment| environment::environment_badge(environment, cx).text_xs()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.engine),
            )
    }
}

/// Green while it can run; a button that cannot keeps the dimmed color of the toolkit.
fn run_icon(icon: IconName, enabled: bool, cx: &App) -> Icon {
    let icon = Icon::new(icon);
    if !enabled {
        return icon;
    }
    icon.text_color(Palette::of(cx).run())
}

fn connection_rows(state: &UiState) -> Vec<ConnectionRow> {
    state
        .connections
        .items()
        .iter()
        .map(|connection| ConnectionRow {
            id: connection.id,
            folder: state
                .connections
                .folder_name(connection.id)
                .map(|name| name.to_string().into()),
            name: connection.settings.name.clone(),
            environment: connection.settings.environment.clone(),
            engine: kind_label(connection.settings.kind()),
            state: connection.state,
        })
        .collect()
}

/// What the user asked of a tab's editor that the workspace must act on.
pub enum EditorPanelEvent {
    ConnectionPicked(ConnectionId),
    /// The close button, or a middle click, on a tab in a transaction, which must ask first.
    CloseRequested,
    /// The text changed.
    Edited,
    /// The cursor, selection or scroll moved.
    Moved,
    /// A value of the strip was clicked: ask again, starting at its name.
    AskValues {
        name: String,
        mode: RunMode,
    },
}

/// Which part of the script a run covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunMode {
    /// The selection if there is one, else the statement under the cursor.
    Current,
    All,
    /// As `Current`, with its result added to those of earlier runs.
    NewResult,
}

/// One SQL editor tab (docs/PROJECT.md 6.1, 9.1): its execution toolbar over the editor.
pub struct EditorPanel {
    placed: Placed,
    tab: TabId,
    state: Entity<UiState>,
    sink: CommandSink,
    editor: Entity<EditorState>,
    /// The panel's own handle, which passes the focus on to the editor.
    focus_handle: FocusHandle,
    /// The tab's name in the saved session, kept when it moves to another connection.
    saved_tab: SavedTabId,
    /// The text of a restored tab that has not been shown yet.
    unfilled: Option<(Arc<str>, EditorView)>,
    /// The text is too long to be saved.
    oversized: bool,
    seen_view: session_content::SeenView,
    /// Serial of the error marker last applied to the editor.
    shown_error: Option<u64>,
    /// Set by the ways of adding a cursor, until one that leaves a single one.
    may_have_cursors: bool,
    popup: Option<suggestions::Popup>,
    /// Whether the open popup has settled on being under or over its word.
    side_is_chosen: bool,
    /// Where the word `Esc` closed the popup for starts.
    dismissed_word: Option<usize>,
    /// The next edit is a paste, an undo or an accept, not typing.
    quiet_edit: bool,
    open_after_accept: bool,
    /// Where the statement being written starts, in a script too long to split every time.
    statement_start: Option<usize>,
    /// The state of the suggestions' data when it was last looked at.
    seen_revision: u64,
    indentation: indentation::TabIndentation,
    /// Set while the tab shows how long a transaction has been open.
    clock: Option<transaction_bar::Clock>,
    slow_cancel: Option<cancel_wait::SlowCancel>,
    _subscriptions: [Subscription; 7],
}

impl EditorPanel {
    pub fn new(
        tab: TabId,
        state: Entity<UiState>,
        sink: CommandSink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("sql")
                .line_number(true)
                // @NOTE: a guide is drawn for any indented line and carried onto the empty
                // lines below, so a statement pushed right for alignment never seems to end.
                .indent_guides(false)
        });
        let observe_state = cx.observe(&state, |panel, _, cx| {
            panel.apply_indentation(cx);
            panel.sync_error_underline(cx);
            cx.notify();
            panel.refresh_late_suggestions(cx);
        });
        // @NOTE: the dock tracks a panel's handle around it. Tracking the editor's twice makes
        // a loop in the tab order, and Shift+Tab then never reaches a dialog's buttons.
        let focus_handle = cx.focus_handle();
        let pass_focus = cx.on_focus(&focus_handle, window, |panel, window, cx| {
            panel.editor.read(cx).focus_handle(cx).focus(window, cx);
        });
        let observe_typing = cx.subscribe_in(&editor, window, |panel, _, event, window, cx| {
            panel.on_edits(event, window, cx);
        });
        let observe_edits = cx.subscribe(&editor, |panel, _, event, cx| {
            panel.on_editor_event(event, cx);
        });
        let observe_cursor = cx.observe(&editor, |panel, _, cx| {
            panel.follow_cursor(cx);
            panel.follow_view(cx);
        });
        let observe_blur = cx.on_blur(&editor.read(cx).focus_handle(cx), window, |panel, _, cx| {
            panel.close_suggestions(cx)
        });
        let panel = cx.weak_entity();
        let observe_shortcuts = cx.intercept_keystrokes(move |event, window, cx| {
            panel
                .update(cx, |panel, cx| panel.close_on_shortcut(event, window, cx))
                .ok();
        });
        let saved_tab = state
            .read(cx)
            .tabs
            .get(tab)
            .map_or(SavedTabId(0), |tab| tab.saved);
        let seen_view = session_content::view_of(editor.read(cx));
        let mut panel = Self {
            tab,
            state,
            sink,
            editor,
            placed: Placed::default(),
            focus_handle,
            saved_tab,
            unfilled: None,
            oversized: false,
            seen_view,
            shown_error: None,
            may_have_cursors: false,
            popup: None,
            side_is_chosen: false,
            dismissed_word: None,
            quiet_edit: false,
            open_after_accept: false,
            statement_start: None,
            seen_revision: 0,
            indentation: Default::default(),
            clock: None,
            slow_cancel: None,
            _subscriptions: [
                observe_typing,
                observe_state,
                observe_edits,
                observe_cursor,
                observe_blur,
                observe_shortcuts,
                pass_focus,
            ],
        };
        panel.apply_indentation(cx);
        panel
    }

    pub fn tab(&self) -> TabId {
        self.tab
    }

    pub fn set_tab(&mut self, tab: TabId) {
        self.tab = tab;
    }

    #[cfg(test)]
    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    /// Fills the editor as if it had been typed; nothing runs.
    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.adopt_indentation(text, cx);
        let text = text.to_string();
        self.unfilled = None;
        self.editor
            .update(cx, |editor, cx| editor.set_value(text, window, cx));
        self.text_was_edited(cx);
    }

    /// Replaces the selection with `text`, as one step to undo, and takes the keyboard.
    pub fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_string();
        self.editor.update(cx, |editor, cx| {
            editor.replace(text, window, cx);
            editor.focus(window, cx);
        });
    }

    /// Docs/PROJECT.md 6.1: the editor takes keyboard focus when its tab opens or activates.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.editor
            .update(cx, |editor, cx| editor.focus(window, cx));
    }

    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.editor.read(cx).focus_handle(cx).is_focused(window)
    }

    pub fn run_request(&self, mode: RunMode, cx: &App) -> (String, ExecuteTarget) {
        let editor = self.editor.read(cx);
        let script = editor.value().to_string();
        let target = match mode {
            RunMode::All => ExecuteTarget::All,
            RunMode::Current | RunMode::NewResult => {
                let selection = editor.selected_range();
                if selection.start == selection.end {
                    ExecuteTarget::Current {
                        cursor: editor.cursor(),
                    }
                } else {
                    ExecuteTarget::Selection {
                        start: selection.start,
                        end: selection.end,
                    }
                }
            }
        };
        (script, target)
    }

    fn connection_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = self.state.read(cx);
        let tab = state.tabs.get(self.tab);
        let current = tab.map(|tab| tab.connection);
        let selected = connection_rows(state)
            .into_iter()
            .find(|row| Some(row.id) == current);
        let without_one = tab.filter(|tab| tab.unbound.is_some()).map_or_else(
            || crate::i18n::text("connection.none").to_string(),
            |tab| state.tab_connection_name(tab),
        );
        let blocked = state.connection_switch_block(self.tab);
        let button = Button::new(("connection-picker", self.tab.0))
            .small()
            .outline()
            .dropdown_caret(true)
            .map(|button| match &selected {
                Some(row) => button.child(row.render(cx)),
                None => button.label(SharedString::from(without_one)),
            });
        if let Some(reason) = blocked {
            return button.disabled(true).tooltip(reason).into_any_element();
        }
        let panel = cx.weak_entity();
        let app_state = self.state.clone();
        button
            // @NOTE: no key opens this list; Ctrl+Shift+O connects what is picked in it.
            .tooltip(format!(
                "{} · {}",
                crate::i18n::text("connection.tab_tooltip"),
                crate::registry::tooltip(crate::registry::ActionId::Connect),
            ))
            .dropdown_menu(move |menu, _window, cx| {
                let rows = connection_rows(app_state.read(cx));
                // @NOTE: the list is in explorer order, so each folder is named once.
                let mut heading: Option<SharedString> = None;
                rows.into_iter().fold(menu, |menu, row| {
                    let panel = panel.clone();
                    let id = row.id;
                    let menu = match (&row.folder, &heading) {
                        (folder, shown) if folder == shown => menu,
                        (Some(folder), _) => menu.label(folder.clone()),
                        (None, _) => menu.separator(),
                    };
                    heading = row.folder.clone();
                    menu.item(
                        PopupMenuItem::element(move |_, cx| row.render(cx))
                            .checked(Some(id) == current)
                            .on_click(move |_: &ClickEvent, _window, cx| {
                                panel
                                    .update(cx, |_, cx| {
                                        cx.emit(EditorPanelEvent::ConnectionPicked(id));
                                    })
                                    .ok();
                            }),
                    )
                })
            })
            .into_any_element()
    }

    /// Sends a toolbar action for this tab, even when another split had the focus.
    fn act(&mut self, action: Box<dyn Action>, window: &mut Window, cx: &mut Context<Self>) {
        self.make_active(cx);
        self.focus(window, cx);
        window.dispatch_action(action, cx);
    }

    fn make_active(&self, cx: &mut Context<Self>) {
        let tab = self.tab;
        self.state.update(cx, |state, cx| {
            state.tabs.set_active(tab);
            state.browses.clear_active();
            cx.notify();
        });
    }

    /// A tab whose text is not saved says so on the tab itself.
    fn marked_title(&self, title: &str) -> String {
        if self.oversized {
            return tr!("session.tab_not_saved", title = title);
        }
        title.to_string()
    }

    /// The environment of the connection this tab runs on.
    fn environment(&self, cx: &App) -> Option<Environment> {
        let state = self.state.read(cx);
        let connection = state.tabs.get(self.tab)?.connection;
        state
            .connections
            .get(connection)?
            .settings
            .environment
            .clone()
    }

    /// Only for states that need attention: the selector's dot already says "connected".
    fn status_chip(&self, cx: &App) -> Option<Div> {
        let status = self.state.read(cx).tab_status(self.tab)?;
        // @NOTE: the transaction controls say it better.
        let tab = self.state.read(cx).tabs.get(self.tab)?;
        let told = tab.ending.is_some()
            || (tab.transaction.is_some()
                && matches!(
                    status,
                    TabStatus::InTransaction | TabStatus::TransactionAborted
                ));
        if !status.needs_attention() || told {
            return None;
        }
        let color = match status {
            TabStatus::Running | TabStatus::Connecting | TabStatus::Cancelling => cx.theme().info,
            TabStatus::Connected => cx.theme().success,
            TabStatus::InTransaction => cx.theme().warning,
            TabStatus::TransactionAborted | TabStatus::SessionReset(_) => cx.theme().danger,
            TabStatus::NotConnected => cx.theme().muted_foreground,
        };
        let chip = div()
            .px_2()
            .py_0p5()
            .rounded_full()
            .text_xs()
            .text_color(color)
            .bg(color.opacity(0.08))
            .child(status.label());
        Some(chip)
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> Div {
        let state = self.state.read(cx);
        // @NOTE: `value` would copy the whole text on every draw.
        let blank = self.tab_text(cx).is_blank();
        let can_run = state.can_run(self.tab) && !blank;
        let last_run = state
            .tabs
            .get(self.tab)
            // @NOTE: loading more rows keeps the last run, which would read "Running... Done".
            .filter(|tab| !tab.activity.is_busy())
            // @NOTE: a failure that asks a question is said once the question is gone.
            .filter(|_| !state.flow.questions.is_asking())
            .and_then(|tab| tab.last_run.as_ref())
            .map(|run| run.label());
        let can_cancel = state.can_cancel(self.tab);
        let mode_menu = self.render_mode_menu(cx);
        let transaction = self.render_transaction(cx);
        // @NOTE: a second line rather than controls cut off in a narrow tab.
        toolbar::bar(cx)
            .h_auto()
            .min_h(look::sizes(cx).toolbar)
            .flex_wrap()
            .py_0p5()
            .child(toolbar::tagged(
                "run-current",
                toolbar::icon_button(
                    "run-current",
                    run_icon(IconName::Play, can_run, cx),
                    ActionId::RunCurrent,
                )
                .disabled(!can_run)
                .on_click(cx.listener(|panel, _, window, cx| {
                    panel.act(RunCurrent.boxed_clone(), window, cx);
                })),
            ))
            .child(
                toolbar::icon_button(
                    "run-all",
                    run_icon(IconName::FastForward, can_run, cx),
                    ActionId::RunAll,
                )
                .disabled(!can_run)
                .on_click(cx.listener(|panel, _, window, cx| {
                    panel.act(RunAll.boxed_clone(), window, cx);
                })),
            )
            .child(
                toolbar::icon_button("cancel", IconName::Square, ActionId::Cancel)
                    .disabled(!can_cancel)
                    .on_click(cx.listener(|panel, _, window, cx| {
                        panel.act(CancelExecution.boxed_clone(), window, cx);
                    })),
            )
            .child(toolbar::divider(cx))
            .child(self.connection_picker(cx))
            .children(mode_menu)
            .children(self.status_chip(cx))
            .children(transaction)
            .children(last_run.map(|label| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(SharedString::from(label))
            }))
            .child(div().flex_1())
            .child(
                toolbar::icon_button("new-tab", IconName::FilePlus, ActionId::NewTab).on_click(
                    cx.listener(|panel, _, window, cx| {
                        panel.act(NewTab.boxed_clone(), window, cx);
                    }),
                ),
            )
    }
}

impl EventEmitter<PanelEvent> for EditorPanel {}
impl EventEmitter<EditorPanelEvent> for EditorPanel {}

impl Focusable for EditorPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for EditorPanel {
    fn panel_name(&self) -> &'static str {
        "editor"
    }

    fn zoomable(&self, _cx: &App) -> bool {
        false
    }

    // @NOTE: the dock cannot veto a close, only forbid it, so a tab in a transaction loses the
    // built-in close button and draws its own, which asks.
    fn closable(&self, cx: &App) -> bool {
        !self.state.read(cx).tab_in_transaction(self.tab)
    }

    fn on_added_to(
        &mut self,
        _group: WeakEntity<TabGroup>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.placed.arrived(window, cx);
    }

    fn set_active(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !active {
            self.close_suggestions(cx);
            return;
        }
        self.make_active(cx);
        self.focus(window, cx);
    }

    fn on_removed(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.tab;
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.close_tab(tab)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }
}

impl Panel for EditorPanel {
    fn tab_name(&self, cx: &App) -> Option<SharedString> {
        // @NOTE: the dock draws a name as plain text, so a tab with a badge has none.
        if self.environment(cx).is_some() {
            return None;
        }
        let state = self.state.read(cx);
        // @NOTE: without a name the dock draws `title`, which carries the close button.
        state
            .tabs
            .get(self.tab)
            .filter(|tab| !tab.in_transaction())
            .map(|tab| SharedString::from(self.marked_title(&tab.title)))
    }

    fn title(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let title = state
            .tabs
            .get(self.tab)
            .map(|tab| tab.title.clone())
            .unwrap_or_else(|| tr!("tab.untitled"));
        let asks_to_close = state.tab_in_transaction(self.tab);
        let close = asks_to_close.then(|| {
            toolbar::tagged(
                "close-transaction-tab",
                Button::new(("close-transaction-tab", self.tab.0))
                    .icon(IconName::Close)
                    .xsmall()
                    .ghost()
                    .tooltip(crate::i18n::text("tab.close"))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(EditorPanelEvent::CloseRequested);
                    })),
            )
        });
        let badge = self
            .environment(cx)
            .map(|environment| environment::tab_badge(&environment, self.tab.0, cx));
        // @NOTE: the dock closes a closable tab on a middle click itself.
        h_flex()
            .id(("editor-tab-title", self.tab.0))
            .debug_selector(|| "editor-tab-title".to_string())
            .gap_1()
            .items_center()
            .children(badge)
            .child(SharedString::from(self.marked_title(&title)))
            .children(close)
            .when(asks_to_close, |title| {
                title.on_aux_click(cx.listener(|_, event: &ClickEvent, _, cx| {
                    if event.is_middle_click() {
                        cx.stop_propagation();
                        cx.emit(EditorPanelEvent::CloseRequested);
                    }
                }))
            })
    }

    fn inner_padding(&self, _cx: &App) -> bool {
        false
    }
}

impl Render for EditorPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fill(window, cx);
        self.follow_clock(cx);
        self.follow_cancel(cx);
        let popup = self.render_suggestions(window, cx);
        let editor = Self::capture_line_edges(Self::capture_word_actions(div(), cx), cx);
        let editor = Self::capture_indentation_actions(editor, cx);
        let editor = Self::capture_new_line(editor, cx);
        v_flex()
            .size_full()
            .key_context(SQL_EDITOR_CONTEXT)
            .bg(cx.theme().background)
            .children(environment::production_rule(
                self.environment(cx).as_ref(),
                cx,
            ))
            .child(self.render_toolbar(cx))
            .children(self.render_cancel_wait(cx))
            .children(self.render_strip(cx))
            .child(
                self.capture_suggestion_keys(editor, cx)
                    .flex_1()
                    .min_h_0()
                    .child(Editor::new(&self.editor).size_full()),
            )
            .children(popup)
    }
}

#[cfg(test)]
pub fn tab_title_for_tests(panel: &EditorPanel, cx: &App) -> Option<String> {
    panel
        .state
        .read(cx)
        .tabs
        .get(panel.tab)
        .map(|tab| tab.title.clone())
}
