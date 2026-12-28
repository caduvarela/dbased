use secrecy::SecretString;

use super::identity::*;
use super::{FakeCore, NO_TLS_HOST};
use crate::SshSecret;
use crate::*;

const REQUEST: RequestId = RequestId(1);

fn server(host: &str, tls: TlsMode, ssh: Option<&str>) -> ConnectionSettings {
    let endpoint = ServerEndpoint {
        kind: ServerKind::Postgres,
        host: host.to_owned(),
        port: 5432,
        user: "ana".to_owned(),
        database: "shop".to_owned(),
        tls,
        ca_file: None,
        ssh: ssh.map(|host| SshTunnel {
            host: host.to_owned(),
            port: None,
            user: None,
            login: SshLogin::MyKeys,
        }),
    };
    ConnectionSettings::new("x", Endpoint::Server(endpoint))
}

fn test(core: &mut FakeCore, settings: ConnectionSettings) -> Option<ErrorInfo> {
    test_with(core, settings, PasswordSource::None)
}

fn test_with(
    core: &mut FakeCore,
    settings: ConnectionSettings,
    ssh_secret: PasswordSource,
) -> Option<ErrorInfo> {
    let events = core.handle(Command::TestConnection {
        request: REQUEST,
        id: None,
        settings,
        password: PasswordSource::None,
        ssh_secret,
    });
    match events.as_slice() {
        [Event::RequestCompleted { .. }] => None,
        [Event::RequestFailed { error, .. }] => Some(error.clone()),
        other => panic!("unexpected events: {other:?}"),
    }
}

fn kind_of(error: Option<ErrorInfo>) -> Option<ErrorKind> {
    error.map(|error| error.kind)
}

#[test]
fn each_certificate_host_fails_only_when_verified() {
    let cases = [
        (UNKNOWN_AUTHORITY_HOST, ErrorKind::TlsUnknownAuthority),
        (WRONG_NAME_HOST, ErrorKind::TlsWrongName),
        (NO_NAME_HOST, ErrorKind::TlsWrongName),
        (EXPIRED_HOST, ErrorKind::TlsExpired),
        (NOT_YET_VALID_HOST, ErrorKind::TlsExpired),
        (SELF_SIGNED_HOST, ErrorKind::TlsSelfSigned),
    ];
    let mut core = FakeCore::new();
    for (host, kind) in cases {
        let verified = test(&mut core, server(host, TlsMode::VerifyFull, None));
        let error = verified.expect("verified fails");
        assert_eq!(error.kind, kind, "{host}");
        assert!(matches!(
            error.identity.as_deref(),
            Some(IdentityProblem::Certificate { .. })
        ));
        assert_eq!(
            test(&mut core, server(host, TlsMode::Require, None)),
            None,
            "{host}"
        );
    }
}

#[test]
fn a_server_without_tls_refuses_a_verified_connection_too() {
    let mut core = FakeCore::new();
    let error = test(&mut core, server(NO_TLS_HOST, TlsMode::VerifyFull, None));
    assert_eq!(kind_of(error), Some(ErrorKind::TlsUnsupported));
}

#[test]
fn each_ssh_host_fails_with_its_kind() {
    type Expected = fn(&ErrorKind) -> bool;
    let cases: [(&str, Expected); 10] = [
        (SSH_UNSUPPORTED_HOST, |kind| {
            matches!(kind, ErrorKind::SshUnsupported(_))
        }),
        (SSH_UNREACHABLE_HOST, |kind| {
            matches!(kind, ErrorKind::SshUnreachable { .. })
        }),
        (SSH_UNKNOWN_KEY_HOST, |kind| {
            *kind == ErrorKind::SshHostKeyUnknown
        }),
        (SSH_CHANGED_KEY_HOST, |kind| {
            *kind == ErrorKind::SshHostKeyChanged
        }),
        (SSH_CHANGED_SYSTEM_KEY_HOST, |kind| {
            *kind == ErrorKind::SshHostKeyChanged
        }),
        (SSH_REVOKED_KEY_HOST, |kind| {
            *kind == ErrorKind::SshHostKeyRevoked
        }),
        (SSH_SECRET_HOST, |kind| {
            matches!(kind, ErrorKind::SshSecretRequired(SshSecret::Passphrase(_)))
        }),
        (SSH_LOGIN_REFUSED_HOST, |kind| {
            matches!(kind, ErrorKind::SshLoginRefused(_))
        }),
        (SSH_FORWARDING_HOST, |kind| {
            *kind == ErrorKind::SshForwardingRefused
        }),
        (SSH_TARGET_HOST, |kind| {
            matches!(kind, ErrorKind::SshTargetUnreachable { .. })
        }),
    ];
    let mut core = FakeCore::new();
    for (host, expected) in cases {
        let error = test(&mut core, server("db", TlsMode::Require, Some(host)));
        let kind = kind_of(error).expect("a failure");
        assert!(expected(&kind), "{host}: {kind:?}");
    }
}

#[test]
fn a_typed_secret_answers_the_question() {
    let mut core = FakeCore::new();
    let typed = PasswordSource::Typed(SecretString::from("phrase"));
    let settings = server("db", TlsMode::Require, Some(SSH_SECRET_HOST));
    assert_eq!(test_with(&mut core, settings, typed), None);
}

#[test]
fn a_changed_key_is_forgotten_then_asked_about_then_trusted() {
    let mut core = FakeCore::new();
    let settings = server("db", TlsMode::Require, Some(SSH_CHANGED_KEY_HOST));
    let key = |error: Option<ErrorInfo>| match error.and_then(|error| error.identity) {
        Some(identity) => match *identity {
            IdentityProblem::HostKey { presented, .. } => presented,
            other => panic!("unexpected problem: {other:?}"),
        },
        None => panic!("no key was shown"),
    };
    let shown = key(test(&mut core, settings.clone()));
    core.handle(Command::ForgetHostKey {
        request: REQUEST,
        key: shown.clone(),
    });
    let asked = test(&mut core, settings.clone());
    assert_eq!(kind_of(asked.clone()), Some(ErrorKind::SshHostKeyUnknown));
    core.handle(Command::TrustHostKey {
        request: REQUEST,
        key: key(asked),
    });
    assert_eq!(test(&mut core, settings), None);
}

#[test]
fn a_lost_tunnel_disconnects_and_is_told_once() {
    let mut core = FakeCore::new();
    let id = ConnectionId(4);
    core.handle(Command::SaveConnection {
        request: REQUEST,
        id: None,
        settings: server("db", TlsMode::Require, Some(SSH_LOST_HOST)),
        password: PasswordUpdate::Keep,
        ssh_secret: PasswordUpdate::Keep,
        folder: None,
    });
    core.handle(Command::Connect {
        request: REQUEST,
        id,
        password: PasswordSource::None,
        ssh_secret: PasswordSource::Saved,
    });
    let events = core.handle(Command::LoadChildren {
        request: REQUEST,
        connection: id,
        node: MetadataNode::Connection,
    });
    assert!(events.contains(&Event::ConnectionStateChanged {
        id,
        state: ConnectionState::Disconnected,
    }));
    assert!(matches!(
        events.last(),
        Some(Event::RequestFailed { error, .. }) if matches!(error.kind, ErrorKind::SshLost(_))
    ));
}

#[test]
fn the_ssh_secret_is_forgotten_with_another_login_or_no_tunnel() {
    let mut core = FakeCore::new();
    let tunnel = server("db", TlsMode::Require, Some("bastion"));
    let save = |core: &mut FakeCore, id, settings, ssh_secret| {
        let events = core.handle(Command::SaveConnection {
            request: REQUEST,
            id,
            settings,
            password: PasswordUpdate::Keep,
            ssh_secret,
            folder: None,
        });
        let Some(Event::ConnectionsChanged { connections, .. }) = events
            .iter()
            .find(|event| matches!(event, Event::ConnectionsChanged { .. }))
        else {
            panic!("no list: {events:?}");
        };
        connections.last().expect("one connection").ssh_secret_saved
    };
    let secret = PasswordUpdate::Save(SecretString::from("phrase"));
    assert!(save(&mut core, None, tunnel.clone(), secret));
    let id = Some(ConnectionId(4));
    assert!(save(&mut core, id, tunnel, PasswordUpdate::Keep));
    let direct = server("db", TlsMode::Require, None);
    assert!(!save(&mut core, id, direct, PasswordUpdate::Keep));
}

#[test]
fn a_strict_configuration_offers_no_trust() {
    let mut core = FakeCore::new();
    let may_trust = |core: &mut FakeCore, host| {
        let settings = server("db", TlsMode::Require, Some(host));
        match test(core, settings).and_then(|error| error.identity) {
            Some(identity) => match *identity {
                IdentityProblem::HostKey { may_trust, .. } => may_trust,
                other => panic!("unexpected problem: {other:?}"),
            },
            None => panic!("no key was shown"),
        }
    };
    assert!(may_trust(&mut core, SSH_UNKNOWN_KEY_HOST));
    assert!(!may_trust(&mut core, SSH_STRICT_KEY_HOST));
    assert!(!may_trust(&mut core, SSH_CHANGED_KEY_HOST));
}
