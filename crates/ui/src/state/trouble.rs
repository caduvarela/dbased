//! Which status bar notices are about reaching a server, and so are stale once it is reached.
//! Free of GPUI.

use dbased_commands::{ConnectionId, ErrorKind};

use super::retry::is_certificate_failure;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Trouble {
    /// `None` when the Core did not say which connection.
    connection: Option<ConnectionId>,
    message: String,
}

impl Trouble {
    pub(super) fn new(connection: Option<ConnectionId>, message: &str) -> Self {
        Self {
            connection,
            message: message.to_string(),
        }
    }

    /// Whether reaching `connection` makes the notice on screen old news.
    pub(super) fn ends_with(&self, connection: ConnectionId, notice: Option<&str>) -> bool {
        // @NOTE: compared, since another notice may have taken its place.
        self.connection.is_none_or(|about| about == connection)
            && notice == Some(self.message.as_str())
    }
}

pub(super) fn is_about_reaching(kind: &ErrorKind) -> bool {
    is_certificate_failure(kind)
        || matches!(
            kind,
            ErrorKind::Connection
                | ErrorKind::Authentication
                | ErrorKind::LoginRefused
                | ErrorKind::Tls
                | ErrorKind::TlsUnsupported
                | ErrorKind::ConnectTimeout { .. }
                | ErrorKind::PasswordRequired
                | ErrorKind::SshUnreachable { .. }
                | ErrorKind::SshHostKeyUnknown
                | ErrorKind::SshHostKeyChanged
                | ErrorKind::SshHostKeyRevoked
                | ErrorKind::SshSecretRequired(_)
                | ErrorKind::SshLoginRefused(_)
                | ErrorKind::SshForwardingRefused
                | ErrorKind::SshTargetUnreachable { .. }
                | ErrorKind::SshUnsupported(_)
                | ErrorKind::SshLost(_)
        )
}
