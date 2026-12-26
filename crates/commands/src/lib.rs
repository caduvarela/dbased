//! Contract between the UI and the core: commands going in, events coming out.
//! This crate depends on neither of them.

mod bridge;
mod browse;
mod command;
mod dto;
mod error;
mod event;
mod ids;
mod object_names;
mod value;

#[cfg(feature = "fake")]
pub mod fake;

pub use bridge::{CoreLink, UiLink, bridge};
pub use browse::{
    ApplyOutcome, BrowseColumn, BrowseEnd, BrowseId, BrowseInfo, BrowseReadOnly, CellEdit,
    ChangeCounts, ChangeKind, ChangeRejection, ChangeSet, ColumnReadOnly, EditValue, KeyMode,
    LoadedRows, RowChange, RowIdentity, TableName,
};
pub use command::Command;
pub use dto::{
    ConnectionSettings, ConnectionState, ConnectionSummary, CsvOptions, DatabaseKind, Endpoint,
    ExecuteTarget, ExecutionStatus, ExportStatus, FileEndpoint, MetadataItem, MetadataItemKind,
    MetadataNode, PasswordSource, PasswordUpdate, PathProblem, ResultOutcome, ResultStatus,
    ServerEndpoint, ServerKind, SessionResetReason, SessionState, StatementSpan, TlsMode,
};
pub use error::{DatabaseError, ErrorInfo, ErrorKind};
pub use event::Event;
pub use ids::{ConnectionId, RequestId, ResultId, TabId};
pub use object_names::{
    ColumnInfo, OBJECT_NAME_LIMIT, ObjectKind, ObjectName, ObjectNames, SchemaObjects, TableColumns,
};
pub use value::{ColumnMeta, Value};

/// Channel capacities from docs/PROJECT.md 11.1.
pub const COMMAND_CAPACITY: usize = 256;
pub const EVENT_CAPACITY: usize = 1024;

#[cfg(test)]
mod tests;
