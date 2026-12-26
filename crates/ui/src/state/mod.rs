//! View models of the UI, free of GPUI so they can be unit tested (docs/PROJECT.md 6.2, 7.1).

mod at_risk;
mod browse;
mod column_fit;
mod connection_flow;
mod connection_form;
mod connections;
mod error_marker;
mod explorer;
mod export;
mod format;
mod fuzzy;
mod glide;
mod ids;
mod results;
mod staging;
mod tabs;
mod ui_state;
mod window_cache;

pub use at_risk::{WorkAtRisk, rollback_consequence, staged_consequence};
pub use column_fit::{MEASURED_CELLS, fit_content_width, longest_texts};
pub use connection_flow::{CreateFileStatus, PendingExecute, SaveStatus, TestStatus};
pub use connection_form::{
    ConnectionForm, EnvironmentChoice, FormErrors, may_be_unencrypted, tls_explanation, tls_label,
};
pub use connections::{kind_label, state_label};
pub use explorer::{ExplorerNode, NodeActivity, NodeKey, NodeKind};
pub use export::{Delimiter, ExportForm, ExportJob, ExportPhase, ResultOrigin};
pub use format::{copy_text, display_edit_value, format_count, is_numeric_type};
pub use fuzzy::rank;
pub use glide::Glide;
pub use results::ResultModel;
pub use staging::{RowRef, original_row};
pub use tabs::TabStatus;
pub use ui_state::{SendFailure, UiState, WriteQuestion, WriteStatement};
pub use window_cache::{CellLookup, FetchRequest, WindowCache};
