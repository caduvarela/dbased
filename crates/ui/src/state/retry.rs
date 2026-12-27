//! What may be offered after a server could not be accepted (docs/PROJECT.md 28.1).

use dbased_commands::{ErrorKind, ServerEndpoint, TlsMode};

/// A weaker way to connect that the user may accept, for one connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retry {
    /// The server has no TLS: connect with encryption off (5.3).
    Unencrypted,
    /// The certificate failed the check: connect encrypted, without checking it.
    Unchecked,
    /// A server on this computer, with no tunnel, has no TLS: connect with encryption off.
    /// Nothing between the two can have said so.
    UnencryptedHere,
}

impl Retry {
    /// The only mode the offer is made in, and may be accepted in.
    pub fn offered_in(self) -> TlsMode {
        match self {
            Self::Unencrypted => TlsMode::Require,
            Self::Unchecked | Self::UnencryptedHere => TlsMode::VerifyFull,
        }
    }

    /// Whether the offer still holds for the server as it now stands.
    pub fn fits(self, server: &ServerEndpoint) -> bool {
        self.fits_target(server.tls, &server.host, server.ssh.is_some())
    }

    /// The same for a server that is not saved yet.
    pub fn fits_target(self, tls: TlsMode, host: &str, tunnelled: bool) -> bool {
        let same_reach = self != Self::UnencryptedHere || is_this_computer(host, tunnelled);
        tls == self.offered_in() && same_reach
    }

    pub fn accepted_as(self) -> TlsMode {
        match self {
            Self::Unencrypted | Self::UnencryptedHere => TlsMode::Disable,
            Self::Unchecked => TlsMode::Require,
        }
    }
}

/// Reached without leaving this computer: one of its own names, and no tunnel. Only these
/// three, as they are written; anything else may be resolved to another machine.
pub fn is_this_computer(host: &str, tunnelled: bool) -> bool {
    let host = host.trim();
    let own = host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1";
    own && !tunnelled
}

/// Whether the error is about who the server is, or about it having no TLS.
pub fn is_refusal(kind: &ErrorKind) -> bool {
    *kind == ErrorKind::TlsUnsupported || is_certificate_failure(kind)
}

pub fn is_certificate_failure(kind: &ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::TlsUnknownAuthority
            | ErrorKind::TlsWrongName
            | ErrorKind::TlsExpired
            | ErrorKind::TlsSelfSigned
    )
}

/// Encryption is never offered off to a `VerifyFull` connection to another machine: an impostor
/// saying it has no TLS would get the password in the clear.
pub fn retry_for(kind: &ErrorKind, server: &ServerEndpoint) -> Option<Retry> {
    let retry = if *kind == ErrorKind::TlsUnsupported {
        if server.tls == TlsMode::VerifyFull {
            Retry::UnencryptedHere
        } else {
            Retry::Unencrypted
        }
    } else if is_certificate_failure(kind) {
        Retry::Unchecked
    } else {
        return None;
    };
    retry.fits(server).then_some(retry)
}

#[cfg(test)]
mod tests {
    use dbased_commands::{ServerKind, SshLogin, SshTunnel};

    use super::*;

    const MODES: [TlsMode; 4] = [
        TlsMode::Disable,
        TlsMode::Prefer,
        TlsMode::Require,
        TlsMode::VerifyFull,
    ];
    const KINDS: [ErrorKind; 6] = [
        ErrorKind::Connection,
        ErrorKind::TlsUnsupported,
        ErrorKind::TlsUnknownAuthority,
        ErrorKind::TlsWrongName,
        ErrorKind::TlsExpired,
        ErrorKind::TlsSelfSigned,
    ];
    const HERE: [&str; 5] = ["localhost", "LocalHost", " localhost ", "127.0.0.1", "::1"];
    const ELSEWHERE: [&str; 9] = [
        "db.example.com",
        "localhost.example.com",
        "localhost.",
        "127.0.0.2",
        "127.0.0.10",
        "0.0.0.0",
        "[::1]",
        "::2",
        "192.168.0.10",
    ];

    fn server(host: &str, tls: TlsMode, tunnelled: bool) -> ServerEndpoint {
        ServerEndpoint {
            kind: ServerKind::Postgres,
            host: host.to_owned(),
            port: 5432,
            user: "ana".to_owned(),
            database: String::new(),
            tls,
            ca_file: None,
            ssh: tunnelled.then(|| SshTunnel {
                host: "bastion".to_owned(),
                port: None,
                user: None,
                login: SshLogin::MyKeys,
            }),
        }
    }

    fn assert_never_below_require(host: &str, tunnelled: bool) {
        for kind in &KINDS {
            let retry = retry_for(kind, &server(host, TlsMode::VerifyFull, tunnelled));

            assert!(
                retry.is_none_or(|retry| retry.accepted_as() == TlsMode::Require),
                "{host} {tunnelled} {kind:?}"
            );
        }
    }

    #[test]
    fn a_verified_connection_elsewhere_is_never_offered_anything_below_require() {
        for host in ELSEWHERE {
            assert_never_below_require(host, false);
            assert_never_below_require(host, true);
        }
    }

    #[test]
    fn a_tunnel_is_never_offered_anything_below_require() {
        for host in HERE {
            assert_never_below_require(host, true);
        }
    }

    #[test]
    fn this_computer_without_a_tunnel_may_go_unencrypted() {
        for host in HERE {
            let server = server(host, TlsMode::VerifyFull, false);

            let retry = retry_for(&ErrorKind::TlsUnsupported, &server);

            assert_eq!(retry, Some(Retry::UnencryptedHere), "{host}");
        }
    }

    #[test]
    fn each_offer_belongs_to_one_mode() {
        let offered: Vec<_> = KINDS
            .iter()
            .flat_map(|kind| {
                MODES.map(|mode| retry_for(kind, &server("db.example.com", mode, false)))
            })
            .flatten()
            .collect();

        assert_eq!(offered.len(), 5);
        let encrypted = server("db.example.com", TlsMode::Require, false);
        assert_eq!(
            retry_for(&ErrorKind::TlsUnsupported, &encrypted),
            Some(Retry::Unencrypted)
        );
    }
}
