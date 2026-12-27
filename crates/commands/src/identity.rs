//! Who a server is, and the SSH server it is reached through (docs/PROJECT.md Part 28).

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
