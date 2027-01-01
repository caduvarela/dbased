//! View models of the UI, free of GPUI so they can be unit tested (docs/PROJECT.md 6.2, 7.1).

mod at_risk;
pub mod background;
mod browse;
mod column_fit;
mod connection_flow;
mod connection_form;
mod connections;
mod copy;
mod details;
mod error_marker;
mod explorer;
mod export;
mod format;
mod glide;
#[cfg(not(feature = "table-grid"))]
mod grid_layout;
mod grid_selection;
mod history;
mod ids;
mod links;
mod matcher;
mod name_index;
mod name_indexes;
pub mod occurrences;
mod parameters;
mod results;
mod retry;
mod search;
mod session;
mod share;
mod ssh_flow;
mod ssh_form;
mod staging;
pub mod suggest;
mod tabs;
mod total;
mod tracked;
mod transaction;
mod trouble;
mod ui_state;
pub mod updates;
mod value_follow;
mod value_viewer;
mod window_cache;

pub use at_risk::{WorkAtRisk, staged_consequence};
pub use browse::{BrowseModel, Filtered};
pub use column_fit::{MEASURED_CELLS, fit_content_width, longest_texts};
pub use connection_flow::{CreateFileStatus, PendingExecute, SaveStatus, TestStatus};
pub use connection_form::{
    ConnectionForm, EnvironmentChoice, FormErrors, may_be_unencrypted, tls_explanation, tls_label,
};
pub use connections::{kind_label, state_label};
pub use copy::{CopyModel, CopyStatus, copy_line, copy_problem, copy_selection, selection_text};
#[cfg(any(test, feature = "scenarios"))]
pub use details::Routine;
pub use details::{DetailView, SourceObject, table_is_locked};
pub use explorer::{ExplorerNode, NodeActivity, NodeKey, NodeKind, RevealTarget};
pub use export::{
    Delimiter, ExportForm, ExportJob, ExportKind, ExportPhase, ResultOrigin, with_extension,
};
pub use format::{
    ValueKind, copy_text, display_edit_value, format_bytes, format_count, is_numeric_type,
    value_kind,
};
pub use glide::Glide;
#[cfg(not(feature = "table-grid"))]
pub use grid_layout::edge_speed;
#[cfg(not(feature = "table-grid"))]
pub use grid_layout::{GridHit, GridLayout, RowAlign, fitted_width};
pub use grid_selection::{Extent, GridSelection};
#[cfg(not(feature = "table-grid"))]
pub use grid_selection::{GridMove, GridTarget, SelectModifiers, SelectionDrag};
pub use history::{HistoryContent, HistoryModel, HistoryRow, Line, first_match, preview};
pub use links::{BackLink, GridLinks, KeyLink, SourceTable, source_tables};
pub use name_index::{NameIndex, is_routine};
pub use parameters::{
    HIDDEN, RunValues, ShownValue, StripEntry, bare, join_list, parameter_text, shown_saved,
    split_list,
};
pub use results::{LoadAll, ResultModel};
pub use retry::{Retry, is_refusal, is_this_computer, retry_for};
pub use search::{
    COMMAND_PREFIX, CommandSource, RecentObject, RowKind, SearchResults, SearchRow, SearchSources,
    SectionTitle, Target, search,
};
pub use session::{ClosedTab, SaveFailure, SessionTracker, TextToSend};
pub use share::{ExportRow, ExportSelection, ImportChoices, Mark, ShareReply, allowed_actions};
pub use ssh_flow::{HostKeyQuestion, PasswordPrompt, Retest, Secret, Target as AskTarget};
pub use ssh_form::{LoginChoice, SshForm};
pub use staging::{RowRef, original_row};
pub use tabs::{Activity, TabStatus};
pub use total::{Total, counted_tooltip, estimate_text};
pub use transaction::{Departure, ImplicitQuestion, Leaving, OpenTransaction, TransactionNotice};
pub use ui_state::{
    Ask, Conflict, Direction, ExplorerItem, FolderSaveStatus, ParameterPrompt, PromptRow,
    RenameWatch, RunPlan, SearchStatus, SendFailure, UiState, WriteQuestion, WriteStatement,
};
pub use ui_state::{CHECK_UPDATES_KEY, SKIPPED_UPDATE_KEY};
pub use value_follow::{CellKey, ValueFollow};
pub use value_viewer::{SaveKind, VIEWER_WIDTH, ValueNotice, ViewerState};
pub use window_cache::{CellLookup, FetchRequest, WindowCache};
