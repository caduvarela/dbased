//! What may be offered after a server could not be accepted (docs/PROJECT.md 28.1).

use dbased_commands::{ErrorKind, ServerEndpoint, TlsMode};

/// A weaker way to connect that the user may accept, for one connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retry {
    /// What answers has no TLS: connect encrypting only if it ever offers to (5.3).
    Unencrypted,
    /// The certificate failed the check: connect encrypted, without checking it.
    Unchecked,
}

impl Retry {
    /// Whether the offer may be made, and accepted, for a connection in this mode.
    pub fn fits(self, tls: TlsMode) -> bool {
        match self {
            Self::Unencrypted => matches!(tls, TlsMode::Require | TlsMode::VerifyFull),
            Self::Unchecked => tls == TlsMode::VerifyFull,
        }
    }

    // @NOTE: `Prefer`, not `Disable`: both drivers then encrypt whenever the server offers it,
    // and fail rather than go on in clear if that handshake fails.
    pub fn accepted_as(self) -> TlsMode {
        match self {
            Self::Unencrypted => TlsMode::Prefer,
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

/// A server without TLS is offered to every mode that demands it, after a question: someone who
/// controls the network can force that answer. A failed certificate is never turned into no
/// encryption.
pub fn retry_for(kind: &ErrorKind, server: &ServerEndpoint) -> Option<Retry> {
    let retry = if *kind == ErrorKind::TlsUnsupported {
        Retry::Unencrypted
    } else if is_certificate_failure(kind) {
        Retry::Unchecked
    } else {
        return None;
    };
    retry.fits(server.tls).then_some(retry)
}

#[cfg(test)]
mod tests {
    use dbased_commands::ServerKind;

    use super::*;

    const MODES: [TlsMode; 4] = [
        TlsMode::Disable,
        TlsMode::Prefer,
        TlsMode::Require,
        TlsMode::VerifyFull,
    ];
    const CERTIFICATE: [ErrorKind; 4] = [
        ErrorKind::TlsUnknownAuthority,
        ErrorKind::TlsWrongName,
        ErrorKind::TlsExpired,
        ErrorKind::TlsSelfSigned,
    ];

    fn server(tls: TlsMode) -> ServerEndpoint {
        ServerEndpoint {
            kind: ServerKind::Postgres,
            host: "db.example.com".to_owned(),
            port: 5432,
            user: "ana".to_owned(),
            database: String::new(),
            tls,
            ca_file: None,
            ssh: None,
        }
    }

    #[test]
    fn every_mode_that_demands_encryption_is_offered_to_go_without_it() {
        let offered = MODES.map(|mode| retry_for(&ErrorKind::TlsUnsupported, &server(mode)));

        let unencrypted = Some(Retry::Unencrypted);
        assert_eq!(offered, [None, None, unencrypted, unencrypted]);
        assert_eq!(Retry::Unencrypted.accepted_as(), TlsMode::Prefer);
    }

    #[test]
    fn a_certificate_failure_never_leads_to_no_encryption() {
        for kind in &CERTIFICATE {
            let offered = MODES.map(|mode| retry_for(kind, &server(mode)));

            assert_eq!(
                offered,
                [None, None, None, Some(Retry::Unchecked)],
                "{kind:?}"
            );
        }
        assert_eq!(Retry::Unchecked.accepted_as(), TlsMode::Require);
    }

    #[test]
    fn a_failure_that_is_not_about_tls_offers_nothing() {
        let kinds = [
            ErrorKind::Connection,
            ErrorKind::Tls,
            ErrorKind::Authentication,
            ErrorKind::ConnectTimeout { seconds: 10 },
        ];
        for kind in &kinds {
            for mode in MODES {
                assert_eq!(retry_for(kind, &server(mode)), None, "{kind:?} {mode:?}");
            }
        }
    }

    #[test]
    fn only_these_names_without_a_tunnel_are_this_computer() {
        for host in ["localhost", "LocalHost", " localhost ", "127.0.0.1", "::1"] {
            assert!(is_this_computer(host, false), "{host}");
            assert!(!is_this_computer(host, true), "{host}");
        }
        for host in [
            "db.example.com",
            "localhost.",
            "127.0.0.2",
            "0.0.0.0",
            "[::1]",
        ] {
            assert!(!is_this_computer(host, false), "{host}");
        }
    }
}
