//! Who a server is, and the SSH server it is reached through (docs/PROJECT.md Part 28).

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::time::SystemTime;

/// The SSH server a database is reached through. The database's host and port are then as that
/// server sees them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshTunnel {
    /// A host, or a name of `~/.ssh/config`.
    pub host: String,
    /// `None` is what the config says, or 22.
    pub port: Option<u16>,
    /// `None` is what the config says, or the system user.
    pub user: Option<String>,
    pub login: SshLogin,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SshLogin {
    /// The agent, then the usual key files.
    #[default]
    MyKeys,
    KeyFile(PathBuf),
    Password,
}

/// A server's key as it was presented. `TrustHostKey` accepts exactly this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKey {
    pub host: String,
    pub port: u16,
    /// The key in `known_hosts` form: the kind and the base64 text.
    pub openssh: String,
    /// `SHA256:...`, as `ssh` shows it.
    pub fingerprint: String,
}

/// Why the network gave up. The system's words are kept only for what has no name here, so
/// that the UI can say the common causes in the user's language.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NetworkCause {
    TimedOut,
    Refused,
    NameNotFound,
    /// No route to the host or its network.
    Unreachable,
    /// The other end closed or reset the connection.
    Closed,
    Other(String),
}

impl From<io::ErrorKind> for NetworkCause {
    fn from(kind: io::ErrorKind) -> Self {
        match kind {
            io::ErrorKind::TimedOut => Self::TimedOut,
            io::ErrorKind::ConnectionRefused => Self::Refused,
            io::ErrorKind::HostUnreachable | io::ErrorKind::NetworkUnreachable => Self::Unreachable,
            io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::UnexpectedEof => Self::Closed,
            other => Self::Other(other.to_string()),
        }
    }
}

impl fmt::Display for NetworkCause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::TimedOut => "connection timed out",
            Self::Refused => "connection refused",
            Self::NameNotFound => "the name was not found",
            Self::Unreachable => "the network is unreachable",
            Self::Closed => "the connection was closed",
            Self::Other(said) => said,
        })
    }
}

/// What the SSH server's login asks the user for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SshSecret {
    Password,
    Passphrase(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SshLoginProblem {
    /// No agent and no key file.
    NoKeys,
    /// The agent holds no key and there is no key file.
    NoKeysWithAgent,
    KeysRejected,
    PasswordRejected,
    MethodNotAllowed,
    /// The key file it did not open.
    WrongPassphrase(PathBuf),
}

/// What the user's setup asks for that DBased does not do.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SshRefusal {
    /// An option of the SSH configuration, by its name.
    Option(String),
    SecondFactor,
    ServerName(String),
    ConfigPath(String),
    /// Verified MySQL cannot be checked through the loopback port used on Windows.
    VerifiedMySql,
}

/// The key already saved for a server, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownKey {
    pub fingerprint: String,
    pub file: PathBuf,
    /// Counted from 1.
    pub line: usize,
    /// Whether `ForgetHostKey` can remove it: only from DBased's own file.
    pub forgettable: bool,
}

/// What a server showed when it could not be accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityProblem {
    Certificate {
        /// The hosts and addresses the certificate is for; empty when it names none.
        names: Vec<String>,
        valid_from: Option<SystemTime>,
        valid_until: Option<SystemTime>,
    },
    HostKey {
        presented: HostKey,
        known: Option<KnownKey>,
        /// Whether `TrustHostKey` may be offered: only for a key never seen, on a server the
        /// user's configuration does not forbid adding.
        may_trust: bool,
    },
}
