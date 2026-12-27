//! Fake server identity and SSH tunnels (docs/PROJECT.md Part 28): the host of a connection
//! picks the failure. Certificate hosts fail only with `VerifyFull`, so a retry with `Require`
//! works, as with a real server.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use super::{FakeCore, NO_TLS_HOST, error_info, failed, unknown_connection};
use crate::{
    ConnectionId, ConnectionSettings, Endpoint, ErrorInfo, ErrorKind, Event, HostKey,
    IdentityProblem, KnownKey, NetworkCause, PasswordSource, RequestId, ServerEndpoint, SshLogin,
    SshLoginProblem, SshRefusal, SshSecret, SshTunnel, TlsMode,
};

/// A database whose server has no TLS whatever its host is, for the hosts of this computer.
pub const NO_TLS_DATABASE: &str = "no-tls";
pub const UNKNOWN_AUTHORITY_HOST: &str = "unknown-authority.test";
pub const WRONG_NAME_HOST: &str = "wrong-name.test";
/// A certificate that names no server.
pub const NO_NAME_HOST: &str = "no-name.test";
pub const EXPIRED_HOST: &str = "expired.test";
pub const NOT_YET_VALID_HOST: &str = "not-yet-valid.test";
pub const SELF_SIGNED_HOST: &str = "self-signed.test";

/// The hosts below are SSH servers: each goes in `SshTunnel::host`.
pub const SSH_UNREACHABLE_HOST: &str = "ssh-unreachable.test";
/// Unknown until `TrustHostKey`.
pub const SSH_UNKNOWN_KEY_HOST: &str = "ssh-unknown-key.test";
/// Unknown, and `StrictHostKeyChecking yes` forbids adding it.
pub const SSH_STRICT_KEY_HOST: &str = "ssh-strict-key.test";
/// Changed, with the old key in DBased's file: `ForgetHostKey`, then `TrustHostKey`.
pub const SSH_CHANGED_KEY_HOST: &str = "ssh-changed-key.test";
/// Changed, with the old key in `~/.ssh/known_hosts`: nothing gets past it.
pub const SSH_CHANGED_SYSTEM_KEY_HOST: &str = "ssh-changed-system-key.test";
pub const SSH_REVOKED_KEY_HOST: &str = "ssh-revoked-key.test";
/// An encrypted key: needs `ssh_secret`, as `SshLogin::Password` does anywhere.
pub const SSH_SECRET_HOST: &str = "ssh-secret.test";
pub const SSH_LOGIN_REFUSED_HOST: &str = "ssh-login-refused.test";
pub const SSH_FORWARDING_HOST: &str = "ssh-forwarding.test";
pub const SSH_TARGET_HOST: &str = "ssh-target.test";
/// A `ProxyJump` in the config.
pub const SSH_UNSUPPORTED_HOST: &str = "ssh-unsupported.test";
/// Connects, then loses SSH at the first `LoadChildren`.
pub const SSH_LOST_HOST: &str = "ssh-lost.test";

const DEFAULT_SSH_PORT: u16 = 22;
/// 2020-01-01 and 2021-01-01, and 2100-01-01 and 2101-01-01.
const PAST: (u64, u64) = (1_577_836_800, 1_609_459_200);
const FUTURE: (u64, u64) = (4_102_444_800, 4_133_980_800);

#[derive(Default)]
pub(super) struct IdentityState {
    trusted: HashSet<(String, u16)>,
    forgotten: HashSet<(String, u16)>,
}

fn at(seconds: u64) -> Option<SystemTime> {
    Some(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
}

fn plain(kind: ErrorKind, message: &str) -> ErrorInfo {
    error_info(kind, message)
}

fn with_identity(kind: ErrorKind, message: &str, identity: IdentityProblem) -> ErrorInfo {
    ErrorInfo {
        identity: Some(Box::new(identity)),
        ..error_info(kind, message)
    }
}

fn secret_required(login: &SshLogin) -> ErrorInfo {
    let (secret, message) = if *login == SshLogin::Password {
        let message = "SSH: a secret is needed: the password of the SSH user";
        (SshSecret::Password, message)
    } else {
        let file = PathBuf::from("~/.ssh/id_ed25519");
        let message = "SSH: a secret is needed: the passphrase of ~/.ssh/id_ed25519";
        (SshSecret::Passphrase(file), message)
    };
    plain(ErrorKind::SshSecretRequired(secret), message)
}

fn certificate_failure(host: &str) -> Option<ErrorInfo> {
    let (kind, message, name, valid) = match host {
        UNKNOWN_AUTHORITY_HOST => (
            ErrorKind::TlsUnknownAuthority,
            "the server's certificate is signed by an unknown authority",
            Some(host),
            None,
        ),
        WRONG_NAME_HOST => (
            ErrorKind::TlsWrongName,
            "the server's certificate is not for this host",
            Some("db.internal"),
            None,
        ),
        NO_NAME_HOST => (
            ErrorKind::TlsWrongName,
            "the server's certificate is not for this host",
            None,
            None,
        ),
        EXPIRED_HOST => (
            ErrorKind::TlsExpired,
            "the server's certificate is outside its validity dates",
            Some(host),
            Some(PAST),
        ),
        NOT_YET_VALID_HOST => (
            ErrorKind::TlsExpired,
            "the server's certificate is outside its validity dates",
            Some(host),
            Some(FUTURE),
        ),
        SELF_SIGNED_HOST => (
            ErrorKind::TlsSelfSigned,
            "the server signs its own certificate as an authority, which cannot be checked",
            Some(host),
            None,
        ),
        _ => return None,
    };
    let valid = valid.unwrap_or((PAST.0, FUTURE.1));
    let identity = IdentityProblem::Certificate {
        names: name.map(str::to_owned).into_iter().collect(),
        valid_from: at(valid.0),
        valid_until: at(valid.1),
    };
    Some(with_identity(kind, message, identity))
}

fn presented_key(ssh: &SshTunnel) -> HostKey {
    HostKey {
        host: ssh.host.clone(),
        port: ssh.port.unwrap_or(DEFAULT_SSH_PORT),
        openssh: "ssh-ed25519 AAAAfakePresentedKey".to_owned(),
        fingerprint: "SHA256:fakePresentedFingerprint".to_owned(),
    }
}

fn known_key(forgettable: bool) -> KnownKey {
    let file = if forgettable {
        "//dbased-fake/config/known_hosts"
    } else {
        "//dbased-fake/home/.ssh/known_hosts"
    };
    KnownKey {
        fingerprint: "SHA256:fakeSavedFingerprint".to_owned(),
        file: PathBuf::from(file),
        line: 3,
        forgettable,
    }
}

fn host_key_failure(
    kind: ErrorKind,
    message: &str,
    ssh: &SshTunnel,
    known: Option<KnownKey>,
    may_trust: bool,
) -> ErrorInfo {
    let identity = IdentityProblem::HostKey {
        presented: presented_key(ssh),
        known,
        may_trust,
    };
    with_identity(kind, message, identity)
}

impl FakeCore {
    /// What stops the connect before the database is asked anything.
    fn identity_failure(&self, server: &ServerEndpoint, has_secret: bool) -> Option<ErrorInfo> {
        if let Some(ssh) = &server.ssh
            && let Some(error) = self.ssh_failure(ssh, has_secret)
        {
            return Some(error);
        }
        let encrypts = matches!(server.tls, TlsMode::Require | TlsMode::VerifyFull);
        let without_tls = server.host == NO_TLS_HOST || server.database == NO_TLS_DATABASE;
        if without_tls && encrypts {
            let message =
                "the server does not support TLS, so an encrypted connection could not be made";
            return Some(plain(ErrorKind::TlsUnsupported, message));
        }
        if server.tls == TlsMode::VerifyFull {
            return certificate_failure(&server.host);
        }
        None
    }

    /// In the real order: reach the server, check its key, then log in.
    fn ssh_failure(&self, ssh: &SshTunnel, has_secret: bool) -> Option<ErrorInfo> {
        let place = (ssh.host.clone(), ssh.port.unwrap_or(DEFAULT_SSH_PORT));
        let trusted = self.identity.trusted.contains(&place);
        let forgotten = self.identity.forgotten.contains(&place);
        let needs_secret = ssh.login == SshLogin::Password || ssh.host == SSH_SECRET_HOST;
        match ssh.host.as_str() {
            SSH_UNSUPPORTED_HOST => Some(plain(
                ErrorKind::SshUnsupported(SshRefusal::Option("ProxyJump".to_owned())),
                "SSH: not supported: `ProxyJump` in the SSH configuration",
            )),
            SSH_UNREACHABLE_HOST => Some(plain(
                ErrorKind::SshUnreachable {
                    server: format!("{}:{}", place.0, place.1),
                    cause: NetworkCause::TimedOut,
                },
                &format!(
                    "SSH: the SSH server {}:{} could not be reached: connection timed out",
                    place.0, place.1
                ),
            )),
            SSH_UNKNOWN_KEY_HOST if !trusted => Some(unknown_key(ssh)),
            SSH_STRICT_KEY_HOST => Some(host_key_failure(
                ErrorKind::SshHostKeyUnknown,
                "the SSH server's key is not known, and its configuration forbids adding it",
                ssh,
                None,
                false,
            )),
            SSH_CHANGED_KEY_HOST if !forgotten => Some(host_key_failure(
                ErrorKind::SshHostKeyChanged,
                "the SSH server's key has changed",
                ssh,
                Some(known_key(true)),
                false,
            )),
            SSH_CHANGED_KEY_HOST if !trusted => Some(unknown_key(ssh)),
            SSH_CHANGED_SYSTEM_KEY_HOST => Some(host_key_failure(
                ErrorKind::SshHostKeyChanged,
                "the SSH server's key has changed",
                ssh,
                Some(known_key(false)),
                false,
            )),
            SSH_REVOKED_KEY_HOST => Some(host_key_failure(
                ErrorKind::SshHostKeyRevoked,
                "the SSH server's key is marked as revoked",
                ssh,
                Some(known_key(false)),
                false,
            )),
            _ if needs_secret && !has_secret => Some(secret_required(&ssh.login)),
            SSH_LOGIN_REFUSED_HOST => Some(plain(
                ErrorKind::SshLoginRefused(SshLoginProblem::KeysRejected),
                "SSH: the SSH server did not accept the login: the keys were not accepted",
            )),
            SSH_FORWARDING_HOST => Some(plain(
                ErrorKind::SshForwardingRefused,
                "SSH: the SSH server does not allow forwarding",
            )),
            SSH_TARGET_HOST => Some(plain(
                ErrorKind::SshTargetUnreachable {
                    target: "db.internal:5432".to_owned(),
                },
                "SSH: the SSH server could not reach db.internal:5432",
            )),
            _ => None,
        }
    }

    pub(super) fn identity_refusal(
        &self,
        settings: &ConnectionSettings,
        ssh_secret: &PasswordSource,
        secret_saved: bool,
        request: RequestId,
    ) -> Option<Event> {
        let Endpoint::Server(server) = &settings.endpoint else {
            return None;
        };
        let has_secret = match ssh_secret {
            PasswordSource::Typed(_) => true,
            PasswordSource::Saved => secret_saved,
            PasswordSource::None => false,
        };
        let error = self.identity_failure(server, has_secret)?;
        Some(Event::RequestFailed { request, error })
    }

    pub(super) fn trust_host_key(&mut self, request: RequestId, key: HostKey) -> Vec<Event> {
        self.identity.trusted.insert((key.host, key.port));
        vec![Event::RequestCompleted { request }]
    }

    pub(super) fn forget_host_key(&mut self, request: RequestId, key: HostKey) -> Vec<Event> {
        if key.host == SSH_CHANGED_SYSTEM_KEY_HOST {
            let message = "the key is saved in a file DBased does not write";
            return vec![failed(request, ErrorKind::Storage, message)];
        }
        let place = (key.host, key.port);
        self.identity.trusted.remove(&place);
        self.identity.forgotten.insert(place);
        vec![Event::RequestCompleted { request }]
    }

    /// The tunnel of `ssh-lost.test` drops at the first metadata request.
    pub(super) fn lose_tunnel(
        &mut self,
        request: RequestId,
        connection: ConnectionId,
    ) -> Option<Vec<Event>> {
        let known = self.connections.iter().find(|known| known.id == connection);
        let Some(known) = known else {
            return Some(vec![unknown_connection(request)]);
        };
        let lost = match &known.settings.endpoint {
            Endpoint::Server(server) => server
                .ssh
                .as_ref()
                .is_some_and(|ssh| ssh.host == SSH_LOST_HOST),
            Endpoint::File(_) => false,
        };
        if !lost {
            return None;
        }
        let kind = ErrorKind::SshLost(NetworkCause::TimedOut);
        let error = plain(kind, "the SSH connection was lost");
        let mut events = self.close_connection(connection);
        events.push(Event::Error {
            error: error.clone(),
        });
        events.push(Event::RequestFailed { request, error });
        Some(events)
    }
}

fn unknown_key(ssh: &SshTunnel) -> ErrorInfo {
    host_key_failure(
        ErrorKind::SshHostKeyUnknown,
        "the SSH server's key is not known",
        ssh,
        None,
        true,
    )
}
