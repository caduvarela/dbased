//! Contract between the UI and the core: commands going in, events coming out.
//! This crate depends on neither of them.

mod bridge;
mod browse;
mod command;
mod copy;
mod count;
mod details;
mod dto;
mod environment;
mod error;
mod event;
mod export;
mod folder;
mod history;
mod identity;
mod ids;
mod limits;
mod object_names;
mod parameters;
mod query_file;
mod sentences;
mod session;
mod setting;
mod share;
mod sort;
mod transaction;
mod update;
mod value;
mod value_order;
mod viewer;

#[cfg(feature = "fake")]
pub mod fake;

pub use bridge::{CoreLink, UiLink, bridge};
pub use browse::{
    ApplyOutcome, BrowseColumn, BrowseEnd, BrowseId, BrowseInfo, BrowseReadOnly, CellEdit,
    ChangeCounts, ChangeKind, ChangeRejection, ChangeSet, ColumnOrigin, ColumnReadOnly, EditValue,
    FilterCondition, KeyMode, LoadedRows, RowChange, RowFilter, RowIdentity, TableName,
};
pub use command::Command;
pub use copy::{CopiedText, CopyFormat, CopyNote, CopyOutcome, CopySelection};
pub use count::{CountOutcome, CountTarget, RowCount};
pub use details::{
    ColumnDetail, ColumnExtra, Ddl, DdlGap, DdlNote, DdlOrigin, DetailLimit, DetailObject,
    DetailSection, DetailUnavailable, Details, IndexColumn, IndexCondition, IndexDetail,
    IndexKeyKind, IndexState, KeyDetail, KeyKind, KeyState, ObjectSize, ObjectSummary,
    ReferenceDetail, ReferentialAction, RelationKind, RowEstimate, TriggerDetail, TriggerEnabled,
    TriggerEvent, TriggerTiming,
};
pub use dto::{
    ConnectionSettings, ConnectionState, ConnectionSummary, CsvOptions, DatabaseKind, Endpoint,
    ExecuteTarget, ExecutionStatus, ExportStatus, FileEndpoint, ListLimit, MetadataItem,
    MetadataItemKind, MetadataNode, PasswordSource, PasswordUpdate, PathProblem, ResultOutcome,
    ResultStatus, ServerEndpoint, ServerKind, SessionResetReason, SessionState, StatementSpan,
    TlsMode,
};
pub use environment::{ENVIRONMENT_NAME_LIMIT, Environment, EnvironmentColor};
pub use error::{DatabaseError, ErrorInfo, ErrorKind, ParameterRefusal};
pub use event::Event;
pub use export::{EXCEL_MAX_COLUMNS, ExportFormat, ExportNote, table_name_parts};
pub use folder::{FOLDER_NAME_LIMIT, FolderSummary, check_folder_name};
pub use history::{
    HistoryCursor, HistoryEntry, HistoryId, HistoryNotice, HistoryOutcome, HistoryPage,
    HistoryProblem, HistoryQuery, HistoryRows, LocalTime,
};
pub use identity::{
    HostKey, IdentityProblem, KnownKey, NetworkCause, SshLogin, SshLoginProblem, SshRefusal,
    SshSecret, SshTunnel,
};
pub use ids::{ConnectionId, FolderId, RequestId, ResultId, SavedTabId, TabId};
pub use limits::{
    Correction, FileValue, LIMIT_SPECS, LIMITS_TABLE, LimitGroup, LimitKey, LimitSpec, LimitUnit,
    Limits,
};
pub use object_names::{
    ColumnInfo, ObjectKind, ObjectName, ObjectNames, SchemaObjects, TableColumns,
};
pub use parameters::{
    Parameter, ParameterKind, ParameterText, ParameterValue, Parameters, SavedParameter,
    SavedParameterText, SavedValue, quotes_a_secret,
};
pub use query_file::{
    FileConflict, FileStamp, QUERY_EXTENSION, QueryTarget, QueryText, numbered_query_file,
    query_file_stem,
};
pub use sentences::CoreSentence;
pub use session::{
    CLOSED_TAB_LIMIT, PANE_DEPTH_LIMIT, PANE_SHARES, RestoredSession, SavedConnection, SavedEditor,
    SavedNode, SavedPane, SavedPanel, SavedSide, SavedTab, SavedText, SavedWindow, SessionLayout,
    SessionNotice, SplitDirection, StorageProblem,
};
pub use setting::{SettingValue, SettingsTable};
pub use share::{
    ConnectionsFileProblem, ImportAction, ImportCounts, ImportFound, ImportInvalid, ImportPlan,
    ImportPlanId, ImportWarning, PlannedConnection, PlannedFolder,
};
pub use sort::{SortDirection, SortKey};
pub use transaction::{TransactionEnd, TransactionInfo, TransactionMode};
pub use update::{AvailableUpdate, DownloadedUpdate, InstallKind, UpdateProblem, UpdateStep};
pub use value::{ColumnMeta, Value};
pub use value_order::sorted_order;
pub use viewer::{
    OpenAs, SaveSource, SaveTarget, ValuePart, file_stem, safe_file_stem, shortened, stored_bytes,
};

/// Channel capacities from docs/PROJECT.md 11.1.
pub const COMMAND_CAPACITY: usize = 256;
pub const EVENT_CAPACITY: usize = 1024;

#[cfg(test)]
mod tests;
