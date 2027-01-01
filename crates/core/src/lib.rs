//! Database logic. Must never depend on any UI crate.

mod bound_sql;
pub mod browse;
mod driver;
pub mod drivers;
mod error;
mod files;
pub mod history;
pub mod opened_files;
mod portion;
mod query_files;
mod saved_parameters;
mod service;
pub mod session;
pub mod ssh;
mod transaction;
mod update;
mod user_sql;

pub use driver::{
    CancelHandle, CancelOutcome, CancelPatience, CancelReason, Canceller, CloseReason, Column,
    ColumnSource, Driver, DriverFactory, NamedColumn, NamedSource, ObjectList, Routine,
    RoutineKind, RowSink, RowSinkMessage, Schema, Session, SessionContext, SessionHealth,
    SessionId, SessionLimits, SourceColumn, SourceTable, StatementOutcome, StatementStatus,
    TableRef, ViewRef,
};
pub use error::{CertificateFailure, CertificateProblem, CoreError, DatabaseErrorInfo};
pub use portion::{Portion, Resume};
pub use service::{
    ConnectOptions, ConnectionChange, ConnectionStore, Core, CoreDependencies, DefaultConnector,
    DriverConnector, InMemorySecretStore, KeychainSecretStore, SecretStore, Snapshot,
    StoredConnection, connect_in, error_info,
};
pub use transaction::{ControlReport, TransactionControl};
pub use update::{FailedUpdate, take_failed_update};
pub use user_sql::UserSql;
