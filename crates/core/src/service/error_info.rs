use dbased_commands::{
    DatabaseError, ErrorInfo, ErrorKind, HostKey, IdentityProblem, KnownKey, ParameterRefusal,
    SshLoginProblem, SshRefusal, SshSecret,
};
use dbased_sql::ValueRefusal;

use crate::ssh::{LoginProblem, SecretKind, SshError, Unsupported};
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
    let problem = match error {
        CoreError::Certificate(problem) => problem,
        CoreError::Ssh(error) => return host_key_problem(error).map(Box::new),
        _ => return None,
    };
    Some(Box::new(IdentityProblem::Certificate {
        names: problem.names.clone(),
        valid_from: problem.valid_from,
        valid_until: problem.valid_until,
    }))
}

fn host_key_problem(error: &SshError) -> Option<IdentityProblem> {
    let (presented, known, may_trust) = match error {
        SshError::HostKeyUnknown { key, strict } => (key, None, !strict),
        SshError::HostKeyChanged { presented, known }
        | SshError::HostKeyRevoked { presented, known } => (presented, Some(known), false),
        _ => return None,
    };
    Some(IdentityProblem::HostKey {
        presented: HostKey {
            host: presented.host.clone(),
            port: presented.port,
            openssh: presented.openssh.clone(),
            fingerprint: presented.fingerprint.clone(),
        },
        known: known.map(|known| KnownKey {
            fingerprint: known.fingerprint.clone(),
            file: known.file.clone(),
            line: known.line,
            forgettable: known.in_own_file,
        }),
        may_trust,
    })
}

fn ssh_error_kind(error: &SshError) -> ErrorKind {
    match error {
        SshError::Unreachable { host, port, cause } => ErrorKind::SshUnreachable {
            server: format!("{host}:{port}"),
            cause: cause.clone(),
        },
        SshError::HostKeyUnknown { .. } => ErrorKind::SshHostKeyUnknown,
        SshError::HostKeyChanged { .. } => ErrorKind::SshHostKeyChanged,
        SshError::HostKeyRevoked { .. } => ErrorKind::SshHostKeyRevoked,
        SshError::SecretRequired(secret) => ErrorKind::SshSecretRequired(ssh_secret(secret)),
        SshError::LoginRefused(problem) => ErrorKind::SshLoginRefused(login_problem(problem)),
        SshError::ForwardingRefused => ErrorKind::SshForwardingRefused,
        SshError::TargetUnreachable { host, port } => ErrorKind::SshTargetUnreachable {
            target: format!("{host}:{port}"),
        },
        SshError::Unsupported(what) => ErrorKind::SshUnsupported(refusal(what)),
        SshError::Lost(cause) => ErrorKind::SshLost(cause.clone()),
        SshError::Config(_) | SshError::KeyFile { .. } => ErrorKind::Configuration,
        SshError::KnownHostsFile { .. } => ErrorKind::Storage,
        SshError::Socket(_) => ErrorKind::Internal,
        SshError::Protocol(_) => ErrorKind::Protocol,
    }
}

fn ssh_secret(secret: &SecretKind) -> SshSecret {
    match secret {
        SecretKind::Password => SshSecret::Password,
        SecretKind::Passphrase(file) => SshSecret::Passphrase(file.clone()),
    }
}

fn login_problem(problem: &LoginProblem) -> SshLoginProblem {
    match problem {
        LoginProblem::NoKeys => SshLoginProblem::NoKeys,
        LoginProblem::NoKeysWithAgent => SshLoginProblem::NoKeysWithAgent,
        LoginProblem::KeysRejected => SshLoginProblem::KeysRejected,
        LoginProblem::PasswordRejected => SshLoginProblem::PasswordRejected,
        LoginProblem::MethodNotAllowed => SshLoginProblem::MethodNotAllowed,
        LoginProblem::WrongPassphrase(file) => SshLoginProblem::WrongPassphrase(file.clone()),
    }
}

fn refusal(what: &Unsupported) -> SshRefusal {
    match what {
        Unsupported::Option(name) => SshRefusal::Option(name.clone()),
        Unsupported::SecondFactor => SshRefusal::SecondFactor,
        Unsupported::ServerName(name) => SshRefusal::ServerName(name.clone()),
        Unsupported::ConfigPath(path) => SshRefusal::ConfigPath(path.clone()),
    }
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
        CoreError::LoginRefused(_) => ErrorKind::LoginRefused,
        CoreError::Tls(_) => ErrorKind::Tls,
        CoreError::TlsUnsupported => ErrorKind::TlsUnsupported,
        CoreError::Certificate(problem) => match problem.failure {
            CertificateFailure::UnknownAuthority => ErrorKind::TlsUnknownAuthority,
            CertificateFailure::WrongName => ErrorKind::TlsWrongName,
            CertificateFailure::OutsideDates => ErrorKind::TlsExpired,
            CertificateFailure::SelfSigned => ErrorKind::TlsSelfSigned,
        },
        CoreError::Ssh(error) => ssh_error_kind(error),
        CoreError::SshUnsupported(_) => ErrorKind::SshUnsupported(SshRefusal::VerifiedMySql),
        CoreError::Timeout(_) => ErrorKind::Timeout,
        CoreError::ConnectTimeout(seconds) => ErrorKind::ConnectTimeout { seconds: *seconds },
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
        CoreError::LostWhileRunning => ErrorKind::LostWhileRunning,
        CoreError::SessionSettingsLost => ErrorKind::SessionSettingsLost,
        CoreError::CommitRolledBack(_) => ErrorKind::CommitRolledBack,
        CoreError::CommitCancelled => ErrorKind::CommitCancelled,
        CoreError::UnknownBrowse => ErrorKind::UnknownBrowse,
        CoreError::BrowseBusy => ErrorKind::BrowseBusy,
        CoreError::StaleBrowse => ErrorKind::StaleBrowse,
        CoreError::BrowseCancelled => ErrorKind::BrowseCancelled,
        CoreError::InvalidFilter => ErrorKind::InvalidFilter,
        CoreError::InvalidChange(_) => ErrorKind::InvalidChange,
        CoreError::UnknownResult => ErrorKind::UnknownResult,
        CoreError::InvalidSelection(_) => ErrorKind::InvalidSelection,
        CoreError::Storage(_) => ErrorKind::Storage,
        CoreError::SessionStorage { problem, .. } => ErrorKind::SessionStorage(*problem),
        CoreError::HistoryStorage { problem, .. } => ErrorKind::HistoryStorage(*problem),
        CoreError::ConnectionsFile(problem) => ErrorKind::ConnectionsFile(*problem),
        CoreError::SecretStore(_) => ErrorKind::SecretStore,
        CoreError::Internal(_) => ErrorKind::Internal,
    }
}
