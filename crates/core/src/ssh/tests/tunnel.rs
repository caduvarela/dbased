//! Channels, forwarding failures, the private socket and what never gets printed.

use super::server::{Rules, TestServer};
use super::*;

async fn open(home: &Home, server: &TestServer, target_port: u16) -> Tunnel {
    home.trust(server, 1);
    let request = with_secret(request(server, Login::Password, target_port), PASSWORD);
    Tunnel::open(&home.environment, request).await.unwrap()
}

#[tokio::test]
async fn one_tunnel_carries_many_channels_and_a_paused_one_blocks_no_other() {
    let server = TestServer::start(Rules::default()).await;
    let home = Home::new();
    let tunnel = open(&home, &server, echo_server().await).await;

    // @NOTE: more than every window and buffer on the way holds, and never read.
    let paused = connect(tunnel.endpoint()).await;
    let (unread, mut flood) = tokio::io::split(paused);
    let flooding = tokio::spawn(async move {
        let block = vec![7u8; 64 * 1024];
        while flood.write_all(&block).await.is_ok() {}
    });
    let mut others = Vec::new();
    for _ in 0..8 {
        others.push(connect(tunnel.endpoint()).await);
    }
    for (number, other) in others.iter_mut().enumerate() {
        for _ in 0..20 {
            round_trip(other, &vec![number as u8; 32 * 1024]).await;
        }
    }

    assert!(!flooding.is_finished());
    assert_eq!(server.channels(), 9);
    assert_eq!(tunnel.failure(), None);
    flooding.abort();
    drop(unread);
    tunnel.close().await;
}

#[tokio::test]
async fn refused_forwarding_and_an_unreachable_target_are_told_apart() {
    let rules = Rules {
        forwarding: false,
        ..Rules::default()
    };
    let server = TestServer::start(rules).await;
    let home = Home::new();
    let closed_port = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        listener.local_addr().unwrap().port()
    };

    let tunnel = open(&home, &server, closed_port).await;
    read_end(connect(tunnel.endpoint()).await).await;
    assert_eq!(tunnel.failure(), Some(SshError::ForwardingRefused));
    tunnel.close().await;

    server.rules.lock().unwrap().forwarding = true;
    let tunnel = open(&home, &server, closed_port).await;
    read_end(connect(tunnel.endpoint()).await).await;
    assert_eq!(
        tunnel.failure(),
        Some(SshError::TargetUnreachable {
            host: "127.0.0.1".to_string(),
            port: closed_port
        })
    );
    assert!(!tunnel.is_lost());
}

/// The client of a channel that never opened sees its connection end.
async fn read_end(mut stream: Box<dyn Stream>) {
    let mut byte = [0; 1];
    let read = tokio::time::timeout(GENEROUS, stream.read(&mut byte))
        .await
        .expect("the client was left waiting");
    assert!(!matches!(read, Ok(1..)));
}

#[tokio::test]
async fn an_unreachable_ssh_server_is_said() {
    let server = TestServer::start(Rules::default()).await;
    let home = Home::new();
    let mut request = request(&server, Login::Password, 5432);
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    request.server.port = Some(closed.local_addr().unwrap().port());
    drop(closed);

    let error = refused(&home, request).await;

    assert!(matches!(error, SshError::Unreachable { .. }), "{error:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn the_socket_is_private_and_gone_after_closing_or_dropping() {
    use std::os::unix::fs::PermissionsExt as _;

    let server = TestServer::start(Rules::default()).await;
    let home = Home::new();
    let target = echo_server().await;

    for closes in [true, false] {
        let tunnel = open(&home, &server, target).await;
        let Endpoint::Unix { directory, socket } = tunnel.endpoint().clone() else {
            panic!("not a Unix socket");
        };
        let mode = std::fs::metadata(&directory).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        assert_eq!(socket, directory.join(format!(".s.PGSQL.{target}")));
        let mut client = connect(tunnel.endpoint()).await;
        round_trip(&mut client, b"ping").await;

        if closes {
            tunnel.close().await;
        } else {
            drop(tunnel);
        }

        assert!(!directory.exists());
        read_end(client).await;
    }
}

/// On Windows the port is open to every process of the machine; only ours may open a channel.
#[cfg(windows)]
#[tokio::test]
async fn another_process_opens_no_channel() {
    let server = TestServer::start(Rules::default()).await;
    let home = Home::new();
    let tunnel = open(&home, &server, echo_server().await).await;
    let Endpoint::Loopback(address) = tunnel.endpoint().clone() else {
        panic!("not a port");
    };

    let script = format!(
        "$c = New-Object Net.Sockets.TcpClient('127.0.0.1', {}); \
         $s = $c.GetStream(); $s.ReadTimeout = 60000; \
         try {{ $n = $s.Read((New-Object byte[] 1), 0, 1) }} catch {{ $n = 0 }}; \
         Write-Output \"read $n\"",
        address.port()
    );
    let output = tokio::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .await
        .unwrap();

    assert!(String::from_utf8_lossy(&output.stdout).contains("read 0"));
    assert_eq!(server.channels(), 0);
    let mut own = connect(tunnel.endpoint()).await;
    round_trip(&mut own, b"ping").await;
    assert_eq!(server.channels(), 1);
}

#[tokio::test]
async fn no_secret_appears_in_debug_or_in_errors() {
    let server = TestServer::start(Rules::default()).await;
    let mut home = Home::new();
    home.environment
        .variables
        .insert("TOKEN".to_string(), "not-to-be-printed".to_string());
    home.trust(&server, 1);
    let secret = "s3cret-that-must-not-print";
    let request = with_secret(request(&server, Login::Password, 5432), secret);

    let printed_request = format!("{request:?}");
    let error = refused(&home, request).await;

    assert!(!printed_request.contains(secret));
    assert!(!format!("{error:?} {error}").contains(secret));
    assert!(!format!("{:?}", home.environment).contains("not-to-be-printed"));
}
