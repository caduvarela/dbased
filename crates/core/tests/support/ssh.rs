//! An SSH server inside the test (the one of `core::ssh`'s own tests), a wire that can be cut,
//! and a connector that uses neither the machine's `ssh` settings nor its agent.

// @NOTE: each test binary uses a different part of this module.
#![allow(dead_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../src/ssh/tests/server.rs"]
pub mod server;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, Event, HostKey, IdentityProblem, LimitKey,
    PasswordSource, PasswordUpdate, SshLogin, SshTunnel,
};
use dbased_core::ssh::SshEnvironment;
use dbased_core::{ConnectOptions, CoreError, Driver, DriverConnector, connect_in};
use russh::keys::PrivateKey;
use russh::keys::ssh_key::private::Ed25519Keypair;
use secrecy::SecretString;
use tempfile::TempDir;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::rig::Rig;

/// What the test server takes as a password.
pub const PASSWORD: &str = "correct horse";

pub fn key(seed: u8) -> PrivateKey {
    PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]))
}

/// The production connector, with an empty home and no agent.
pub struct Isolated {
    pub home: TempDir,
    /// Read with `ssh -F`; without one there is no `ssh` to ask.
    pub config: Option<PathBuf>,
}

impl Isolated {
    pub fn new() -> Self {
        Self {
            home: tempfile::tempdir().unwrap(),
            config: None,
        }
    }
}

#[async_trait]
impl DriverConnector for Isolated {
    async fn connect(
        &self,
        settings: &ConnectionSettings,
        password: Option<SecretString>,
        options: ConnectOptions,
    ) -> Result<Arc<dyn Driver>, CoreError> {
        let mut environment = SshEnvironment::from_system(
            self.home.path().to_path_buf(),
            options.known_hosts.clone(),
            options.timeout,
            options.keepalive,
        );
        environment.system_agent = None;
        environment.try_pageant = false;
        match &self.config {
            Some(config) => environment.config_file = Some(config.clone()),
            None => environment.ssh_program = self.home.path().join("no-such-ssh"),
        }
        connect_in(environment, settings, password, options).await
    }
}

pub fn tunnel_to(port: u16, login: SshLogin) -> SshTunnel {
    SshTunnel {
        host: "127.0.0.1".into(),
        port: Some(port),
        user: Some("ana".into()),
        login,
    }
}

/// The key an answer showed, and whether it may be trusted.
pub fn shown_key(events: &[Event]) -> (HostKey, bool) {
    let Some(Event::RequestFailed { error, .. }) = events.last() else {
        panic!("{events:?}");
    };
    match error.identity.as_deref() {
        Some(IdentityProblem::HostKey {
            presented,
            may_trust,
            ..
        }) => (presented.clone(), *may_trust),
        other => panic!("no key was shown: {other:?} {}", error.message),
    }
}

/// Saves a connection, with the database password and the SSH one for later.
pub async fn save(rig: &mut Rig, settings: ConnectionSettings, password: &str) -> ConnectionId {
    let events = rig
        .ask(|request| Command::SaveConnection {
            request,
            id: None,
            settings,
            password: PasswordUpdate::Save(SecretString::from(password)),
            ssh_secret: PasswordUpdate::Save(SecretString::from(PASSWORD)),
            folder: None,
        })
        .await;
    match events.last() {
        Some(Event::ConnectionSaved { id, .. }) => *id,
        other => panic!("not saved: {other:?}"),
    }
}

pub async fn connect(rig: &mut Rig, id: ConnectionId) -> Vec<Event> {
    rig.ask(|request| Command::Connect {
        request,
        id,
        password: PasswordSource::Saved,
        ssh_secret: PasswordSource::Saved,
    })
    .await
}

/// Connects, answering the question about the server's key as the user would the first time.
pub async fn trust_and_connect(rig: &mut Rig, id: ConnectionId) {
    let first = connect(rig, id).await;
    let (key, may_trust) = shown_key(&first);
    assert!(may_trust);
    let trusted = rig
        .ask(|request| Command::TrustHostKey { request, key })
        .await;
    assert!(completed(&trusted), "{trusted:?}");
    let connected = connect(rig, id).await;
    assert!(completed(&connected), "{connected:?}");
}

pub fn completed(events: &[Event]) -> bool {
    matches!(events.last(), Some(Event::RequestCompleted { .. }))
}

pub async fn set_keepalive(rig: &mut Rig, seconds: u64) {
    let events = rig
        .ask(|request| Command::SetLimits {
            request,
            changes: vec![(LimitKey::SshKeepaliveSeconds, seconds)],
        })
        .await;
    assert!(completed(&events), "{events:?}");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Network {
    Works,
    /// Nothing passes and nothing is closed, as when a cable is pulled.
    Silent,
    Broken,
}

/// Between the Core and the SSH server, to be cut at will.
pub struct Wire {
    pub port: u16,
    network: Arc<watch::Sender<Network>>,
    accepting: JoinHandle<()>,
}

impl Wire {
    pub async fn start(to: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let network = Arc::new(watch::Sender::new(Network::Works));
        let shared = network.clone();
        let accepting = tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                let server = TcpStream::connect(("127.0.0.1", to)).await.unwrap();
                tokio::spawn(carry(client, server, shared.subscribe()));
            }
        });
        Self {
            port,
            network,
            accepting,
        }
    }

    pub fn set(&self, network: Network) {
        self.network.send_replace(network);
    }

    /// Cuts what is open now and lets new connections through.
    pub async fn cut(&self) {
        self.set(Network::Broken);
        // @NOTE: each carrier has to see it before the network works again.
        tokio::time::sleep(Duration::from_millis(200)).await;
        self.set(Network::Works);
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}

async fn carry(
    mut client: TcpStream,
    mut server: TcpStream,
    mut network: watch::Receiver<Network>,
) {
    let cut = tokio::select! {
        _ = tokio::io::copy_bidirectional(&mut client, &mut server) => return,
        cut = network.wait_for(|network| *network != Network::Works) => cut.map(|cut| *cut),
    };
    if cut.is_ok_and(|cut| cut == Network::Silent) {
        network
            .wait_for(|network| *network != Network::Silent)
            .await
            .ok();
    }
}
