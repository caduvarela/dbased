//! The whole of `core::ssh` against russh's own server, inside the test process.

#![allow(clippy::unwrap_used)]

mod drops;
mod host_keys;
mod login;
mod server;
mod tunnel;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::{PrivateKey, PublicKey};
use secrecy::SecretString;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

use server::TestServer;

use super::*;

const PASSWORD: &str = "correct horse";
/// Long, so that a slow machine never fails a test for its speed.
const GENEROUS: Duration = Duration::from_secs(60);

fn key(seed: u8) -> PrivateKey {
    PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]))
}

fn public(seed: u8) -> PublicKey {
    key(seed).public_key().clone()
}

/// A user's home with nothing in it, and an environment that uses neither the machine's `ssh`
/// nor its agent.
struct Home {
    directory: tempfile::TempDir,
    environment: SshEnvironment,
}

impl Home {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let home = directory.path().to_path_buf();
        std::fs::create_dir(home.join(".ssh")).unwrap();
        let mut environment =
            SshEnvironment::from_system(home.clone(), home.join("ours"), GENEROUS, None);
        environment.ssh_program = home.join("no-such-ssh");
        environment.system_agent = None;
        environment.try_pageant = false;
        Self {
            directory,
            environment,
        }
    }

    fn path(&self) -> &Path {
        self.directory.path()
    }

    fn own_known_hosts(&self) -> PathBuf {
        self.environment.own_known_hosts.clone()
    }

    /// `~/.ssh/known_hosts`, which DBased only reads.
    fn their_known_hosts(&self) -> PathBuf {
        self.path().join(".ssh").join("known_hosts")
    }

    fn trust(&self, server: &TestServer, seed: u8) {
        let line = format!(
            "[127.0.0.1]:{} {}\n",
            server.port,
            public(seed).to_openssh().unwrap()
        );
        std::fs::write(self.their_known_hosts(), line).unwrap();
    }

    /// A key file made by `ssh-keygen`, which Linux and Windows both bring.
    fn key_file(&self, name: &str, kind: &str, passphrase: &str) -> (PathBuf, PublicKey) {
        let file = self.path().join(".ssh").join(name);
        let status = Command::new("ssh-keygen")
            .args(["-q", "-t", kind, "-N", passphrase, "-C", "test", "-f"])
            .arg(&file)
            .status()
            .unwrap();
        assert!(status.success());
        let text = std::fs::read_to_string(file.with_extension("pub")).unwrap();
        (file, PublicKey::from_openssh(text.trim()).unwrap())
    }
}

fn request(server: &TestServer, login: Login, target_port: u16) -> TunnelRequest {
    TunnelRequest {
        server: ServerRequest {
            name: "127.0.0.1".to_string(),
            port: Some(server.port),
            user: Some("ana".to_string()),
        },
        login,
        secret: None,
        target_host: "127.0.0.1".to_string(),
        target_port,
    }
}

fn with_secret(mut request: TunnelRequest, secret: &str) -> TunnelRequest {
    request.secret = Some(SecretString::from(secret));
    request
}

/// Answers every byte with the same byte; stands for the database.
async fn echo_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut read, mut write) = stream.split();
                tokio::io::copy(&mut read, &mut write).await.ok();
            });
        }
    });
    port
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<S: AsyncRead + AsyncWrite + Unpin + Send> Stream for S {}

/// Connects to the tunnel's local end, as sqlx does.
async fn connect(endpoint: &Endpoint) -> Box<dyn Stream> {
    match endpoint {
        #[cfg(unix)]
        Endpoint::Unix { socket, .. } => {
            Box::new(tokio::net::UnixStream::connect(socket).await.unwrap())
        }
        Endpoint::Loopback(address) => Box::new(TcpStream::connect(address).await.unwrap()),
        #[cfg(not(unix))]
        Endpoint::Unix { .. } => panic!("no Unix sockets here"),
    }
}

async fn round_trip(stream: &mut Box<dyn Stream>, message: &[u8]) {
    stream.write_all(message).await.unwrap();
    let mut received = vec![0; message.len()];
    tokio::time::timeout(GENEROUS, stream.read_exact(&mut received))
        .await
        .expect("no answer through the tunnel")
        .unwrap();
    assert_eq!(received, message);
}

/// The error of a connection that must not open.
async fn refused(home: &Home, request: TunnelRequest) -> SshError {
    match Tunnel::open(&home.environment, request).await {
        Ok(_) => panic!("the tunnel opened"),
        Err(error) => error,
    }
}
