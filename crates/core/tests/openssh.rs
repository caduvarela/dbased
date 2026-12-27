//! `core::ssh` against a real OpenSSH server in a container, with the system's `ssh-keygen`,
//! `ssh-agent` and `ssh -G`.

#![cfg(all(unix, feature = "integration"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

use dbased_core::ssh::{
    Endpoint, Login, LoginProblem, SecretKind, ServerRequest, SshEnvironment, SshError, Tunnel,
    TunnelRequest, UsedLogin, trust_host_key,
};
use secrecy::SecretString;
use testcontainers::core::{ExecCommand, IntoContainerPort, WaitFor};
use testcontainers::runners::{AsyncBuilder, AsyncRunner};
use testcontainers::{ContainerAsync, GenericBuildableImage, GenericImage, ImageExt};
use tokio::io::AsyncReadExt as _;

const PASSWORD: &str = "correct horse";
const PASSPHRASE: &str = "open sesame";

// @NOTE: `ana` takes passwords and keys, `bob` only "keyboard-interactive" and `carl` may not
// forward. Penalties are off because the tests fail logins on purpose.
const DOCKERFILE: &str = r#"
FROM debian:13
RUN apt-get update && apt-get install -y --no-install-recommends openssh-server \
 && mkdir -p /run/sshd && ssh-keygen -A \
 && for user in ana bob carl; do useradd -m $user && echo "$user:correct horse" | chpasswd; done
RUN printf '%s\n' \
 'PasswordAuthentication yes' \
 'KbdInteractiveAuthentication no' \
 'AuthorizedKeysFile /etc/ssh/test_keys' \
 'MaxSessions 2' \
 'MaxStartups 100' \
 'PerSourcePenalties no' \
 'Match User bob' \
 '    PasswordAuthentication no' \
 '    KbdInteractiveAuthentication yes' \
 'Match User carl' \
 '    AllowTcpForwarding no' \
 > /etc/ssh/sshd_config.d/00-test.conf
CMD ["/usr/sbin/sshd", "-D", "-e"]
"#;

struct Setup {
    container: ContainerAsync<GenericImage>,
    port: u16,
    home: tempfile::TempDir,
    environment: SshEnvironment,
}

fn run(program: &str, arguments: &[&str]) {
    let status = Command::new(program).args(arguments).status().unwrap();
    assert!(status.success(), "{program} {arguments:?}");
}

fn key_file(directory: &Path, name: &str, kind: &str, passphrase: &str) -> (PathBuf, String) {
    let file = directory.join(name);
    let path = file.to_str().unwrap();
    run(
        "ssh-keygen",
        &["-q", "-t", kind, "-N", passphrase, "-f", path],
    );
    let public = fs::read_to_string(file.with_extension("pub")).unwrap();
    (file, public)
}

async fn start(authorized: String, home: tempfile::TempDir) -> Setup {
    let image = GenericBuildableImage::new("dbased-test-openssh", "1")
        .with_dockerfile_string(DOCKERFILE)
        .build_image()
        .await
        .unwrap();
    let container = image
        .with_exposed_port(22.tcp())
        .with_wait_for(WaitFor::message_on_stderr("Server listening"))
        .with_copy_to("/etc/ssh/test_keys", authorized.into_bytes())
        .with_startup_timeout(Duration::from_secs(120))
        .start()
        .await
        .unwrap();
    let port = container.get_host_port_ipv4(22.tcp()).await.unwrap();
    let mut environment = SshEnvironment::from_system(
        home.path().to_path_buf(),
        home.path().join("ours"),
        Duration::from_secs(60),
        Some(Duration::from_secs(15)),
    );
    // @NOTE: neither the machine's config nor its agent.
    let config = home.path().join("config");
    fs::write(
        &config,
        format!(
            "Host work\n HostName 127.0.0.1\n Port {port}\n User ana\n UserKnownHostsFile {0}/theirs\n GlobalKnownHostsFile none\nHost *\n UserKnownHostsFile {0}/theirs\n GlobalKnownHostsFile none\n",
            home.path().display()
        ),
    )
    .unwrap();
    environment.config_file = Some(config);
    environment.system_agent = None;
    Setup {
        container,
        port,
        home,
        environment,
    }
}

impl Setup {
    fn request(&self, user: &str, login: Login, secret: Option<&str>) -> TunnelRequest {
        TunnelRequest {
            server: ServerRequest {
                name: "127.0.0.1".to_string(),
                port: Some(self.port),
                user: Some(user.to_string()),
            },
            login,
            secret: secret.map(SecretString::from),
            // @NOTE: the server itself, as the SSH server sees it: its banner is the proof.
            target_host: "localhost".to_string(),
            target_port: 22,
        }
    }

    async fn open(&self, request: TunnelRequest) -> Result<Tunnel, SshError> {
        Tunnel::open(&self.environment, request).await
    }

    async fn login(&self, user: &str, login: Login, secret: Option<&str>) -> UsedLogin {
        let tunnel = self.open(self.request(user, login, secret)).await.unwrap();
        assert_banner(&tunnel).await;
        let used = tunnel.details().login.clone();
        tunnel.close().await;
        used
    }

    async fn file_in_container(&self, path: &str) -> String {
        let mut result = self
            .container
            .exec(ExecCommand::new(["cat", path]))
            .await
            .unwrap();
        String::from_utf8(result.stdout_to_vec().await.unwrap()).unwrap()
    }
}

async fn connect(tunnel: &Tunnel) -> tokio::net::UnixStream {
    let Endpoint::Unix { socket, .. } = tunnel.endpoint() else {
        panic!("not a Unix socket");
    };
    tokio::net::UnixStream::connect(socket).await.unwrap()
}

async fn assert_banner(tunnel: &Tunnel) {
    let mut stream = connect(tunnel).await;
    read_banner(&mut stream).await;
}

async fn read_banner(stream: &mut tokio::net::UnixStream) {
    let mut banner = [0; 8];
    tokio::time::timeout(Duration::from_secs(60), stream.read_exact(&mut banner))
        .await
        .expect("no answer through the tunnel")
        .unwrap();
    assert_eq!(&banner, b"SSH-2.0-");
}

struct Agent(Child);

impl Drop for Agent {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

async fn start_agent(directory: &Path, key: &Path) -> (Agent, PathBuf) {
    let socket = directory.join("agent");
    let agent = Agent(
        Command::new("ssh-agent")
            .arg("-D")
            .arg("-a")
            .arg(&socket)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    while !socket.exists() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let added = Command::new("ssh-add")
        .arg(key)
        .env("SSH_AUTH_SOCK", &socket)
        .status()
        .unwrap();
    assert!(added.success());
    (agent, socket)
}

#[tokio::test]
async fn a_real_openssh_server() {
    let home = tempfile::tempdir().unwrap();
    let (rsa, rsa_public) = key_file(home.path(), "rsa", "rsa", "");
    let (locked, locked_public) = key_file(home.path(), "locked", "ed25519", PASSPHRASE);
    let (held, held_public) = key_file(home.path(), "held", "ecdsa", "");
    let authorized = [rsa_public, locked_public, held_public].concat();
    let mut setup = start(authorized, home).await;

    // The key: asked about once, then accepted; nothing else opens before.
    let first = setup.request("ana", Login::Password, Some(PASSWORD));
    let error = setup.open(first.clone()).await.err().unwrap();
    let SshError::HostKeyUnknown { key, .. } = error else {
        panic!("{error:?}");
    };
    trust_host_key(&setup.environment.own_known_hosts, &key).unwrap();

    // Many channels, though the server allows two sessions.
    let tunnel = setup.open(first).await.unwrap();
    let mut channels = Vec::new();
    for _ in 0..30 {
        channels.push(connect(&tunnel).await);
    }
    for channel in &mut channels {
        read_banner(channel).await;
    }
    tunnel.close().await;

    let wrong = setup.request("ana", Login::Password, Some("wrong"));
    assert_eq!(
        setup.open(wrong).await.err(),
        Some(SshError::LoginRefused(LoginProblem::PasswordRejected))
    );
    assert_eq!(
        setup.login("bob", Login::Password, Some(PASSWORD)).await,
        UsedLogin::Password
    );
    assert_eq!(
        setup.login("ana", Login::KeyFile(rsa.clone()), None).await,
        UsedLogin::KeyFile(rsa)
    );
    let without_passphrase = setup.request("ana", Login::KeyFile(locked.clone()), None);
    assert_eq!(
        setup.open(without_passphrase).await.err(),
        Some(SshError::SecretRequired(SecretKind::Passphrase(
            locked.clone()
        )))
    );
    assert_eq!(
        setup
            .login("ana", Login::KeyFile(locked.clone()), Some(PASSPHRASE))
            .await,
        UsedLogin::KeyFile(locked)
    );

    let (_agent, socket) = start_agent(setup.home.path(), &held).await;
    setup.environment.system_agent = Some(socket);
    assert_eq!(
        setup.login("ana", Login::MyKeys, None).await,
        UsedLogin::Agent { file: None }
    );
    setup.environment.system_agent = None;

    let carl = setup.request("carl", Login::Password, Some(PASSWORD));
    let tunnel = setup.open(carl).await.unwrap();
    let mut byte = [0; 1];
    let read = connect(&tunnel).await.read(&mut byte).await;
    assert!(!matches!(read, Ok(1..)));
    assert_eq!(tunnel.failure(), Some(SshError::ForwardingRefused));
    tunnel.close().await;

    let mut nowhere = setup.request("ana", Login::Password, Some(PASSWORD));
    nowhere.target_port = 1;
    let tunnel = setup.open(nowhere).await.unwrap();
    let read = connect(&tunnel).await.read(&mut byte).await;
    assert!(!matches!(read, Ok(1..)));
    assert_eq!(
        tunnel.failure(),
        Some(SshError::TargetUnreachable {
            host: "localhost".to_string(),
            port: 1
        })
    );
    tunnel.close().await;

    // A name of the config is enough, with the key saved under the kind that was trusted.
    let mut named = setup.request("ana", Login::Password, Some(PASSWORD));
    named.server = ServerRequest {
        name: "work".to_string(),
        port: None,
        user: None,
    };
    let tunnel = setup.open(named.clone()).await.unwrap();
    assert_eq!(tunnel.details().port, setup.port);
    assert_eq!(tunnel.details().user, "ana");
    tunnel.close().await;

    // Each kind of the server's keys is accepted when it is the one known, also with the name
    // hashed by `ssh-keygen`.
    fs::remove_file(&setup.environment.own_known_hosts).unwrap();
    let theirs = setup.home.path().join("theirs");
    for kind in ["rsa", "ecdsa", "ed25519"] {
        let path = format!("/etc/ssh/ssh_host_{kind}_key.pub");
        let public = setup.file_in_container(&path).await;
        let line = format!("[127.0.0.1]:{} {public}", setup.port);
        fs::write(&theirs, line).unwrap();
        setup.login("ana", Login::Password, Some(PASSWORD)).await;
        run("ssh-keygen", &["-q", "-H", "-f", theirs.to_str().unwrap()]);
        assert!(fs::read_to_string(&theirs).unwrap().starts_with("|1|"));
        setup.login("ana", Login::Password, Some(PASSWORD)).await;
    }
}
