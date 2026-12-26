//! Database logic. Must never depend on any UI crate.

pub mod browse;
mod driver;
pub mod drivers;
mod error;
mod files;
pub mod history;
pub mod opened_files;
mod service;
pub mod session;
mod user_sql;

pub use driver::{
    CancelHandle, CancelOutcome, CancelReason, Canceller, CloseReason, Column, ColumnSource,
    Driver, DriverFactory, NamedColumn, NamedSource, Routine, RoutineKind, RowSink, RowSinkMessage,
    Schema, Session, SessionContext, SessionHealth, SessionId, SessionLimits, SourceColumn,
    SourceTable, StatementOutcome, StatementStatus, TableRef, ViewRef,
};
pub use error::{CoreError, DatabaseErrorInfo};
pub use service::{
    ConnectionChange, ConnectionStore, Core, CoreDependencies, DefaultConnector, DriverConnector,
    InMemorySecretStore, KeychainSecretStore, SecretStore, Snapshot, StoredConnection, error_info,
};
pub use user_sql::UserSql;
