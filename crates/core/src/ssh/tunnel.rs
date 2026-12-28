//! One SSH connection for each open database connection, and one channel of it for each client
//! of the private socket (docs/PROJECT.md 28.5 and 28.6).

use std::fmt;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use dbased_commands::NetworkCause;
use russh::client::{self, Config, DisconnectReason, Handle, Handler};
use russh::keys::{PublicKey, PublicKeyOrCertificate};
use russh::{ChannelOpenFailure, Disconnect};
use secrecy::SecretString;
use tokio::net::{TcpStream, lookup_host};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};

use super::config::{AddressFamily, ResolvedServer, ServerRequest, SshEnvironment, resolve};
use super::error::{SshError, Unsupported};
use super::host_keys::{KnownHosts, Verdict};
use super::login::{Authentication, Login, UsedLogin};
use super::socket::{Endpoint, LocalListener, LocalStream, SocketDirectory};

/// Questions without an answer before the connection is given up.
const UNANSWERED_KEEPALIVES: usize = 3;
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

/// What is needed to open a tunnel. Host and port of the database are as the SSH server sees
/// them.
#[derive(Debug, Clone)]
pub struct TunnelRequest {
    pub server: ServerRequest,
    pub login: Login,
    /// The password, or the passphrase of a key file.
    pub secret: Option<SecretString>,
    pub target_host: String,
    pub target_port: u16,
}

/// What was used to open it, for the test result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelDetails {
    pub user: String,
    pub host: String,
    pub port: u16,
    pub login: UsedLogin,
    /// A config that was not read because `ssh` is not installed.
    pub ignored_config: Option<std::path::PathBuf>,
}

/// An open tunnel. Dropping it closes it; [`Tunnel::close`] also tells the server.
pub struct Tunnel {
    session: Arc<Handle<Client>>,
    state: Arc<State>,
    endpoint: Endpoint,
    details: TunnelDetails,
    accepting: Mutex<Option<JoinHandle<()>>>,
    directory: Mutex<Option<SocketDirectory>>,
}

/// Why the tunnel or its last channel failed.
#[derive(Debug, Default)]
struct State {
    lost: watch::Sender<Option<NetworkCause>>,
    channel: Mutex<Option<SshError>>,
}

impl Tunnel {
    /// Connects, checks the server's key, logs in and starts listening, in that order. It never
    /// waits for the user: what needs an answer comes back as an error.
    pub async fn open(
        environment: &SshEnvironment,
        request: TunnelRequest,
    ) -> Result<Tunnel, SshError> {
        let server = resolve(environment, &request.server).await?;
        let state = Arc::new(State::default());
        let (session, login) = establish(environment, &server, &request, &state).await?;

        let (listener, directory, endpoint) =
            LocalListener::bind(request.target_port, &environment.variables).await?;
        let session = Arc::new(session);
        let target = Target {
            host: request.target_host,
            port: request.target_port,
        };
        let accepting = tokio::spawn(accept(listener, session.clone(), state.clone(), target));
        Ok(Tunnel {
            session,
            state,
            endpoint,
            details: TunnelDetails {
                user: server.user,
                host: server.host,
                port: server.port,
                login,
                ignored_config: server.ignored_config,
            },
            accepting: Mutex::new(Some(accepting)),
            directory: Mutex::new(Some(directory)),
        })
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub fn details(&self) -> &TunnelDetails {
        &self.details
    }

    /// Whether the SSH connection is gone. It is not opened again: that is a new tunnel.
    pub fn is_lost(&self) -> bool {
        self.session.is_closed() || self.state.lost.borrow().is_some()
    }

    /// Resolves once the SSH connection has ended, closed by us or not.
    pub fn loss(&self) -> impl Future<Output = ()> + Send + use<> {
        let mut lost = self.state.lost.subscribe();
        async move {
            // @NOTE: an error means the tunnel is gone altogether, which is the same answer.
            lost.wait_for(Option::is_some).await.map(drop).ok();
        }
    }

    /// What the database driver could not see: its socket was only closed. A drop wins over the
    /// failure of one channel.
    pub fn failure(&self) -> Option<SshError> {
        let lost = self.state.lost.borrow().clone();
        if let Some(reason) = lost {
            return Some(SshError::Lost(reason));
        }
        if self.session.is_closed() {
            return Some(SshError::Lost(NetworkCause::Closed));
        }
        lock(&self.state.channel).clone()
    }

    /// Removes the socket, closes every channel and says goodbye to the server.
    pub async fn close(&self) {
        let accepting = lock(&self.accepting).take();
        if let Some(accepting) = accepting {
            accepting.abort();
            // @NOTE: the listener is gone only once the task is.
            accepting.await.ok();
        }
        lock(&self.directory).take();
        let goodbye = self.session.disconnect(Disconnect::ByApplication, "", "");
        goodbye.await.ok();
    }
}

impl fmt::Debug for Tunnel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Tunnel")
            .field("endpoint", &self.endpoint)
            .field("details", &self.details)
            .finish_non_exhaustive()
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        if let Some(accepting) = lock(&self.accepting).take() {
            accepting.abort();
        }
    }
}

// @NOTE: nothing panics while holding one.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The connection with its key checked and the user logged in.
async fn establish(
    environment: &SshEnvironment,
    server: &ResolvedServer,
    request: &TunnelRequest,
    state: &Arc<State>,
) -> Result<(Handle<Client>, UsedLogin), SshError> {
    let (name, port) = server.host_key_name();
    let known = KnownHosts::read(
        &name,
        port,
        &server.known_hosts,
        &environment.own_known_hosts,
    )?;
    let unreachable = |cause: NetworkCause| SshError::Unreachable {
        host: server.host.clone(),
        port: server.port,
        cause,
    };
    let late = |_| unreachable(NetworkCause::TimedOut);
    let limit = environment.connect_timeout;

    let stream = tokio::time::timeout(limit, connect_tcp(server))
        .await
        .map_err(late)?
        .map_err(unreachable)?;
    let config = config(environment, &known);
    let client = Client {
        known,
        strict: server.strict_host_keys,
        state: state.clone(),
    };
    let logged_in = async {
        let mut session = client::connect_stream(Arc::new(config), stream, client).await?;
        let authentication = Authentication {
            handle: &mut session,
            environment,
            server,
            secret: request.secret.as_ref(),
        };
        let login = authentication.run(&request.login).await?;
        Ok((session, login))
    };
    tokio::time::timeout(limit, logged_in).await.map_err(late)?
}

async fn connect_tcp(server: &ResolvedServer) -> Result<TcpStream, NetworkCause> {
    // @NOTE: the system gives a failed lookup no error kind of its own.
    let addresses = lookup_host((server.host.as_str(), server.port))
        .await
        .map_err(|_| NetworkCause::NameNotFound)?;
    let wanted = |address: &SocketAddr| match server.address_family {
        AddressFamily::Any => true,
        AddressFamily::Ipv4 => address.is_ipv4(),
        AddressFamily::Ipv6 => address.is_ipv6(),
    };
    let mut last_cause = NetworkCause::NameNotFound;
    for address in addresses.filter(wanted) {
        match TcpStream::connect(address).await {
            Ok(stream) => {
                stream.set_nodelay(true).ok();
                return Ok(stream);
            }
            Err(error) => last_cause = error.kind().into(),
        }
    }
    Err(last_cause)
}

fn config(environment: &SshEnvironment, known: &KnownHosts) -> Config {
    let mut config = Config::default();
    config.keepalive_interval = environment.keepalive;
    config.keepalive_max = UNANSWERED_KEEPALIVES;
    // @NOTE: the only limit on a write that a silent network never takes; the keepalives give
    // up first when nothing is being written.
    config.inactivity_timeout = environment.keepalive.map(|interval| interval * 5);
    config.preferred.key = known.known_kinds_first(&config.preferred.key).into();
    config
}

struct Client {
    known: KnownHosts,
    strict: bool,
    state: Arc<State>,
}

impl Client {
    fn check(&self, key: &PublicKey) -> Result<(), SshError> {
        let presented = || self.known.host_key(key);
        match self.known.verdict(key) {
            Verdict::Known => Ok(()),
            Verdict::Unknown => Err(SshError::HostKeyUnknown {
                key: Box::new(presented()?),
                strict: self.strict,
            }),
            Verdict::Changed(known) => Err(SshError::HostKeyChanged {
                presented: Box::new(presented()?),
                known: Box::new(known),
            }),
            Verdict::Revoked(known) => Err(SshError::HostKeyRevoked {
                presented: Box::new(presented()?),
                known: Box::new(known),
            }),
        }
    }
}

impl Handler for Client {
    type Error = SshError;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, SshError> {
        match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => self.check(key).map(|()| true),
            // @NOTE: never asked for, so a server that sends one is not believed.
            PublicKeyOrCertificate::Certificate(_) => Err(SshError::Unsupported(
                Unsupported::Option("a certificate as the server's key".to_string()),
            )),
        }
    }

    async fn disconnected(&mut self, reason: DisconnectReason<SshError>) -> Result<(), SshError> {
        match reason {
            DisconnectReason::ReceivedDisconnect(info) => {
                let said = info.message.trim();
                let cause = if said.is_empty() {
                    NetworkCause::Closed
                } else {
                    NetworkCause::Other(said.to_string())
                };
                self.state.lost.send_replace(Some(cause));
                Ok(())
            }
            DisconnectReason::Error(error) => {
                let cause = match &error {
                    SshError::Lost(cause) => cause.clone(),
                    other => NetworkCause::Other(other.to_string()),
                };
                self.state.lost.send_replace(Some(cause));
                Err(error)
            }
        }
    }
}

#[derive(Debug, Clone)]
struct Target {
    host: String,
    port: u16,
}

/// Owns the forwarding tasks, so that aborting it closes every channel.
async fn accept(
    listener: LocalListener,
    session: Arc<Handle<Client>>,
    state: Arc<State>,
    target: Target,
) {
    let mut forwards = JoinSet::new();
    loop {
        match listener.accept().await {
            Ok(client) => {
                forwards.spawn(forward(
                    client,
                    session.clone(),
                    state.clone(),
                    target.clone(),
                ));
            }
            // @NOTE: such as too many open files; spinning would not help.
            Err(_) => tokio::time::sleep(ACCEPT_PAUSE).await,
        }
        while forwards.try_join_next().is_some() {}
    }
}

/// Copies between one client and its own channel. A client that stops reading stops only its
/// own channel: the channel's window fills and the server holds back that one.
async fn forward(
    mut client: LocalStream,
    session: Arc<Handle<Client>>,
    state: Arc<State>,
    target: Target,
) {
    let opened = session
        .channel_open_direct_tcpip(target.host.as_str(), u32::from(target.port), "127.0.0.1", 0)
        .await;
    match opened {
        Ok(channel) => {
            lock(&state.channel).take();
            let mut remote = channel.into_stream();
            // @NOTE: an error here is the client or the tunnel going away, which each sees.
            tokio::io::copy_bidirectional(&mut client, &mut remote)
                .await
                .ok();
        }
        Err(error) => *lock(&state.channel) = Some(channel_error(error, &target)),
    }
}

fn channel_error(error: russh::Error, target: &Target) -> SshError {
    match error {
        russh::Error::ChannelOpenFailure(ChannelOpenFailure::AdministrativelyProhibited) => {
            SshError::ForwardingRefused
        }
        russh::Error::ChannelOpenFailure(ChannelOpenFailure::ConnectFailed) => {
            SshError::TargetUnreachable {
                host: target.host.clone(),
                port: target.port,
            }
        }
        russh::Error::ChannelOpenFailure(reason) => SshError::Protocol(format!("{reason:?}")),
        error => SshError::from(error),
    }
}
