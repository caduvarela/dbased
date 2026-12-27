//! The server's key against a real exchange: nothing secret is sent unless it is accepted.

use russh::MethodKind;

use super::server::{Rules, TestServer};
use super::*;

async fn password_attempt(home: &Home, server: &TestServer) -> Result<Tunnel, SshError> {
    let request = with_secret(request(server, Login::Password, 5432), PASSWORD);
    Tunnel::open(&home.environment, request).await
}

fn refusal(result: Result<Tunnel, SshError>) -> SshError {
    match result {
        Ok(_) => panic!("the tunnel opened"),
        Err(error) => error,
    }
}

#[tokio::test]
async fn a_new_server_is_asked_about_and_only_the_shown_key_is_accepted_afterwards() {
    let server = TestServer::start(Rules::default()).await;
    let home = Home::new();

    let error = refusal(password_attempt(&home, &server).await);
    let SshError::HostKeyUnknown { key: shown, strict } = error else {
        panic!("{error:?}");
    };
    assert!(!strict);
    assert_eq!(
        (shown.host.as_str(), shown.port),
        ("127.0.0.1", server.port)
    );
    assert!(shown.fingerprint.starts_with("SHA256:"));
    assert!(server.attempts().is_empty());
    assert!(!home.own_known_hosts().exists());

    trust_host_key(&home.own_known_hosts(), &shown).unwrap();
    // @NOTE: the server changes its key between the question and the answer.
    server.rules.lock().unwrap().host_keys = vec![key(2)];
    let error = refusal(password_attempt(&home, &server).await);
    let SshError::HostKeyChanged { presented, known } = error else {
        panic!("{error:?}");
    };
    assert!(known.in_own_file);
    assert_eq!(known.fingerprint, shown.fingerprint);
    assert_ne!(presented.fingerprint, shown.fingerprint);
    assert!(server.attempts().is_empty());

    server.rules.lock().unwrap().host_keys = vec![key(1)];
    password_attempt(&home, &server).await.unwrap();
    assert_eq!(server.attempts(), [format!("password:{PASSWORD}")]);
    assert!(!home.their_known_hosts().exists());

    forget_host_key(&home.own_known_hosts(), &presented).unwrap();
    let error = refusal(password_attempt(&home, &server).await);
    assert!(
        matches!(error, SshError::HostKeyUnknown { .. }),
        "{error:?}"
    );
}

#[tokio::test]
async fn changed_in_their_file_revoked_and_another_kind_are_refused_without_a_secret() {
    let server = TestServer::start(Rules::default()).await;
    let home = Home::new();

    home.trust(&server, 9);
    let error = refusal(password_attempt(&home, &server).await);
    let SshError::HostKeyChanged { known, .. } = error else {
        panic!("{error:?}");
    };
    assert_eq!((known.line, known.in_own_file), (1, false));
    assert_eq!(known.file, home.their_known_hosts());

    let line = format!(
        "@revoked * {}\n[127.0.0.1]:{} {}\n",
        public(1).to_openssh().unwrap(),
        server.port,
        public(1).to_openssh().unwrap()
    );
    std::fs::write(home.their_known_hosts(), line).unwrap();
    let error = refusal(password_attempt(&home, &server).await);
    assert!(
        matches!(error, SshError::HostKeyRevoked { .. }),
        "{error:?}"
    );

    // @NOTE: a known RSA key, and a server that only has an Ed25519 one.
    let (_, rsa) = home.key_file("rsa", "rsa", "");
    let line = format!(
        "[127.0.0.1]:{} {}\n",
        server.port,
        rsa.to_openssh().unwrap()
    );
    std::fs::write(home.their_known_hosts(), line).unwrap();
    let error = refusal(password_attempt(&home, &server).await);
    assert!(
        matches!(error, SshError::HostKeyChanged { .. }),
        "{error:?}"
    );

    assert!(server.attempts().is_empty());
}

#[tokio::test]
async fn a_server_with_two_kinds_is_asked_for_the_known_one() {
    let home = Home::new();
    let (file, rsa) = home.key_file("rsa", "rsa", "");
    let rsa_host = russh::keys::load_secret_key(file, None).unwrap();
    let rules = Rules {
        methods: vec![MethodKind::Password],
        host_keys: vec![key(1), rsa_host],
        ..Rules::default()
    };
    let server = TestServer::start(rules).await;
    let line = format!(
        "[127.0.0.1]:{} {}\n",
        server.port,
        rsa.to_openssh().unwrap()
    );
    std::fs::write(home.their_known_hosts(), line).unwrap();

    password_attempt(&home, &server).await.unwrap();
}
