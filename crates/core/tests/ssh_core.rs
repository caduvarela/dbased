//! The questions and failures of SSH through the whole Core, against an SSH server inside the
//! test. No database answers behind it: these all end before one would be needed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

// @NOTE: shared with other test binaries, which use the rest of them.
#[allow(dead_code)]
#[path = "support/rig.rs"]
mod rig;
#[path = "support/ssh.rs"]
mod ssh;

use std::process::Command as Program;
use std::sync::Arc;

use dbased_commands::{
    Command, ConnectionSettings, Endpoint, ErrorInfo, ErrorKind, Event, PasswordSource,
    ServerEndpoint, ServerKind, SshLogin, SshLoginProblem, SshRefusal, SshSecret, SshTunnel,
    TlsMode,
};
use rig::Rig;
use russh::MethodKind;
use secrecy::SecretString;
use ssh::server::{Rules, TestServer};
use ssh::{Isolated, PASSWORD, completed, shown_key, tunnel_to};

/// A port nothing listens on.
fn closed_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

fn settings(tunnel: SshTunnel) -> ConnectionSettings {
    let server = ServerEndpoint {
        kind: ServerKind::Postgres,
        host: "127.0.0.1".into(),
        port: closed_port(),
        user: "ana".into(),
        database: "shop".into(),
        tls: TlsMode::Disable,
        ca_file: None,
        ssh: Some(tunnel),
    };
    ConnectionSettings::new("tunnelled", Endpoint::Server(server))
}

async fn test(rig: &mut Rig, tunnel: SshTunnel, secret: Option<&str>) -> Vec<Event> {
    let ssh_secret = secret.map_or(PasswordSource::None, |secret| {
        PasswordSource::Typed(SecretString::from(secret))
    });
    rig.ask(|request| Command::TestConnection {
        request,
        id: None,
        settings: settings(tunnel),
        password: PasswordSource::Typed(SecretString::from("database")),
        ssh_secret,
    })
    .await
}

fn failure(events: &[Event]) -> &ErrorInfo {
    match events.last() {
        Some(Event::RequestFailed { error, .. }) => error,
        other => panic!("{other:?}"),
    }
}

async fn trust(rig: &mut Rig, events: &[Event]) {
    let (key, _) = shown_key(events);
    let trusted = rig
        .ask(|request| Command::TrustHostKey { request, key })
        .await;
    assert!(completed(&trusted), "{trusted:?}");
}

#[tokio::test]
async fn each_part_that_fails_is_told_apart() {
    let server = TestServer::start(Rules::default()).await;
    let mut rig = Rig::start_with(Arc::new(Isolated::new())).await;
    let tunnel = || tunnel_to(server.port, SshLogin::Password);

    let gone = tunnel_to(closed_port(), SshLogin::Password);
    let events = test(&mut rig, gone, Some(PASSWORD)).await;
    let kind = &failure(&events).kind;
    assert!(matches!(kind, ErrorKind::SshUnreachable { .. }), "{kind:?}");

    let unknown = test(&mut rig, tunnel(), Some(PASSWORD)).await;
    assert_eq!(failure(&unknown).kind, ErrorKind::SshHostKeyUnknown);
    assert!(shown_key(&unknown).1);
    assert!(server.attempts().is_empty(), "a secret was sent");
    trust(&mut rig, &unknown).await;

    let events = test(&mut rig, tunnel(), None).await;
    let kind = &failure(&events).kind;
    assert!(
        matches!(kind, ErrorKind::SshSecretRequired(SshSecret::Password)),
        "{kind:?}"
    );
    let events = test(&mut rig, tunnel(), Some("wrong")).await;
    let kind = &failure(&events).kind;
    assert!(
        matches!(
            kind,
            ErrorKind::SshLoginRefused(SshLoginProblem::PasswordRejected)
        ),
        "{kind:?}"
    );
    let events = test(&mut rig, tunnel(), Some(PASSWORD)).await;
    let error = failure(&events);
    assert!(
        matches!(error.kind, ErrorKind::SshTargetUnreachable { .. }),
        "{}",
        error.message
    );
    server.rules.lock().unwrap().forwarding = false;
    let events = test(&mut rig, tunnel(), Some(PASSWORD)).await;
    assert_eq!(failure(&events).kind, ErrorKind::SshForwardingRefused);
    rig.close().await;
}

#[tokio::test]
async fn a_changed_key_is_refused_until_the_old_one_is_forgotten() {
    let server = TestServer::start(Rules::default()).await;
    let mut rig = Rig::start_with(Arc::new(Isolated::new())).await;
    let tunnel = || tunnel_to(server.port, SshLogin::Password);
    let unknown = test(&mut rig, tunnel(), Some(PASSWORD)).await;
    trust(&mut rig, &unknown).await;
    server.rules.lock().unwrap().host_keys = vec![ssh::key(2)];

    let changed = test(&mut rig, tunnel(), Some(PASSWORD)).await;
    assert_eq!(failure(&changed).kind, ErrorKind::SshHostKeyChanged);
    let (presented, may_trust) = shown_key(&changed);
    assert!(!may_trust);
    assert!(server.attempts().is_empty(), "a secret was sent");

    let forgotten = rig
        .ask(|request| Command::ForgetHostKey {
            request,
            key: presented,
        })
        .await;
    assert!(completed(&forgotten), "{forgotten:?}");
    let asked = test(&mut rig, tunnel(), Some(PASSWORD)).await;
    assert_eq!(failure(&asked).kind, ErrorKind::SshHostKeyUnknown);
    rig.close().await;
}

#[tokio::test]
async fn a_strict_configuration_offers_no_trust_and_proxy_jump_is_named() {
    let server = TestServer::start(Rules::default()).await;
    let mut connector = Isolated::new();
    let config = connector.home.path().join("config");
    let known = connector.home.path().join("none");
    let text = format!(
        "Host strict\n HostName 127.0.0.1\n Port {}\n StrictHostKeyChecking yes\n\
         Host jumping\n ProxyJump elsewhere\n\
         Host *\n UserKnownHostsFile \"{1}\"\n GlobalKnownHostsFile \"{1}\"\n",
        server.port,
        known.display().to_string().replace('\\', "/")
    );
    std::fs::write(&config, text).unwrap();
    connector.config = Some(config);
    let mut rig = Rig::start_with(Arc::new(connector)).await;
    let named = |name: &str| SshTunnel {
        host: name.into(),
        port: None,
        user: Some("ana".into()),
        login: SshLogin::Password,
    };

    let strict = test(&mut rig, named("strict"), Some(PASSWORD)).await;
    assert_eq!(failure(&strict).kind, ErrorKind::SshHostKeyUnknown);
    assert!(!shown_key(&strict).1);

    let jumping = test(&mut rig, named("jumping"), Some(PASSWORD)).await;
    let error = failure(&jumping);
    let jump = SshRefusal::Option("ProxyJump".into());
    assert_eq!(error.kind, ErrorKind::SshUnsupported(jump));
    rig.close().await;
}

#[tokio::test]
async fn a_key_file_under_the_home_is_found_by_its_tilde() {
    let connector = Isolated::new();
    let file = connector.home.path().join("work");
    let status = Program::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "test", "-f"])
        .arg(&file)
        .status()
        .unwrap();
    assert!(status.success());
    let text = std::fs::read_to_string(file.with_extension("pub")).unwrap();
    let rules = Rules {
        methods: vec![MethodKind::PublicKey],
        authorized: vec![russh::keys::PublicKey::from_openssh(text.trim()).unwrap()],
        ..Rules::default()
    };
    let server = TestServer::start(rules).await;
    let mut rig = Rig::start_with(Arc::new(connector)).await;
    let tunnel = || tunnel_to(server.port, SshLogin::KeyFile("~/work".into()));
    let unknown = test(&mut rig, tunnel(), None).await;
    trust(&mut rig, &unknown).await;

    let events = test(&mut rig, tunnel(), None).await;

    // @NOTE: logged in, and only then failed: nothing listens where the database should.
    let kind = &failure(&events).kind;
    assert!(
        matches!(kind, ErrorKind::SshTargetUnreachable { .. }),
        "{kind:?}"
    );
    rig.close().await;
}
