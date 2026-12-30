#![allow(clippy::unwrap_used)]

use std::net::TcpListener;
use std::path::Path;

use dbased_commands::TlsMode;

use super::*;

// @NOTE: going direct is the one thing a tunnelled connection must never do.
#[tokio::test]
async fn a_tunnelled_connection_never_goes_direct() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let gone = TcpListener::bind("127.0.0.1:0").unwrap();
    let ssh_port = gone.local_addr().unwrap().port();
    drop(gone);
    let home = tempfile::tempdir().unwrap();

    for kind in [ServerKind::Postgres, ServerKind::MySql] {
        let settings = tunnelled(kind, port, ssh_port);
        let options = ConnectOptions {
            timeout: Duration::from_secs(30),
            ssh_secret: None,
            keepalive: None,
            known_hosts: home.path().join("known_hosts"),
            server: Default::default(),
        };
        let mut environment = SshEnvironment::from_system(
            home.path().to_path_buf(),
            options.known_hosts.clone(),
            options.timeout,
            None,
        );
        environment.ssh_program = home.path().join("no-such-ssh");

        let password = Some(SecretString::from("secret"));
        let outcome = connect_in(environment, &settings, password, options).await;

        assert!(matches!(outcome, Err(CoreError::Ssh(_))));
        assert!(listener.accept().is_err(), "something connected");
    }
}

fn tunnelled(kind: ServerKind, port: u16, ssh_port: u16) -> ConnectionSettings {
    let server = ServerEndpoint {
        kind,
        host: "127.0.0.1".into(),
        port,
        user: "ana".into(),
        database: "shop".into(),
        tls: TlsMode::Disable,
        ca_file: None,
        ssh: Some(SshTunnel {
            host: "127.0.0.1".into(),
            port: Some(ssh_port),
            user: Some("ana".into()),
            login: SshLogin::Password,
        }),
    };
    ConnectionSettings::new("a", Endpoint::Server(server))
}

#[test]
fn a_tilde_at_the_start_of_a_key_path_is_the_home() {
    let home = Path::new("/home/ana");
    let expand = |path: &str| in_home(PathBuf::from(path), home);

    assert_eq!(expand("~/.ssh/work"), home.join(".ssh/work"));
    assert_eq!(expand("~"), home);
    assert_eq!(expand("/keys/~/work"), PathBuf::from("/keys/~/work"));
    assert_eq!(expand("~ana/work"), PathBuf::from("~ana/work"));
}
