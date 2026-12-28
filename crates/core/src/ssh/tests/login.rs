//! Password, key files, the agent and the count of tries.

use russh::MethodKind;

use super::server::{Rules, TestServer};
use super::*;

async fn server_for(methods: Vec<MethodKind>, authorized: Vec<PublicKey>) -> TestServer {
    let rules = Rules {
        methods,
        authorized,
        ..Rules::default()
    };
    TestServer::start(rules).await
}

async fn used(home: &Home, request: TunnelRequest) -> UsedLogin {
    let tunnel = Tunnel::open(&home.environment, request).await.unwrap();
    tunnel.details().login.clone()
}

fn login_refused(problem: LoginProblem) -> SshError {
    SshError::LoginRefused(problem)
}

#[tokio::test]
async fn a_password_is_asked_for_checked_and_sent_once() {
    let server = server_for(vec![MethodKind::Password], Vec::new()).await;
    let home = Home::new();
    home.trust(&server, 1);
    let bare = request(&server, Login::Password, 5432);

    let error = refused(&home, bare.clone()).await;
    assert_eq!(error, SshError::SecretRequired(SecretKind::Password));
    let error = refused(&home, with_secret(bare.clone(), "wrong")).await;
    assert_eq!(error, login_refused(LoginProblem::PasswordRejected));
    assert_eq!(
        used(&home, with_secret(bare, PASSWORD)).await,
        UsedLogin::Password
    );
    assert_eq!(
        server.attempts(),
        ["password:wrong".to_string(), format!("password:{PASSWORD}")]
    );
}

#[tokio::test]
async fn one_hidden_question_gets_the_password_and_two_are_refused() {
    let server = server_for(vec![MethodKind::KeyboardInteractive], Vec::new()).await;
    let home = Home::new();
    home.trust(&server, 1);
    let request = with_secret(request(&server, Login::Password, 5432), PASSWORD);

    assert_eq!(used(&home, request.clone()).await, UsedLogin::Password);
    assert_eq!(server.attempts(), [format!("answers:{PASSWORD}")]);

    let second_factor = SshError::Unsupported(Unsupported::SecondFactor);
    for questions in [
        vec![("Password: ", false), ("Code: ", false)],
        vec![("Name: ", true)],
    ] {
        server.rules.lock().unwrap().questions = questions;
        assert_eq!(refused(&home, request.clone()).await, second_factor);
    }
    // @NOTE: the password was not sent to either.
    assert_eq!(server.attempts().len(), 1);
}

#[tokio::test]
async fn plain_encrypted_and_rsa_key_files_log_in() {
    let home = Home::new();
    let (plain, plain_key) = home.key_file("plain", "ed25519", "");
    let (rsa, rsa_key) = home.key_file("rsa", "rsa", "");
    let (locked, locked_key) = home.key_file("locked", "ed25519", "open sesame");
    let server = server_for(
        vec![MethodKind::PublicKey],
        vec![plain_key, rsa_key, locked_key],
    )
    .await;
    home.trust(&server, 1);
    let with_file =
        |file: &std::path::Path| request(&server, Login::KeyFile(file.to_path_buf()), 5432);

    for file in [&plain, &rsa] {
        assert_eq!(
            used(&home, with_file(file)).await,
            UsedLogin::KeyFile(file.clone())
        );
    }
    let attempts = server.attempts().len();
    let error = refused(&home, with_file(&locked)).await;
    let needed = SecretKind::Passphrase(locked.clone());
    assert_eq!(error, SshError::SecretRequired(needed));
    let error = refused(&home, with_secret(with_file(&locked), "wrong")).await;
    assert_eq!(
        error,
        login_refused(LoginProblem::WrongPassphrase(locked.clone()))
    );
    assert_eq!(server.attempts().len(), attempts);
    assert_eq!(
        used(&home, with_secret(with_file(&locked), "open sesame")).await,
        UsedLogin::KeyFile(locked.clone())
    );

    let missing = home.path().join("missing");
    let error = refused(&home, with_file(&missing)).await;
    assert!(matches!(error, SshError::KeyFile { .. }), "{error:?}");
}

#[tokio::test]
async fn my_keys_takes_the_usual_files_and_asks_for_a_passphrase_only_when_needed() {
    let home = Home::new();
    let (ed25519, ed25519_key) = home.key_file("id_ed25519", "ed25519", "open sesame");
    let (rsa, rsa_key) = home.key_file("id_rsa", "rsa", "");
    let server = server_for(vec![MethodKind::PublicKey], vec![rsa_key]).await;
    home.trust(&server, 1);
    let my_keys = request(&server, Login::MyKeys, 5432);

    assert_eq!(used(&home, my_keys.clone()).await, UsedLogin::KeyFile(rsa));

    server.rules.lock().unwrap().authorized = vec![ed25519_key];
    let error = refused(&home, my_keys.clone()).await;
    let needed = SecretKind::Passphrase(ed25519.clone());
    assert_eq!(error, SshError::SecretRequired(needed));
    assert_eq!(
        used(&home, with_secret(my_keys.clone(), "open sesame")).await,
        UsedLogin::KeyFile(ed25519)
    );

    let empty = Home::new();
    empty.trust(&server, 1);
    let error = refused(&empty, my_keys).await;
    assert_eq!(error, login_refused(LoginProblem::NoKeys));
}

#[tokio::test]
async fn a_way_the_server_does_not_take_is_said_without_sending_anything() {
    let server = server_for(vec![MethodKind::Password], Vec::new()).await;
    let home = Home::new();
    home.trust(&server, 1);

    let error = refused(&home, request(&server, Login::MyKeys, 5432)).await;

    assert_eq!(error, login_refused(LoginProblem::MethodNotAllowed));
    assert!(server.attempts().is_empty());
}

#[cfg(unix)]
mod agent {
    use futures_util::stream;
    use russh::keys::agent::client::AgentClient;
    use russh::keys::agent::server::{Agent, serve};
    use tokio::net::{UnixListener, UnixStream};

    use super::*;

    #[derive(Clone)]
    struct AllowsAll;
    impl Agent for AllowsAll {}

    /// russh's agent on a socket in the home, holding the keys of `seeds`.
    async fn start_agent(home: &mut Home, seeds: std::ops::Range<u8>) {
        let socket = home.path().join("agent");
        let listener = UnixListener::bind(&socket).unwrap();
        let clients = Box::pin(stream::unfold(listener, |listener| async {
            let client = listener.accept().await.map(|(stream, _)| stream);
            Some((client, listener))
        }));
        tokio::spawn(serve(clients, AllowsAll));
        let stream = UnixStream::connect(&socket).await.unwrap();
        let mut client = AgentClient::connect(stream);
        for seed in seeds {
            client.add_identity(&key(seed), &[]).await.unwrap();
        }
        home.environment.system_agent = Some(socket);
    }

    #[tokio::test]
    async fn the_agent_signs() {
        let server = server_for(vec![MethodKind::PublicKey], vec![public(20)]).await;
        let mut home = Home::new();
        start_agent(&mut home, 20..21).await;
        home.trust(&server, 1);

        let used = used(&home, request(&server, Login::MyKeys, 5432)).await;

        assert_eq!(used, UsedLogin::Agent { file: None });
    }

    #[tokio::test]
    async fn seven_keys_in_the_agent_are_tried_five_times() {
        let server = server_for(vec![MethodKind::PublicKey], Vec::new()).await;
        let mut home = Home::new();
        start_agent(&mut home, 20..27).await;
        home.trust(&server, 1);

        let error = refused(&home, request(&server, Login::MyKeys, 5432)).await;

        assert_eq!(error, login_refused(LoginProblem::KeysRejected));
        assert_eq!(server.attempts().len(), 5);
    }

    #[tokio::test]
    async fn of_a_chosen_key_file_only_that_key_is_tried_and_the_agent_signs_it() {
        let server = server_for(vec![MethodKind::PublicKey], vec![public(23)]).await;
        let mut home = Home::new();
        start_agent(&mut home, 20..27).await;
        home.trust(&server, 1);
        // @NOTE: only the public half is on disk, as with a key on a token.
        let file = home.path().join("chosen.pub");
        std::fs::write(&file, public(23).to_openssh().unwrap()).unwrap();

        let used = used(&home, request(&server, Login::KeyFile(file.clone()), 5432)).await;

        assert_eq!(used, UsedLogin::Agent { file: Some(file) });
        assert_eq!(server.attempts().len(), 1);
    }
}
