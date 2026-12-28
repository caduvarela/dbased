//! Why a tunnel could not be opened, or stopped working.

use std::path::PathBuf;

use dbased_commands::NetworkCause;

use super::host_keys::{HostKey, KnownKey};

/// Every failure of `core::ssh`. It is `Clone` because a tunnel keeps the reason of a drop for
/// whoever uses it next, and it never holds a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SshError {
    #[error("the SSH server {host}:{port} could not be reached: {cause}")]
    Unreachable {
        host: String,
        port: u16,
        cause: NetworkCause,
    },
    #[error("the key of the SSH server is not known yet")]
    HostKeyUnknown {
        key: Box<HostKey>,
        /// `StrictHostKeyChecking yes`: the user's config forbids adding it from here.
        strict: bool,
    },
    #[error("the key of the SSH server changed")]
    HostKeyChanged {
        presented: Box<HostKey>,
        known: Box<KnownKey>,
    },
    #[error("the key of the SSH server is marked as revoked")]
    HostKeyRevoked {
        presented: Box<HostKey>,
        known: Box<KnownKey>,
    },
    #[error("a secret is needed: {0}")]
    SecretRequired(SecretKind),
    #[error("the SSH server did not accept the login: {0}")]
    LoginRefused(LoginProblem),
    #[error("the SSH server does not allow forwarding")]
    ForwardingRefused,
    #[error("the SSH server could not reach {host}:{port}")]
    TargetUnreachable { host: String, port: u16 },
    #[error("not supported: {0}")]
    Unsupported(Unsupported),
    #[error("the SSH connection was lost: {0}")]
    Lost(NetworkCause),
    #[error("the SSH configuration could not be read: {0}")]
    Config(String),
    #[error("the key file {} cannot be used: {detail}", path.display())]
    KeyFile { path: PathBuf, detail: String },
    #[error("the known hosts file {} cannot be used: {detail}", path.display())]
    KnownHostsFile { path: PathBuf, detail: String },
    #[error("the private socket of the tunnel could not be made: {0}")]
    Socket(String),
    #[error("SSH failed: {0}")]
    Protocol(String),
}

/// What the user is asked for.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretKind {
    #[error("the password of the SSH user")]
    Password,
    #[error("the passphrase of {}", .0.display())]
    Passphrase(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LoginProblem {
    #[error("no SSH agent and no key file was found")]
    NoKeys,
    #[error("there is no key to try in the key files, and the agent holds none")]
    NoKeysWithAgent,
    #[error("the keys were not accepted")]
    KeysRejected,
    #[error("the password was not accepted")]
    PasswordRejected,
    #[error("the server does not accept this way of logging in")]
    MethodNotAllowed,
    /// The key file it did not open.
    #[error("the passphrase does not open the key")]
    WrongPassphrase(PathBuf),
}

/// Something the user's setup asks for that DBased cannot do. It is refused and never ignored:
/// going on without it could reach another machine, or check less than the user asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Unsupported {
    #[error("`{0}` in the SSH configuration")]
    Option(String),
    #[error("a server that asks for more than a password, such as a second factor")]
    SecondFactor,
    #[error("the server name {0:?}")]
    ServerName(String),
    #[error("the path {0:?} in the SSH configuration")]
    ConfigPath(String),
}

impl From<russh::Error> for SshError {
    fn from(error: russh::Error) -> Self {
        match error {
            russh::Error::KeepaliveTimeout
            | russh::Error::InactivityTimeout
            | russh::Error::ConnectionTimeout => SshError::Lost(NetworkCause::TimedOut),
            russh::Error::Disconnect | russh::Error::HUP => SshError::Lost(NetworkCause::Closed),
            russh::Error::IO(error) => SshError::Lost(error.kind().into()),
            error => SshError::Protocol(error.to_string()),
        }
    }
}

impl From<russh::SendError> for SshError {
    fn from(error: russh::SendError) -> Self {
        SshError::Lost(NetworkCause::Other(error.to_string()))
    }
}
