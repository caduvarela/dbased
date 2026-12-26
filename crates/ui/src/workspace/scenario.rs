//! Deterministic UI states for screenshots (dev/README.md). Compiled only with the
//! `scenarios` feature; every step goes through the same paths a user would take.

use std::time::Duration;

use dbased_commands::{ConnectionId, TableName};
use gpui::{
    Action, AsyncWindowContext, Context, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PlatformInput, Window, point, px,
};

use super::Workspace;
use crate::{
    actions::{
        ApplyChanges, CloseActiveTab, EditSelectedConnection, ExportCsv, NewConnection,
        OpenCommandPalette, OpenSettings,
    },
    connection_dialog::EnvironmentPick,
    editor_panel::RunMode,
    export_dialog,
    settings::{Language, Setting},
    state::{EnvironmentChoice, ResultOrigin},
    theme::ThemeChoice,
};

// @NOTE: positions in the fixed 1440x900 scenario window; update them with the layout.
const RUN_BUTTON: (f32, f32) = (299.0, 83.0);
const CONNECTION_SELECTOR: (f32, f32) = (465.0, 83.0);
const FIRST_COLUMN_ICON: (f32, f32) = (81.0, 176.0);
const KEY_COLUMN_HEADER: (f32, f32) = (362.0, 143.0);
const THEME_BUTTON: (f32, f32) = (1420.0, 888.0);
const ENVIRONMENT_PICKER: (f32, f32) = (640.0, 500.0);
const CONNECTION_ROW: (f32, f32) = (100.0, 88.0);
const TABLE_ROW: (f32, f32) = (110.0, 146.0);
const BROWSE_CELL: (f32, f32) = (520.0, 204.0);
const RESULT_CELL: (f32, f32) = (420.0, 700.0);

const POSTGRES: ConnectionId = ConnectionId(1);
const STEP_PAUSE: Duration = Duration::from_millis(350);
const SETTLE_PAUSE: Duration = Duration::from_millis(1200);

/// Printed on stderr when the window shows the final state.
pub const READY_MARKER: &str = "DBASED_SHOT_READY";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scenario {
    Empty,
    Connected,
    EditorResult,
    Browse,
    BrowseEditing,
    DialogConnection,
    Palette,
    ErrorUnderline,
    ExportDialog,
    ConnectedIdle,
    ConnectionPicker,
    InTransaction,
    CloseInTransaction,
    RunTooltip,
    BrowseContext,
    ResultContext,
    ConnectionContext,
    TableContext,
    MenuFile,
    MenuEdit,
    MenuView,
    MenuConnection,
    MenuQuery,
    MenuHelp,
    Settings,
    TreeColumns,
    IconTooltip,
    KeyTooltip,
    ThemeMenu,
    Production,
    ProductionPicker,
    ProductionBrowse,
    EnvironmentForm,
    EnvironmentMenu,
    ConfirmWrite,
    ConfirmScript,
    ConfirmPreview,
    ConfirmExport,
}

impl Scenario {
    pub const NAMES: &'static [&'static str] = &[
        "empty",
        "connected",
        "editor-result",
        "browse",
        "browse-editing",
        "dialog-connection",
        "palette",
        "error-underline",
        "export-dialog",
        "connected-idle",
        "connection-picker",
        "in-transaction",
        "close-in-transaction",
        "run-tooltip",
        "browse-context",
        "result-context",
        "connection-context",
        "table-context",
        "menu-file",
        "menu-edit",
        "menu-view",
        "menu-connection",
        "menu-query",
        "menu-help",
        "settings",
        "tree-columns",
        "icon-tooltip",
        "key-tooltip",
        "theme-menu",
        "production",
        "production-picker",
        "production-browse",
        "environment-form",
        "environment-menu",
        "confirm-write",
        "confirm-script",
        "confirm-preview",
        "confirm-export",
    ];

    pub fn parse(name: &str) -> Option<Self> {
        let scenario = match name {
            "empty" => Self::Empty,
            "connected" => Self::Connected,
            "editor-result" => Self::EditorResult,
            "browse" => Self::Browse,
            "browse-editing" => Self::BrowseEditing,
            "dialog-connection" => Self::DialogConnection,
            "palette" => Self::Palette,
            "error-underline" => Self::ErrorUnderline,
            "export-dialog" => Self::ExportDialog,
            "connected-idle" => Self::ConnectedIdle,
            "connection-picker" => Self::ConnectionPicker,
            "in-transaction" => Self::InTransaction,
            "close-in-transaction" => Self::CloseInTransaction,
            "run-tooltip" => Self::RunTooltip,
            "browse-context" => Self::BrowseContext,
            "result-context" => Self::ResultContext,
            "connection-context" => Self::ConnectionContext,
            "table-context" => Self::TableContext,
            "menu-file" => Self::MenuFile,
            "menu-edit" => Self::MenuEdit,
            "menu-view" => Self::MenuView,
            "menu-connection" => Self::MenuConnection,
            "menu-query" => Self::MenuQuery,
            "menu-help" => Self::MenuHelp,
            "settings" => Self::Settings,
            "tree-columns" => Self::TreeColumns,
            "icon-tooltip" => Self::IconTooltip,
            "key-tooltip" => Self::KeyTooltip,
            "theme-menu" => Self::ThemeMenu,
            "production" => Self::Production,
            "production-picker" => Self::ProductionPicker,
            "production-browse" => Self::ProductionBrowse,
            "environment-form" => Self::EnvironmentForm,
            "environment-menu" => Self::EnvironmentMenu,
            "confirm-write" => Self::ConfirmWrite,
            "confirm-script" => Self::ConfirmScript,
            "confirm-preview" => Self::ConfirmPreview,
            "confirm-export" => Self::ConfirmExport,
            _ => return None,
        };
        Some(scenario)
    }

    /// Whether the scenario starts on a Core without saved connections.
    pub fn starts_empty(self) -> bool {
        self == Self::Empty
    }

    /// Whether the connections have environments: the first Production, the second Staging.
    pub fn uses_production(self) -> bool {
        matches!(
            self,
            Self::Production
                | Self::ProductionPicker
                | Self::ProductionBrowse
                | Self::EnvironmentForm
                | Self::ConfirmWrite
                | Self::ConfirmScript
                | Self::ConfirmPreview
                | Self::ConfirmExport
        )
    }

    fn steps(self) -> Vec<Step> {
        use Step::*;
        match self {
            Self::Empty => vec![],
            Self::Connected => vec![Connect, ExpandPublic, Sql("select 24"), RunAll],
            Self::EditorResult => vec![Connect, ExpandPublic, Sql("select 40;\nselect 7"), RunAll],
            Self::Browse => vec![Connect, ExpandPublic, OpenUsers],
            Self::BrowseEditing => vec![
                Connect,
                ExpandPublic,
                OpenUsers,
                Edit {
                    row: 0,
                    text: "renamed@example.com",
                },
                CommitEdit,
                Edit {
                    row: 3,
                    text: "conflict",
                },
                CommitEdit,
                Edit {
                    row: 5,
                    text: "second@example.com",
                },
                CommitEdit,
                Do(|window, cx| window.dispatch_action(ApplyChanges.boxed_clone(), cx)),
            ],
            Self::DialogConnection => vec![Do(|window, cx| {
                window.dispatch_action(NewConnection.boxed_clone(), cx);
            })],
            Self::Palette => vec![
                Connect,
                Do(|window, cx| window.dispatch_action(OpenCommandPalette.boxed_clone(), cx)),
            ],
            Self::ErrorUnderline => vec![
                Connect,
                Sql("select 1;\nselect 2;\nfail nonexistent_column"),
                RunAll,
            ],
            Self::ExportDialog => vec![
                Connect,
                Sql("select 3"),
                RunAll,
                Do(|window, cx| window.dispatch_action(ExportCsv.boxed_clone(), cx)),
            ],
            Self::ConnectedIdle => vec![Connect, ExpandPublic, Sql("select * from users")],
            Self::ConnectionPicker => vec![Connect, Sql("select 1"), Click(CONNECTION_SELECTOR)],
            Self::InTransaction => vec![
                Connect,
                Sql("begin;\nselect 3"),
                RunAll,
                Hover(CONNECTION_SELECTOR),
            ],
            Self::CloseInTransaction => vec![
                Connect,
                Sql("begin;\nselect 3"),
                RunAll,
                Do(|window, cx| window.dispatch_action(CloseActiveTab.boxed_clone(), cx)),
            ],
            Self::RunTooltip => vec![Connect, Sql("select 1"), Hover(RUN_BUTTON)],
            Self::BrowseContext => {
                vec![Connect, ExpandPublic, OpenUsers, RightClick(BROWSE_CELL)]
            }
            Self::ResultContext => vec![Connect, Sql("select 40"), RunAll, RightClick(RESULT_CELL)],
            Self::ConnectionContext => vec![Connect, ExpandPublic, RightClick(CONNECTION_ROW)],
            Self::TableContext => vec![
                Connect,
                ExpandPublic,
                Key("right"),
                Key("down"),
                Key("right"),
                RightClick(TABLE_ROW),
            ],
            Self::MenuFile => menu(0),
            Self::MenuEdit => {
                let mut steps = vec![Connect, ExpandPublic, OpenUsers];
                steps.extend(menu(1));
                steps
            }
            Self::MenuView => menu(2),
            Self::MenuConnection => menu(3),
            Self::MenuQuery => menu(4),
            Self::MenuHelp => menu(5),
            Self::Settings => vec![
                Connect,
                Do(|window, cx| window.dispatch_action(OpenSettings.boxed_clone(), cx)),
            ],
            Self::TreeColumns => tree_columns(),
            Self::IconTooltip => {
                let mut steps = tree_columns();
                steps.push(Hover(FIRST_COLUMN_ICON));
                steps
            }
            Self::ThemeMenu => vec![Connect, Click(THEME_BUTTON)],
            Self::ConfirmWrite => vec![
                Connect,
                Sql("delete from users\nwhere last_login < now() - interval '1 year'"),
                RunAll,
            ],
            Self::ConfirmScript => vec![
                Connect,
                Sql(
                    "begin;\nselect count(*) from users;\nupdate users set nickname = null;\n\
                     delete from users where id = 7;\ncommit",
                ),
                RunAll,
            ],
            Self::ConfirmPreview => {
                let mut steps = Self::BrowseEditing.steps();
                // @NOTE: the conflicting edit of that scenario is not needed here.
                steps.truncate(5);
                steps.push(Do(|window, cx| {
                    window.dispatch_action(ApplyChanges.boxed_clone(), cx);
                }));
                steps
            }
            Self::ConfirmExport => vec![
                Connect,
                OpenExport("delete from users returning *"),
                Key("enter"),
            ],
            Self::Production => vec![Connect, ExpandPublic, Sql("select 24"), RunAll],
            Self::ProductionPicker => {
                vec![Connect, Sql("select 1"), Click(CONNECTION_SELECTOR)]
            }
            Self::ProductionBrowse => vec![Connect, ExpandPublic, OpenUsers],
            Self::EnvironmentForm => vec![
                Do(|window, cx| window.dispatch_action(EditSelectedConnection.boxed_clone(), cx)),
                PickEnvironment(EnvironmentChoice::Custom),
            ],
            Self::EnvironmentMenu => vec![
                Do(|window, cx| window.dispatch_action(NewConnection.boxed_clone(), cx)),
                Click(ENVIRONMENT_PICKER),
            ],
            Self::KeyTooltip => vec![Connect, ExpandPublic, OpenUsers, Hover(KEY_COLUMN_HEADER)],
        }
    }
}

// @NOTE: F10 opens the first menu and each arrow moves one to the right.
fn menu(index: usize) -> Vec<Step> {
    use Step::*;
    let mut steps = vec![Connect, Sql("select 1"), Key("f10")];
    steps.extend((0..index).map(|_| Key("right")));
    steps
}

// @NOTE: one key per step, so each level has loaded before the next key.
fn tree_columns() -> Vec<Step> {
    use Step::*;
    vec![
        Connect,
        ExpandPublic,
        Key("right"),
        Key("down"),
        Key("right"),
        Key("down"),
        Key("right"),
    ]
}

enum Step {
    Connect,
    ExpandPublic,
    OpenUsers,
    PickEnvironment(EnvironmentChoice),
    /// The export dialog for a statement no fake result comes from.
    OpenExport(&'static str),
    Sql(&'static str),
    RunAll,
    Edit {
        row: usize,
        text: &'static str,
    },
    CommitEdit,
    Do(fn(&mut Window, &mut gpui::App)),
    Click((f32, f32)),
    RightClick((f32, f32)),
    Hover((f32, f32)),
    Key(&'static str),
}

impl Workspace {
    /// Applies the scenario's theme::ThemeChoice, then its steps with a pause after each, then reports
    /// readiness.
    pub fn run_scenario(
        &mut self,
        scenario: Scenario,
        dark: bool,
        portuguese: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.force_title_bar(cx);
        let choice = if dark {
            ThemeChoice::Dark
        } else {
            ThemeChoice::Light
        };
        self.choose_theme(choice, window, cx);
        let language = if portuguese {
            Language::Portuguese
        } else {
            Language::English
        };
        self.change_setting(Setting::Language(language), window, cx);
        cx.spawn_in(window, async move |this, cx| {
            pause(cx, SETTLE_PAUSE).await;
            for step in scenario.steps() {
                let applied = this.update_in(cx, |workspace, window, cx| {
                    workspace.apply_step(&step, window, cx);
                });
                if applied.is_err() {
                    return;
                }
                // @NOTE: keys and actions re-enter the workspace, so they run outside its update.
                let driven = cx.update(|window, cx| drive(&step, window, cx));
                if driven.is_err() {
                    return;
                }
                pause(cx, STEP_PAUSE).await;
            }
            pause(cx, SETTLE_PAUSE).await;
            eprintln!("{READY_MARKER}");
        })
        .detach();
    }

    fn apply_step(&mut self, step: &Step, window: &mut Window, cx: &mut Context<Self>) {
        match step {
            Step::Connect => self.connect(POSTGRES, cx),
            Step::ExpandPublic => self.expand_public(window, cx),
            Step::OpenUsers => self.open_table(POSTGRES, users_table(), window, cx),
            Step::OpenExport(sql) => {
                let origin = ResultOrigin {
                    connection: POSTGRES,
                    sql: (*sql).to_string(),
                };
                let (state, sink) = (self.state.clone(), self.sink.clone());
                export_dialog::open(state, sink, origin, window, cx);
            }
            Step::PickEnvironment(choice) => {
                if let Some(dialog) = self.connection_dialog() {
                    let pick = EnvironmentPick::Choice(*choice);
                    dialog.update(cx, |dialog, cx| dialog.pick_environment(pick, window, cx));
                }
            }
            Step::Sql(script) => {
                if let Some(editor) = self.active_editor(cx) {
                    editor.update(cx, |editor, cx| {
                        editor.set_text(script, window, cx);
                        editor.focus(window, cx);
                    });
                }
            }
            Step::RunAll => self.run(RunMode::All, window, cx),
            Step::Edit { row, text } => self.edit_users_cell(*row, text, window, cx),
            Step::CommitEdit => {
                if let Some(panel) = self.active_browse(cx) {
                    panel.update(cx, |panel, cx| panel.commit_edit(window, cx));
                }
            }
            Step::Do(_) | Step::Click(_) | Step::RightClick(_) | Step::Hover(_) | Step::Key(_) => {}
        }
    }

    /// Expands the first connection and its first schema, as the arrow keys would.
    fn expand_public(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tree = self.explorer.read(cx).tree().clone();
        tree.update(cx, |tree, cx| {
            tree.set_selected_index(Some(0), cx);
            tree.focus(window, cx);
        });
    }

    fn edit_users_cell(
        &mut self,
        row: usize,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(browse) = self.state.read(cx).browses.active() else {
            return;
        };
        let Some(panel) = self.browse_panel(browse, cx) else {
            return;
        };
        let Some(table) = panel.read(cx).table().cloned() else {
            return;
        };
        table.update(cx, |table, cx| table.set_selected_cell(row, 1, cx));
        panel.update(cx, |panel, cx| {
            panel.focus(window, cx);
            panel.start_edit(Some(text.to_string()), window, cx);
        });
        // @NOTE: the row is fetched first, so the editor opens a moment later; CommitEdit
        // runs in a later step.
    }
}

/// The part of a step that sends keys or actions through the window.
fn drive(step: &Step, window: &mut Window, cx: &mut gpui::App) {
    match step {
        Step::ExpandPublic => {
            for key in ["right", "down", "right"] {
                press(key, window, cx);
            }
        }
        Step::Key(key) => press(key, window, cx),
        Step::Do(action) => action(window, cx),
        Step::Click(target) => click(*target, MouseButton::Left, window, cx),
        Step::RightClick(target) => click(*target, MouseButton::Right, window, cx),
        Step::Hover(target) => hover(*target, window, cx),
        _ => {}
    }
}

fn press(key: &'static str, window: &mut Window, cx: &mut gpui::App) {
    if let Ok(keystroke) = Keystroke::parse(key) {
        window.dispatch_keystroke(keystroke, cx);
    }
}

fn hover((x, y): (f32, f32), window: &mut Window, cx: &mut gpui::App) {
    let moved = MouseMoveEvent {
        position: point(px(x), px(y)),
        ..Default::default()
    };
    window.dispatch_event(PlatformInput::MouseMove(moved), cx);
}

fn click(target: (f32, f32), button: MouseButton, window: &mut Window, cx: &mut gpui::App) {
    hover(target, window, cx);
    let position = point(px(target.0), px(target.1));
    let down = MouseDownEvent {
        button,
        position,
        click_count: 1,
        ..Default::default()
    };
    window.dispatch_event(PlatformInput::MouseDown(down), cx);
    let up = MouseUpEvent {
        button,
        position,
        click_count: 1,
        ..Default::default()
    };
    window.dispatch_event(PlatformInput::MouseUp(up), cx);
}

fn users_table() -> TableName {
    TableName {
        schema: "public".to_string(),
        name: "users".to_string(),
    }
}

async fn pause(cx: &mut AsyncWindowContext, duration: Duration) {
    cx.background_executor().timer(duration).await;
}
