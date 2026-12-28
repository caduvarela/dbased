//! A connection that goes silent or breaks, idle, busy and while paused.

use dbased_commands::NetworkCause;
use std::sync::Arc;

use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::server::{Rules, TestServer};
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Network {
    Works,
    /// Nothing passes and nothing is closed, as when a cable is pulled.
    Silent,
    Broken,
}

/// Between the client and the server, to be cut at will.
struct Wire {
    port: u16,
    network: Arc<watch::Sender<Network>>,
    accepting: JoinHandle<()>,
}

impl Wire {
    async fn start(to: u16) -> Self {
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

    fn set(&self, network: Network) {
        self.network.send_replace(network);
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
            .wait_for(|network| *network == Network::Broken)
            .await
            .ok();
    }
}

struct Cut {
    wire: Wire,
    tunnel: Tunnel,
    _server: TestServer,
    home: Home,
}

/// A tunnel through a wire, with a keepalive short enough to wait for.
async fn tunnel_through_a_wire(keepalive: Duration) -> Cut {
    let server = TestServer::start(Rules::default()).await;
    let wire = Wire::start(server.port).await;
    let mut home = Home::new();
    home.environment.keepalive = Some(keepalive);
    let line = format!(
        "[127.0.0.1]:{} {}\n",
        wire.port,
        public(1).to_openssh().unwrap()
    );
    std::fs::write(home.their_known_hosts(), line).unwrap();
    let mut request = with_secret(
        request(&server, Login::Password, echo_server().await),
        PASSWORD,
    );
    request.server.port = Some(wire.port);
    let tunnel = Tunnel::open(&home.environment, request).await.unwrap();
    Cut {
        wire,
        tunnel,
        _server: server,
        home,
    }
}

async fn wait_for_the_loss(tunnel: &Tunnel) -> NetworkCause {
    let lost = async {
        while !tunnel.is_lost() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(GENEROUS, lost)
        .await
        .expect("the drop went unnoticed");
    let Some(SshError::Lost(reason)) = tunnel.failure() else {
        panic!("{:?}", tunnel.failure());
    };
    reason
}

#[tokio::test]
async fn a_silent_drop_of_an_idle_tunnel_is_noticed_and_its_reason_kept() {
    let cut = tunnel_through_a_wire(Duration::from_millis(500)).await;
    let mut client = connect(cut.tunnel.endpoint()).await;
    round_trip(&mut client, b"ping").await;

    cut.wire.set(Network::Silent);
    let reason = wait_for_the_loss(&cut.tunnel).await;

    assert_eq!(reason, NetworkCause::TimedOut);
    // @NOTE: the driver sees its connection end; asking again gives the same reason.
    let mut byte = [0; 1];
    let read = tokio::time::timeout(GENEROUS, client.read(&mut byte)).await;
    assert!(!matches!(read.unwrap(), Ok(1..)));
    assert_eq!(cut.tunnel.failure(), Some(SshError::Lost(reason)));
    cut.tunnel.close().await;
}

#[tokio::test]
async fn an_abrupt_drop_during_a_transfer_and_while_paused_is_noticed() {
    let cut = tunnel_through_a_wire(Duration::from_secs(30)).await;
    let paused = connect(cut.tunnel.endpoint()).await;
    let (mut unread, mut flood) = tokio::io::split(paused);
    let flooding = tokio::spawn(async move {
        let block = vec![7u8; 64 * 1024];
        while flood.write_all(&block).await.is_ok() {}
    });
    let mut busy = connect(cut.tunnel.endpoint()).await;
    round_trip(&mut busy, &[1; 64 * 1024]).await;

    cut.wire.set(Network::Broken);
    wait_for_the_loss(&cut.tunnel).await;

    // @NOTE: the paused client gets what was on the way, then the end.
    let ended = async {
        let mut rest = Vec::new();
        unread.read_to_end(&mut rest).await.ok();
    };
    tokio::time::timeout(GENEROUS, ended).await.unwrap();
    drop(cut.home);
    flooding.abort();
}
