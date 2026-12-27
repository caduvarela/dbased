//! What may be offered after a server could not be accepted (docs/PROJECT.md 28.1).

use dbased_commands::{ErrorKind, TlsMode};

/// A weaker way to connect that the user may accept, for one connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retry {
    /// The server has no TLS: connect with encryption off (5.3).
    Unencrypted,
    /// The certificate failed the check: connect encrypted, without checking it.
    Unchecked,
}

impl Retry {
    /// The only mode the offer is made in, and may be accepted in.
    pub fn offered_in(self) -> TlsMode {
        match self {
            Self::Unencrypted => TlsMode::Require,
            Self::Unchecked => TlsMode::VerifyFull,
        }
    }

    pub fn accepted_as(self) -> TlsMode {
        match self {
            Self::Unencrypted => TlsMode::Disable,
            Self::Unchecked => TlsMode::Require,
        }
    }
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

/// Encryption is never offered off to a `VerifyFull` connection: an impostor saying it has no
/// TLS would get the password in the clear.
pub fn retry_for(kind: &ErrorKind, mode: TlsMode) -> Option<Retry> {
    let retry = if *kind == ErrorKind::TlsUnsupported {
        Retry::Unencrypted
    } else if is_certificate_failure(kind) {
        Retry::Unchecked
    } else {
        return None;
    };
    (retry.offered_in() == mode).then_some(retry)
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn a_verified_connection_is_never_offered_anything_below_require() {
        for kind in &KINDS {
            let retry = retry_for(kind, TlsMode::VerifyFull);

            assert!(
                retry.is_none_or(|retry| retry.accepted_as() == TlsMode::Require),
                "{kind:?}"
            );
        }
        assert_eq!(
            retry_for(&ErrorKind::TlsUnsupported, TlsMode::VerifyFull),
            None
        );
    }

    #[test]
    fn each_offer_belongs_to_one_mode() {
        let offered: Vec<_> = KINDS
            .iter()
            .flat_map(|kind| MODES.map(|mode| retry_for(kind, mode)))
            .flatten()
            .collect();

        assert_eq!(offered.len(), 5);
        assert_eq!(
            retry_for(&ErrorKind::TlsUnsupported, TlsMode::Require),
            Some(Retry::Unencrypted)
        );
    }
}
