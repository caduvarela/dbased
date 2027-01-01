//! Deterministic UI states for screenshots (dev/README.md). Compiled only with the
//! `scenarios` feature; every step goes through the same paths a user would take.

use super::scenario_value::{self, ValueShot, samples_table};
use std::time::Duration;

use dbased_commands::{ConnectionId, DatabaseKind, LimitKey, TableName};
use gpui::{
    Action, AsyncWindowContext, Context, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PlatformInput, ScrollDelta, ScrollEvent, Window, point, px, size,
};

use super::{
    Workspace,
    scenario_sessions::{self as restored, ScenarioSession},
    scenario_share::ShareShot,
};
use crate::{
    actions::{
        ApplyChanges, CloseActiveTab, EditSelectedConnection, MoveToFolder, NewConnection,
        NewFolder, OpenCommandPalette, OpenSettings, Quit,
    },
    connection_dialog::{DialogTab, EnvironmentPick},
    editor_panel::RunMode,
    export_dialog,
    look::{Density, ValueColors},
    settings::{Language, Setting},
    state::{EnvironmentChoice, ExportKind, ResultOrigin},
    theme::ThemeChoice,
};
use dbased_sql::{FormatLayout, KeywordCase};

// @NOTE: positions in the fixed 1440x900 scenario window; update them with the layout.
const RUN_BUTTON: (f32, f32) = (299.0, 83.0);
const CONNECTION_SELECTOR: (f32, f32) = (465.0, 83.0);
const FIRST_COLUMN_ICON: (f32, f32) = (81.0, 176.0);
const KEY_COLUMN_HEADER: (f32, f32) = (362.0, 143.0);
const THEME_BUTTON: (f32, f32) = (1420.0, 888.0);
const ENVIRONMENT_PICKER: (f32, f32) = (622.0, 186.0);
const CONNECTION_ROW: (f32, f32) = (100.0, 88.0);
const LIMITS_BUTTON: (f32, f32) = (930.0, 848.0);
const TABLE_ROW: (f32, f32) = (110.0, 146.0);
const FOLDER_ROW: (f32, f32) = (90.0, 88.0);
const FOLDERED_ROW: (f32, f32) = (100.0, 118.0);
const ROOT_ROW: (f32, f32) = (100.0, 238.0);
const ABOVE_SECOND_CONNECTION: (f32, f32) = (140.0, 142.0);
const BROWSE_CELL: (f32, f32) = (520.0, 204.0);
const RESULT_CELL: (f32, f32) = (420.0, 700.0);
const RESULT_CELL_BELOW: (f32, f32) = (640.0, 796.0);
const THIRD_ROW_NUMBER: (f32, f32) = (292.0, 268.0);
const SIXTH_ROW_NUMBER: (f32, f32) = (292.0, 364.0);

use super::scenario_background::{BackgroundShot, BackgroundStep};
use super::scenario_details::{self, DetailShot};
use super::scenario_dialogs::{self, DialogShot};
use super::scenario_export::ExportShot;
use super::scenario_grid::{GridShot, GridStep};
use super::scenario_groups::GroupShot;
use super::scenario_keys::{KeyShot, KeyStep};
use super::scenario_parameters::{self, ParameterShot};
use super::scenario_portions::{PortionShot, PortionStep};
use super::scenario_questions::QuestionShot;
use super::scenario_ssh::{self, SshShot, SshStep};
use super::scenario_tls::{self, TlsShot, TlsStep};
use super::scenario_transactions::TransactionShot;
use super::scenario_updates::UpdateShot;

const POSTGRES: ConnectionId = ConnectionId(1);
// @NOTE: enough result tabs to overflow the tab row.
const THIRTY_SELECTS: &str = concat!(
    "select 3;select 3;select 3;select 3;select 3;select 3;select 3;select 3;select 3;select 3;",
    "select 3;select 3;select 3;select 3;select 3;select 3;select 3;select 3;select 3;select 3;",
    "select 3;select 3;select 3;select 3;select 3;select 3;select 3;select 3;select 3;select 3;"
);
const STEP_PAUSE: Duration = Duration::from_millis(350);
const SETTLE_PAUSE: Duration = Duration::from_millis(1200);

/// Printed on stderr when the window shows the final state.
pub const READY_MARKER: &str = "DBASED_SHOT_READY";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scenario {
    Empty,
    Connected,
    EditorResult,
    /// The tree opened to its columns over a result of every type, under one look.
    Look(Setting),
    Browse,
    BrowseEditing,
    DialogConnection,
    Palette,
    Search,
    SearchQuery,
    SearchDisconnected,
    SearchReveal,
    ErrorUnderline,
    SeveralCursors,
    Background(BackgroundShot),
    Update(UpdateShot),
    Export(ExportShot),
    Transaction(TransactionShot),
    Portions(PortionShot),
    Grid(GridShot),
    Keys(KeyShot),
    Question(QuestionShot),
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
    MenuGo,
    MenuConnection,
    MenuQuery,
    MenuData,
    SaveConflict,
    MenuHelp,
    Settings,
    /// The settings with the other format style chosen.
    SettingsFormat,
    SettingsLimits,
    TreeColumns,
    /// The tree scrolled under its pinned path, with every kind of environment mark.
    TreePinned(Density),
    /// The groups of objects in the tree, and the DDL tab of one.
    TreeGroups(GroupShot),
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
    Folders,
    FolderMenu,
    ConnectionInFolderMenu,
    FolderName,
    MoveToFolder,
    FolderDrag,
    FolderSearch,
    FolderPicker,
    SuggestTables,
    SuggestColumns,
    SuggestMissing,
    ResultMany,
    ResultTruncated,
    SelectionRange,
    SelectionRows,
    SelectionColumn,
    SelectionCopyAs,
    SelectionNumbers,
    SessionRestored,
    SessionUnknown,
    SessionNotLoaded,
    SessionNotSaving,
    SessionTooLarge,
    SessionQuit,
    SessionTurnOff,
    SessionProduction,
    Details(DetailShot),
    Value(ValueShot),
    History,
    HistoryFailed,
    HistoryScript,
    HistoryFilter,
    HistoryEmpty,
    HistoryNoMatch,
    HistoryDamaged,
    HistoryOff,
    Dialog(DialogShot),
    Tls(TlsShot),
    Ssh(SshShot),
    Parameters(ParameterShot),
    Share(ShareShot),
}

impl Scenario {
    pub const NAMES: &'static [&'static str] = &[
        "empty",
        "connected",
        "editor-result",
        "look",
        "look-comfortable",
        "look-vivid",
        "browse",
        "browse-editing",
        "dialog-connection",
        "dialog-mysql",
        "dialog-sqlite",
        "dialog-environment",
        "dialog-mysql-environment",
        "dialog-sqlite-environment",
        "dialog-production",
        "dialog-production-environment",
        "dialog-custom-environment",
        "dialog-errors",
        "dialog-environment-error",
        "dialog-tab-focus",
        "dialog-tls-encrypted",
        "dialog-tls-if-possible",
        "dialog-tls-off",
        "dialog-tls-unknown-authority",
        "dialog-tls-wrong-name",
        "dialog-tls-no-name",
        "dialog-tls-expired",
        "dialog-tls-not-yet-valid",
        "dialog-tls-self-signed",
        "dialog-tls-none-verified",
        "dialog-tls-none-encrypted",
        "dialog-tls-none-question",
        "dialog-tls-question",
        "dialog-tls-file-error",
        "dialog-tls-narrow",
        "notice-tls",
        "notice-tls-none",
        "notice-tls-narrow",
        "ssh-tab-off",
        "ssh-tab",
        "ssh-tab-key-file",
        "ssh-tab-password",
        "ssh-tab-errors",
        "ssh-tab-narrow",
        "ssh-unreachable",
        "ssh-login-refused",
        "ssh-forwarding",
        "ssh-target",
        "ssh-unsupported",
        "ssh-secret-password",
        "ssh-secret-passphrase",
        "ssh-host-unknown",
        "ssh-host-strict",
        "ssh-host-changed",
        "ssh-host-forget",
        "ssh-host-changed-system",
        "ssh-host-revoked",
        "ssh-host-narrow",
        "ssh-notice",
        "tls-here",
        "tls-here-question",
        "tls-here-notice",
        "palette",
        "search",
        "search-query",
        "search-disconnected",
        "search-reveal",
        "error-underline",
        "several-cursors",
        "export-dialog",
        "export-excel",
        "export-json",
        "export-json-lines",
        "export-insert",
        "export-insert-named",
        "export-long",
        "export-long-open",
        "export-production",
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
        "menu-go",
        "menu-connection",
        "menu-query",
        "menu-data",
        "menu-help",
        "save-conflict",
        "settings",
        "settings-format",
        "settings-limits",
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
        "folders",
        "folder-menu",
        "foldered-connection-menu",
        "folder-name",
        "move-to-folder",
        "folder-drag",
        "folder-search",
        "folder-picker",
        "suggest-tables",
        "suggest-columns",
        "suggest-missing",
        "result-many",
        "result-truncated",
        "selection-range",
        "selection-rows",
        "selection-column",
        "selection-copy-as",
        "selection-numbers",
        "session-restored",
        "session-unknown",
        "session-not-loaded",
        "session-not-saving",
        "session-too-large",
        "session-quit",
        "session-turn-off",
        "session-production",
        "details-columns",
        "details-indexes",
        "details-keys",
        "details-triggers",
        "details-ddl",
        "details-ddl-incomplete",
        "details-routine",
        "details-unavailable",
        "details-narrow-420",
        "details-narrow-520",
        "details-narrow-700",
        "details-narrow-ddl-420",
        "details-narrow-ddl-520",
        "details-narrow-ddl-700",
        "history",
        "history-failed",
        "history-script",
        "history-filter",
        "history-empty",
        "history-no-match",
        "history-damaged",
        "history-off",
        "value-json",
        "value-xml",
        "value-hex",
        "value-image",
        "value-cut",
        "value-narrow",
        "transaction-open",
        "transaction-old",
        "transaction-aborted",
        "transaction-mode-menu",
        "transaction-settings",
        "transaction-close",
        "transaction-close-several",
        "transaction-implicit",
        "transaction-narrow",
        "portion-more",
        "portion-loading",
        "portion-runs-again",
        "portion-all",
        "portion-counting",
        "table-estimate",
        "table-counted",
        "portion-narrow",
        "grid-sorted",
        "grid-sorted-result",
        "grid-header-menu",
        "grid-load-all",
        "grid-load-all-ask",
        "grid-json",
        "grid-json-read",
        "tree-pinned",
        "tree-pinned-comfortable",
        "share-export",
        "share-export-done",
        "share-import",
        "share-import-replace",
        "share-import-done",
        "share-import-error",
        "tree-groups",
        "tree-groups-mysql",
        "tree-groups-ddl",
        "tree-groups-menu",
    ];

    pub fn parse(name: &str) -> Option<Self> {
        let scenario = match name {
            "empty" => Self::Empty,
            "connected" => Self::Connected,
            "editor-result" => Self::EditorResult,
            "look" => Self::Look(Setting::Density(Density::Compact)),
            "look-comfortable" => Self::Look(Setting::Density(Density::Comfortable)),
            "look-vivid" => Self::Look(Setting::ValueColors(ValueColors::Vivid)),
            "browse" => Self::Browse,
            "browse-editing" => Self::BrowseEditing,
            "dialog-connection" => Self::DialogConnection,
            "palette" => Self::Palette,
            "search" => Self::Search,
            "search-query" => Self::SearchQuery,
            "search-disconnected" => Self::SearchDisconnected,
            "search-reveal" => Self::SearchReveal,
            "error-underline" => Self::ErrorUnderline,
            "several-cursors" => Self::SeveralCursors,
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
            "menu-go" => Self::MenuGo,
            "menu-connection" => Self::MenuConnection,
            "menu-query" => Self::MenuQuery,
            "menu-data" => Self::MenuData,
            "save-conflict" => Self::SaveConflict,
            "menu-help" => Self::MenuHelp,
            "settings" => Self::Settings,
            "settings-format" => Self::SettingsFormat,
            "settings-limits" => Self::SettingsLimits,
            "tree-columns" => Self::TreeColumns,
            "tree-pinned" => Self::TreePinned(Density::Compact),
            "tree-pinned-comfortable" => Self::TreePinned(Density::Comfortable),
            "tree-groups" => Self::TreeGroups(GroupShot::Postgres),
            "tree-groups-mysql" => Self::TreeGroups(GroupShot::MySql),
            "tree-groups-ddl" => Self::TreeGroups(GroupShot::Ddl),
            "tree-groups-menu" => Self::TreeGroups(GroupShot::Menu),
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
            "folders" => Self::Folders,
            "folder-menu" => Self::FolderMenu,
            "foldered-connection-menu" => Self::ConnectionInFolderMenu,
            "folder-name" => Self::FolderName,
            "move-to-folder" => Self::MoveToFolder,
            "folder-drag" => Self::FolderDrag,
            "folder-search" => Self::FolderSearch,
            "folder-picker" => Self::FolderPicker,
            "suggest-tables" => Self::SuggestTables,
            "suggest-columns" => Self::SuggestColumns,
            "suggest-missing" => Self::SuggestMissing,
            "result-many" => Self::ResultMany,
            "result-truncated" => Self::ResultTruncated,
            "selection-range" => Self::SelectionRange,
            "selection-rows" => Self::SelectionRows,
            "selection-column" => Self::SelectionColumn,
            "selection-copy-as" => Self::SelectionCopyAs,
            "selection-numbers" => Self::SelectionNumbers,
            "session-restored" => Self::SessionRestored,
            "session-unknown" => Self::SessionUnknown,
            "session-not-loaded" => Self::SessionNotLoaded,
            "session-not-saving" => Self::SessionNotSaving,
            "session-too-large" => Self::SessionTooLarge,
            "session-quit" => Self::SessionQuit,
            "session-turn-off" => Self::SessionTurnOff,
            "session-production" => Self::SessionProduction,
            "history" => Self::History,
            "history-failed" => Self::HistoryFailed,
            "history-script" => Self::HistoryScript,
            "history-filter" => Self::HistoryFilter,
            "history-empty" => Self::HistoryEmpty,
            "history-no-match" => Self::HistoryNoMatch,
            "history-damaged" => Self::HistoryDamaged,
            "history-off" => Self::HistoryOff,
            _ if name.starts_with("transaction-") => {
                Self::Transaction(TransactionShot::parse(name)?)
            }
            _ if let Some(shot) = BackgroundShot::parse(name) => Self::Background(shot),
            _ if let Some(shot) = UpdateShot::parse(name) => Self::Update(shot),
            _ if let Some(shot) = PortionShot::parse(name) => Self::Portions(shot),
            _ if let Some(shot) = GridShot::parse(name) => Self::Grid(shot),
            _ if let Some(shot) = KeyShot::parse(name) => Self::Keys(shot),
            _ if let Some(shot) = scenario_tls::parse(name) => Self::Tls(shot),
            _ if let Some(shot) = scenario_ssh::parse(name) => Self::Ssh(shot),
            _ if let Some(shot) = scenario_parameters::parse(name) => Self::Parameters(shot),
            _ if let Some(shot) = QuestionShot::parse(name) => Self::Question(shot),
            _ if let Some(shot) = ShareShot::parse(name) => Self::Share(shot),
            _ => match (scenario_dialogs::parse(name), ExportShot::parse(name)) {
                (Some(shot), _) => Self::Dialog(shot),
                (None, Some(shot)) => Self::Export(shot),
                (None, None) => match scenario_value::parse(name) {
                    Some(shot) => Self::Value(shot),
                    None => Self::Details(scenario_details::parse(name)?),
                },
            },
        };
        Some(scenario)
    }

    /// Whether the scenario starts on a Core without saved connections.
    pub fn starts_empty(self) -> bool {
        self == Self::Empty
    }

    /// Whether a column leads along two keys.
    pub fn has_two_keys(self) -> bool {
        matches!(self, Self::Keys(KeyShot::Several))
    }

    /// Whether the Core loads results in portions.
    pub fn loads_in_portions(self) -> bool {
        match self {
            Self::Portions(_) => true,
            Self::Grid(shot) => shot.loads_in_portions(),
            _ => false,
        }
    }

    /// Restored before the first event, as a real start would be.
    fn session(self) -> Option<ScenarioSession> {
        let restored = match self {
            Self::SessionRestored | Self::SessionTurnOff => restored::tabs(),
            Self::SessionUnknown => restored::unknown_connection(),
            Self::SessionNotLoaded => restored::table(),
            Self::SessionProduction => restored::production(),
            Self::SessionNotSaving => return Some(restored::saving_nothing()),
            Self::SessionTooLarge
            | Self::SessionQuit
            | Self::Settings
            | Self::SettingsFormat
            | Self::SettingsLimits => restored::empty(),
            _ => return None,
        };
        Some(ScenarioSession {
            restored,
            saving_fails: false,
        })
    }

    /// Whether the scenario runs on a Core that refuses to save.
    pub fn saving_fails(self) -> bool {
        self.session().is_some_and(|session| session.saving_fails)
    }

    /// Whether the Core starts with the sample query history.
    pub fn has_history(self) -> bool {
        matches!(
            self,
            Self::History
                | Self::HistoryFailed
                | Self::HistoryScript
                | Self::HistoryFilter
                | Self::HistoryNoMatch
                | Self::HistoryDamaged
        ) || self.has_parameter_history()
    }

    /// Whether the history also has a run with parameter values.
    pub fn has_parameter_history(self) -> bool {
        matches!(self, Self::Parameters(shot) if shot.history())
    }

    /// Whether the history says that its file was damaged.
    pub fn history_was_damaged(self) -> bool {
        self == Self::HistoryDamaged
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
                | Self::Folders
                | Self::FolderSearch
                | Self::FolderPicker
                | Self::SessionProduction
        ) || matches!(self, Self::Dialog(shot) if shot.production())
            || matches!(self, Self::Parameters(shot) if shot.production())
            || matches!(self, Self::Export(shot) if shot.production())
    }

    /// Whether the connections cover every environment, over a long catalog.
    pub fn uses_environments(self) -> bool {
        matches!(self, Self::TreePinned(_))
    }

    /// Whether the connections are in folders: two in the first, the second one empty.
    pub fn uses_folders(self) -> bool {
        matches!(
            self,
            Self::Share(ShareShot::Export | ShareShot::ExportDone)
                | Self::Folders
                | Self::FolderMenu
                | Self::ConnectionInFolderMenu
                | Self::FolderName
                | Self::MoveToFolder
                | Self::FolderDrag
                | Self::FolderSearch
                | Self::FolderPicker
                | Self::SessionProduction
        )
    }

    fn steps(self) -> Vec<Step> {
        use Step::*;
        match self {
            Self::Portions(shot) => shot.steps(),
            Self::Grid(shot) => shot.steps(),
            Self::Keys(shot) => shot.steps(),
            Self::Question(shot) => {
                let mut staged = Self::BrowseEditing.steps();
                // @NOTE: the conflicting edit of that scenario is not needed here.
                staged.truncate(5);
                shot.steps(staged)
            }
            Self::SessionProduction => Vec::new(),
            Self::Value(shot) => shot.steps(),
            Self::Details(shot) => vec![Connect, ExpandPublic, OpenDetails(shot)],
            Self::Empty => vec![],
            Self::History | Self::HistoryEmpty | Self::HistoryDamaged => history(vec![]),
            Self::HistoryOff => {
                let mut steps = vec![Step::TurnHistoryOff];
                steps.extend(history(vec![]));
                steps
            }
            Self::HistoryFailed => history(vec![Key("down")]),
            Self::HistoryScript => history(vec![Key("down"), Key("down"), Key("down")]),
            Self::HistoryFilter => history(vec![ShowHistoryFilter]),
            Self::HistoryNoMatch => history(vec![TypeHistory("invoices")]),
            Self::Dialog(shot) => shot.steps(),
            Self::Tls(shot) => shot.steps(),
            Self::Ssh(shot) => shot.steps(),
            Self::Parameters(shot) => shot.steps(),
            Self::Share(shot) => shot.steps(),
            Self::Connected => vec![Connect, ExpandPublic, Sql("select 24"), RunAll],
            Self::Look(setting) => look(setting),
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
            Self::Search => vec![Connect, ExpandPublic, OpenUsers, OpenSearch],
            Self::SearchQuery => vec![
                Connect,
                Sql("select 1"),
                // @NOTE: the virtual pointer rests mid-screen, over the list.
                Hover((20.0, 880.0)),
                OpenSearch,
                TypeSearch("or"),
            ],
            Self::SearchDisconnected => vec![OpenSearch, TypeSearch("local")],
            Self::SearchReveal => {
                vec![Connect, OpenSearch, TypeSearch("order_total"), Key("enter")]
            }
            Self::SeveralCursors => several_cursors(),
            Self::ErrorUnderline => vec![
                Connect,
                Sql("select 1;\nselect 2;\nfail nonexistent_column"),
                RunAll,
            ],
            Self::Background(shot) => shot.steps(),
            Self::Update(shot) => shot.steps(),
            Self::Export(shot) => shot.steps(),
            Self::Transaction(shot) => shot.steps(),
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
            Self::MenuGo => menu(3),
            Self::MenuConnection => menu(4),
            Self::MenuQuery => menu(5),
            Self::MenuData => {
                let mut steps = vec![Connect, ExpandPublic, OpenUsers];
                steps.extend(menu(6));
                steps
            }
            Self::MenuHelp => menu(7),
            Self::SaveConflict => vec![Connect, Sql("select 1"), SaveConflict],
            Self::SessionRestored | Self::SessionUnknown => vec![Connect],
            Self::SessionNotLoaded | Self::SessionNotSaving => vec![],
            Self::SessionTooLarge => vec![Connect, TooLargeText],
            Self::SessionQuit => vec![
                Connect,
                TooLargeText,
                Do(|window, cx| window.dispatch_action(Quit.boxed_clone(), cx)),
            ],
            Self::SessionTurnOff => vec![
                Connect,
                Do(|window, cx| window.dispatch_action(OpenSettings.boxed_clone(), cx)),
                TurnSavingOff,
            ],
            Self::Settings => vec![
                Connect,
                Do(|window, cx| window.dispatch_action(OpenSettings.boxed_clone(), cx)),
            ],
            Self::SettingsFormat => vec![
                Connect,
                Set(Setting::FormatStyle(FormatLayout::River)),
                Set(Setting::FormatKeywords(KeywordCase::Lower)),
                Do(|window, cx| window.dispatch_action(OpenSettings.boxed_clone(), cx)),
            ],
            Self::SettingsLimits => vec![
                Connect,
                ChangeLimits,
                Do(|window, cx| window.dispatch_action(OpenSettings.boxed_clone(), cx)),
                Do(scroll_dialog_to_end),
                Click(LIMITS_BUTTON),
            ],
            Self::TreeColumns => tree_columns(),
            Self::TreePinned(density) => super::scenario_tree::steps(density),
            Self::TreeGroups(shot) => super::scenario_groups::steps(shot),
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
                Sql("begin;\nselect 3"),
                RunAll,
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
                Step::ShowTab(DialogTab::Environment),
                PickEnvironment(EnvironmentChoice::Custom),
            ],
            Self::EnvironmentMenu => vec![
                Do(|window, cx| window.dispatch_action(NewConnection.boxed_clone(), cx)),
                Step::ShowTab(DialogTab::Environment),
                Click(ENVIRONMENT_PICKER),
            ],
            Self::KeyTooltip => vec![Connect, ExpandPublic, OpenUsers, Hover(KEY_COLUMN_HEADER)],
            Self::Folders => vec![Connect, Sql("select 1"), RunAll],
            Self::FolderMenu => vec![RightClick(FOLDER_ROW)],
            Self::ConnectionInFolderMenu => vec![RightClick(FOLDERED_ROW)],
            Self::FolderName => vec![
                Do(|window, cx| window.dispatch_action(NewFolder.boxed_clone(), cx)),
                Type("client a"),
                Key("enter"),
            ],
            Self::MoveToFolder => vec![Do(|window, cx| {
                window.dispatch_action(MoveToFolder.boxed_clone(), cx);
            })],
            Self::FolderDrag => vec![Drag(ROOT_ROW, ABOVE_SECOND_CONNECTION)],
            Self::FolderSearch => vec![OpenSearch, TypeSearch("local")],
            Self::FolderPicker => {
                vec![Connect, Sql("select 1"), Click(CONNECTION_SELECTOR)]
            }
            Self::SuggestTables => typing("select * from u"),
            Self::SuggestColumns => typing("select * from users u where u."),
            Self::SuggestMissing => typing("select * from tmp_x t where t."),
            Self::ResultMany => vec![Connect, ExpandPublic, Sql(THIRTY_SELECTS), RunAll],
            Self::ResultTruncated => vec![Connect, Sql("select 9000000"), RunAll],
            Self::SelectionRange => vec![
                Connect,
                Sql("select 40 6"),
                RunAll,
                Drag(RESULT_CELL, RESULT_CELL_BELOW),
            ],
            Self::SelectionRows => vec![
                Connect,
                ExpandPublic,
                OpenUsers,
                Drag(THIRD_ROW_NUMBER, SIXTH_ROW_NUMBER),
            ],
            Self::SelectionColumn => vec![
                Connect,
                ExpandPublic,
                OpenUsers,
                Click(KEY_COLUMN_HEADER),
                Key("ctrl-c"),
            ],
            Self::SelectionCopyAs => vec![
                Connect,
                Sql("select 40 6"),
                RunAll,
                Drag(RESULT_CELL, RESULT_CELL_BELOW),
                Key("ctrl-shift-c"),
            ],
            Self::SelectionNumbers => vec![
                Connect,
                ExpandPublic,
                OpenUsers,
                Key("alt-insert"),
                Drag(THIRD_ROW_NUMBER, SIXTH_ROW_NUMBER),
            ],
        }
    }
}

fn history(then: Vec<Step>) -> Vec<Step> {
    let mut steps = vec![Step::Key("ctrl-shift-h")];
    steps.extend(then);
    steps
}

// @NOTE: typed key by key, since only typing opens the suggestions.
fn typing(script: &'static str) -> Vec<Step> {
    use Step::*;
    vec![Connect, Sql(""), Type(script)]
}

// @NOTE: F10 opens the first menu and each arrow moves one to the right.
fn menu(index: usize) -> Vec<Step> {
    use Step::*;
    let mut steps = vec![Connect, Sql("select 1"), Key("f10")];
    steps.extend((0..index).map(|_| Key("right")));
    steps
}

// @NOTE: one key per step, so each level has loaded before the next key.
/// Four cursors on one name, taken one Ctrl+D at a time.
fn several_cursors() -> Vec<Step> {
    use Step::*;
    let script = "select\n  customer_id,\n  sum(total) as total\nfrom app.orders\n\
                  where customer_id > 0\ngroup by customer_id\norder by customer_id;";
    let mut steps = vec![
        Connect,
        ExpandPublic,
        Sql(script),
        Key("ctrl-home"),
        Key("down"),
    ];
    steps.extend([Key("end"), Key("left")]);
    steps.extend([Key("ctrl-d"), Key("ctrl-d"), Key("ctrl-d"), Key("ctrl-d")]);
    steps
}

fn look(setting: Setting) -> Vec<Step> {
    let mut steps = vec![Step::Set(setting)];
    steps.extend(tree_columns());
    steps.extend([Step::Sql("select 40 13"), Step::RunAll]);
    steps
}

fn tree_columns() -> Vec<Step> {
    use Step::*;
    vec![
        Connect,
        ExpandPublic,
        Key("right"),
        // @NOTE: the first Down on a tree with nothing selected only selects its first row.
        Key("down"),
        Key("down"),
        Key("right"),
        Key("down"),
        Key("right"),
    ]
}

pub(super) enum Step {
    Connect,
    ExpandPublic,
    OpenUsers,
    OpenSamples,
    Set(Setting),
    ShowValue(ValueShot),
    OpenDetails(DetailShot),
    PickEnvironment(EnvironmentChoice),
    Environment(EnvironmentPick),
    DialogKind(DatabaseKind),
    ShowTab(DialogTab),
    SubmitDialog,
    Tls(TlsStep),
    Ssh(SshStep),
    /// The text of one field of the values dialog.
    FillParameter(usize, &'static str),
    /// The export dialog for a statement no fake result comes from.
    OpenExport(&'static str),
    /// A save that found its file changed.
    SaveConflict,
    /// The format the next export dialog opens with.
    ExportAs(ExportKind),
    Sql(&'static str),
    /// Two limits off their defaults, one of them past what X11 pastes.
    ChangeLimits,
    RunAll,
    Edit {
        row: usize,
        text: &'static str,
    },
    CommitEdit,
    Do(fn(&mut Window, &mut gpui::App)),
    OpenSearch,
    TypeSearch(&'static str),
    Click((f32, f32)),
    /// Presses at the first point and holds the pointer over the second.
    Drag((f32, f32), (f32, f32)),
    RightClick((f32, f32)),
    Hover((f32, f32)),
    Key(&'static str),
    Type(&'static str),
    TooLargeText,
    TurnSavingOff,
    TypeHistory(&'static str),
    ShowHistoryFilter,
    TurnHistoryOff,
    /// The active tab's transaction, as if it had opened this many minutes ago.
    AgeTransaction(u64),
    UseConnection(ConnectionId),
    Resize(f32),
    Portion(PortionStep),
    Background(BackgroundStep),
    Update(UpdateShot),
    Grid(GridStep),
    Keys(KeyStep),
    /// What no key or action reaches.
    Workspace(fn(&mut super::Workspace, &mut Window, &mut Context<super::Workspace>)),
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
        // @NOTE: after the language, so the notices are told in it, and before any event.
        if let Some(session) = scenario.session() {
            self.restore_session(session.restored, window, cx);
        }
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
            Step::ExpandPublic => self.expand_first_row(window, cx),
            Step::OpenUsers => self.open_table(POSTGRES, users_table(), window, cx),
            Step::Set(setting) => self.change_setting(*setting, window, cx),
            Step::OpenSamples => self.open_table(POSTGRES, samples_table(), window, cx),
            Step::ShowValue(shot) => self.show_sample_value(*shot, window, cx),
            Step::OpenDetails(shot) => {
                if let Some(width) = shot.tab_width() {
                    let width = width + self.session.explorer_width;
                    window.resize(size(px(width), px(900.0)));
                }
                match shot.target() {
                    Some((table, view)) => self.open_table_on(POSTGRES, table, view, window, cx),
                    None => self.open_routine(POSTGRES, scenario_details::routine(), window, cx),
                }
            }
            Step::SaveConflict => self.show_save_conflict(cx),
            Step::OpenExport(sql) => {
                let origin = ResultOrigin {
                    connection: POSTGRES,
                    tab: self.state.read(cx).tabs.active().map(|tab| tab.id),
                    sql: (*sql).to_string(),
                    values: crate::state::RunValues::AS_WRITTEN,
                };
                let (state, sink) = (self.state.clone(), self.sink.clone());
                export_dialog::open(state, sink, origin, None, window, cx);
            }
            Step::ExportAs(kind) => {
                self.state
                    .update(cx, |state, _| state.export_format = *kind);
            }
            Step::PickEnvironment(choice) => {
                if let Some(dialog) = self.connection_dialog() {
                    let pick = EnvironmentPick::Choice(*choice);
                    dialog.update(cx, |dialog, cx| dialog.pick_environment(pick, window, cx));
                }
            }
            Step::Environment(_) | Step::DialogKind(_) | Step::ShowTab(_) | Step::SubmitDialog => {
                self.apply_dialog_step(step, window, cx)
            }
            Step::Tls(step) => self.apply_tls_step(*step, window, cx),
            Step::Ssh(step) => self.apply_ssh_step(*step, window, cx),
            Step::FillParameter(index, text) => self.fill_parameter(*index, text, window, cx),
            Step::Sql(script) => {
                if let Some(editor) = self.active_editor(cx) {
                    editor.update(cx, |editor, cx| {
                        editor.set_text(script, window, cx);
                        editor.focus(window, cx);
                    });
                }
            }
            Step::ChangeLimits => self.change_limits(
                vec![(LimitKey::RowsPerLoad, 500), (LimitKey::CopyMb, 20)],
                cx,
            ),
            Step::RunAll => self.run(RunMode::All, window, cx),
            Step::Edit { row, text } => self.edit_users_cell(*row, text, window, cx),
            Step::CommitEdit => {
                if let Some(panel) = self.active_browse(cx) {
                    panel.update(cx, |panel, cx| panel.commit_edit(window, cx));
                }
            }
            Step::OpenSearch => self.open_search("", window, cx),
            Step::TypeSearch(text) => {
                if let Some(search_box) = self.search_box.upgrade() {
                    search_box.update(cx, |search_box, cx| search_box.type_text(text, window, cx));
                }
            }
            Step::TooLargeText => {
                if let Some(editor) = self.active_editor(cx) {
                    let script = "select 1;\n".repeat(600_000);
                    editor.update(cx, |editor, cx| editor.set_text(&script, window, cx));
                }
            }
            Step::TurnSavingOff => self.ask_to_set_session_saving(false, window, cx),
            Step::TypeHistory(text) => {
                if let Some(dialog) = self.history_dialog.upgrade() {
                    dialog.update(cx, |dialog, cx| dialog.type_text(text, window, cx));
                }
            }
            Step::TurnHistoryOff => {
                self.state
                    .update(cx, |state, _| state.history.set_keeping(false));
            }
            Step::ShowHistoryFilter => {
                if let Some(dialog) = self.history_dialog.upgrade() {
                    dialog.update(cx, |dialog, cx| dialog.show_filter(window, cx));
                }
            }
            Step::AgeTransaction(minutes) => self.age_transaction(*minutes, window, cx),
            Step::UseConnection(connection) => self.use_connection(*connection, cx),
            Step::Resize(width) => window.resize(size(px(*width), px(900.0))),
            Step::Grid(step) => self.apply_grid_step(*step, window, cx),
            Step::Keys(step) => self.apply_key_step(*step, window, cx),
            Step::Portion(step) => self.apply_portion_step(*step, window, cx),
            Step::Background(step) => self.apply_background_step(*step, window, cx),
            Step::Update(shot) => self.apply_update_shot(*shot, window, cx),
            Step::Workspace(run) => run(self, window, cx),
            Step::Do(_)
            | Step::Click(_)
            | Step::RightClick(_)
            | Step::Hover(_)
            | Step::Drag(..)
            | Step::Key(_)
            | Step::Type(_) => {}
        }
    }

    fn apply_dialog_step(&mut self, step: &Step, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.connection_dialog() else {
            return;
        };
        dialog.update(cx, |dialog, cx| match step {
            Step::Environment(pick) => dialog.pick_environment(pick.clone(), window, cx),
            Step::DialogKind(kind) => dialog.set_kind(*kind, window, cx),
            Step::ShowTab(tab) => dialog.show_tab(*tab, window, cx),
            Step::SubmitDialog => dialog.submit(window, cx),
            _ => {}
        });
    }

    /// Expands the first connection and its first schema, as the arrow keys would.
    pub(super) fn expand_first_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tree = self.explorer.read(cx).tree().clone();
        tree.update(cx, |tree, cx| {
            tree.set_selected_index(Some(0), cx);
            tree.focus(window, cx);
        });
    }

    pub(super) fn edit_users_cell(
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
        Step::Type(script) => type_text(script, window, cx),
        Step::Do(action) => action(window, cx),
        Step::Click(target) => click(*target, MouseButton::Left, window, cx),
        Step::RightClick(target) => click(*target, MouseButton::Right, window, cx),
        Step::Hover(target) => hover(*target, window, cx),
        Step::Drag(from, to) => drag(*from, *to, window, cx),
        _ => {}
    }
}

pub(super) fn press(key: &'static str, window: &mut Window, cx: &mut gpui::App) {
    if let Ok(keystroke) = Keystroke::parse(key) {
        window.dispatch_keystroke(keystroke, cx);
    }
}

pub(super) fn type_text(script: &str, window: &mut Window, cx: &mut gpui::App) {
    for character in script.chars() {
        let key = if character == ' ' {
            "space".to_string()
        } else {
            character.to_string()
        };
        let keystroke = Keystroke {
            key,
            key_char: Some(character.to_string()),
            ..Keystroke::default()
        };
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

/// Turns the wheel over a dialog taller than the window until its last row shows.
pub(super) fn scroll_dialog_to_end(window: &mut Window, cx: &mut gpui::App) {
    let position = (720.0, 450.0);
    hover(position, window, cx);
    let wheel = ScrollEvent {
        position: point(px(position.0), px(position.1)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-4000.0))),
        ..Default::default()
    };
    window.dispatch_event(PlatformInput::Scroll(wheel), cx);
}

fn drag(from: (f32, f32), to: (f32, f32), window: &mut Window, cx: &mut gpui::App) {
    hover(from, window, cx);
    let down = MouseDownEvent {
        button: MouseButton::Left,
        position: point(px(from.0), px(from.1)),
        click_count: 1,
        ..Default::default()
    };
    window.dispatch_event(PlatformInput::MouseDown(down), cx);
    for (x, y) in [(from.0 + 8.0, from.1), to] {
        let moved = MouseMoveEvent {
            position: point(px(x), px(y)),
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        };
        window.dispatch_event(PlatformInput::MouseMove(moved), cx);
    }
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

pub(super) fn users_table() -> TableName {
    TableName {
        schema: "public".to_string(),
        name: "users".to_string(),
    }
}

async fn pause(cx: &mut AsyncWindowContext, duration: Duration) {
    cx.background_executor().timer(duration).await;
}

impl Workspace {
    fn show_save_conflict(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let Some(tab) = state.tabs.active() else {
                return;
            };
            state.query_conflict = Some(crate::state::Conflict {
                tab: tab.saved,
                file: std::path::PathBuf::from("/home/user/Documents/DBased/Query 1.sql"),
                problem: dbased_commands::FileConflict::Changed,
            });
            cx.notify();
        });
    }
}
