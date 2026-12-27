//! The one part of 28.5 that only Windows can prove.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::process::Command;

use super::*;

const PORT_VARIABLE: &str = "DBASED_TEST_TUNNEL_PORT";
const CLOSED: &str = "another process was closed";

/// Run by the test below as a second process; alone it does nothing.
#[tokio::test]
async fn as_another_process() {
    let Ok(port) = std::env::var(PORT_VARIABLE) else {
        return;
    };
    let port: u16 = port.parse().unwrap();
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    let mut received = [0; 1];
    let read = tokio::time::timeout(Duration::from_secs(60), stream.read(&mut received))
        .await
        .expect("the connection was neither closed nor served");
    assert!(!matches!(read, Ok(1..)), "data reached another process");
    println!("{CLOSED}");
}

#[tokio::test]
async fn only_this_process_is_accepted() {
    let (listener, _directory, endpoint) =
        LocalListener::bind(5432, &HashMap::new()).await.unwrap();
    let Endpoint::Loopback(address) = endpoint else {
        panic!("not a port");
    };
    assert!(address.ip().is_loopback());

    let mut other = Command::new(std::env::current_exe().unwrap());
    other
        .args(["--exact", "ssh::socket::windows::tests::as_another_process"])
        .arg("--nocapture")
        .env(PORT_VARIABLE, address.port().to_string())
        .kill_on_drop(true);
    let output = tokio::select! {
        output = other.output() => output.unwrap(),
        accepted = listener.accept() => panic!("another process was accepted: {accepted:?}"),
    };
    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{printed}");
    // @NOTE: a filter that matched no test would succeed too.
    assert!(printed.contains(CLOSED), "{printed}");

    let mut own = TcpStream::connect(address).await.unwrap();
    let accepted = tokio::time::timeout(Duration::from_secs(60), listener.accept())
        .await
        .expect("this process was refused");
    accepted.unwrap().write_all(b"x").await.unwrap();
    let mut received = [0; 1];
    own.read_exact(&mut received).await.unwrap();
}
