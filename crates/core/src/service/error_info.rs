use dbased_commands::{DatabaseError, ErrorInfo, ErrorKind, IdentityProblem, ParameterRefusal};
use dbased_sql::ValueRefusal;

use crate::{CertificateFailure, CoreError, DatabaseErrorInfo};

/// The only mapping from `CoreError` to the contract's error shape (docs/PROJECT.md 3.4).
/// Messages come from `Display`, which never includes secrets or user SQL.
pub fn error_info(error: &CoreError) -> ErrorInfo {
    let database = match error {
        CoreError::Database(info) | CoreError::CommitRolledBack(info) => Some(database_error(info)),
        _ => None,
    };
    ErrorInfo {
        kind: error_kind(error),
        message: error.to_string(),
        database,
        identity: identity(error),
    }
}

fn identity(error: &CoreError) -> Option<Box<IdentityProblem>> {
    let CoreError::Certificate(problem) = error else {
        return None;
    };
    Some(Box::new(IdentityProblem::Certificate {
        names: problem.names.clone(),
        valid_from: problem.valid_from,
        valid_until: problem.valid_until,
    }))
}

pub(crate) fn database_error(info: &DatabaseErrorInfo) -> DatabaseError {
    DatabaseError {
        sqlstate: info.sqlstate.clone(),
        message: info.message.clone(),
        detail: info.detail.clone(),
        hint: info.hint.clone(),
        position: info.position,
    }
}

fn error_kind(error: &CoreError) -> ErrorKind {
    match error {
        CoreError::Connection(_) => ErrorKind::Connection,
        CoreError::Authentication(_) => ErrorKind::Authentication,
        CoreError::Tls(_) => ErrorKind::Tls,
        CoreError::TlsUnsupported => ErrorKind::TlsUnsupported,
        CoreError::Certificate(problem) => match problem.failure {
            CertificateFailure::UnknownAuthority => ErrorKind::TlsUnknownAuthority,
            CertificateFailure::WrongName => ErrorKind::TlsWrongName,
            CertificateFailure::OutsideDates => ErrorKind::TlsExpired,
            CertificateFailure::SelfSigned => ErrorKind::TlsSelfSigned,
        },
        CoreError::SshUnsupported(_) => ErrorKind::SshUnsupported,
        CoreError::Timeout(_) | CoreError::ConnectTimeout(_) => ErrorKind::Timeout,
        CoreError::Configuration(_) => ErrorKind::Configuration,
        CoreError::Database(_) => ErrorKind::Database,
        CoreError::Protocol(_) => ErrorKind::Protocol,
        CoreError::SessionClosed(_) => ErrorKind::SessionClosed,
        CoreError::CancelFailed(_) => ErrorKind::CancelFailed,
        CoreError::NotImplemented(_) => ErrorKind::NotImplemented,
        CoreError::Unsupported(_) => ErrorKind::Unsupported,
        CoreError::PasswordRequired => ErrorKind::PasswordRequired,
        CoreError::UnknownConnection => ErrorKind::UnknownConnection,
        CoreError::UnknownTab => ErrorKind::UnknownTab,
        CoreError::TabBusy => ErrorKind::TabBusy,
        CoreError::EmptyScript => ErrorKind::EmptyScript,
        CoreError::WriteNotConfirmed => ErrorKind::WriteNotConfirmed,
        CoreError::ImplicitCommit(statements) => ErrorKind::ImplicitCommit {
            statements: *statements,
        },
        CoreError::ParametersMissing(names) => ErrorKind::ParametersMissing {
            names: names.clone(),
        },
        CoreError::ParametersNotAllowed { statement, reason } => ErrorKind::ParametersNotAllowed {
            statement: *statement,
            reason: match reason {
                ValueRefusal::Statement => ParameterRefusal::Statement,
                ValueRefusal::ReadsStatementBefore => ParameterRefusal::ReadsStatementBefore,
            },
        },
        CoreError::ParameterInvalid(name) => ErrorKind::ParameterInvalid { name: name.clone() },
        CoreError::NoTransaction => ErrorKind::NoTransaction,
        CoreError::TransactionAborted => ErrorKind::TransactionAborted,
        CoreError::TransactionLost => ErrorKind::TransactionLost,
        CoreError::CommitUnknown => ErrorKind::CommitUnknown,
        CoreError::CommitRolledBack(_) => ErrorKind::CommitRolledBack,
        CoreError::CommitCancelled => ErrorKind::CommitCancelled,
        CoreError::UnknownBrowse => ErrorKind::UnknownBrowse,
        CoreError::BrowseBusy => ErrorKind::BrowseBusy,
        CoreError::StaleBrowse => ErrorKind::StaleBrowse,
        CoreError::InvalidChange(_) => ErrorKind::InvalidChange,
        CoreError::UnknownResult => ErrorKind::UnknownResult,
        CoreError::InvalidSelection(_) => ErrorKind::InvalidSelection,
        CoreError::Storage(_) => ErrorKind::Storage,
        CoreError::SessionStorage { problem, .. } => ErrorKind::SessionStorage(*problem),
        CoreError::HistoryStorage { problem, .. } => ErrorKind::HistoryStorage(*problem),
        CoreError::SecretStore(_) => ErrorKind::SecretStore,
        CoreError::Internal(_) => ErrorKind::Internal,
    }
}
