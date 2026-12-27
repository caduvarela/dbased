//! A port on 127.0.0.1 chosen by the system. Each client is accepted only if Windows says that
//! our own process owns it; any other is closed before a channel is opened.

use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};

use netstat2::{AddressFamilyFlags, ProtocolFlags, ProtocolSocketInfo, TcpState};
use tokio::net::{TcpListener, TcpStream};

use super::{Endpoint, TcpRow, owns_the_client_end};
use crate::ssh::error::SshError;

pub(crate) type LocalStream = TcpStream;

#[derive(Debug)]
pub(crate) struct LocalListener {
    listener: TcpListener,
    address: SocketAddr,
}

/// A port leaves nothing on disk; this only keeps the two systems alike.
#[derive(Debug)]
pub(crate) struct SocketDirectory;

impl LocalListener {
    pub(crate) async fn bind(
        _target_port: u16,
        _variables: &HashMap<String, String>,
    ) -> Result<(Self, SocketDirectory, Endpoint), SshError> {
        let socket_error = |error: io::Error| SshError::Socket(error.to_string());
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(socket_error)?;
        let address = listener.local_addr().map_err(socket_error)?;
        let endpoint = Endpoint::Loopback(address);
        Ok((Self { listener, address }, SocketDirectory, endpoint))
    }

    /// The next client of this process. Any other is closed.
    pub(crate) async fn accept(&self) -> io::Result<LocalStream> {
        loop {
            let (stream, client) = self.listener.accept().await?;
            if is_our_own(client, self.address).await {
                return Ok(stream);
            }
        }
    }
}

// @NOTE: a table that cannot be read refuses the client.
async fn is_our_own(client: SocketAddr, listener: SocketAddr) -> bool {
    let check = tokio::task::spawn_blocking(move || {
        tcp_rows()
            .is_some_and(|rows| owns_the_client_end(&rows, client, listener, std::process::id()))
    });
    check.await.unwrap_or(false)
}

fn tcp_rows() -> Option<Vec<TcpRow>> {
    let sockets = netstat2::get_sockets_info(AddressFamilyFlags::IPV4, ProtocolFlags::TCP).ok()?;
    let rows = sockets.into_iter().filter_map(|socket| {
        let ProtocolSocketInfo::Tcp(tcp) = socket.protocol_socket_info else {
            return None;
        };
        Some(TcpRow {
            local: SocketAddr::new(tcp.local_addr, tcp.local_port),
            remote: SocketAddr::new(tcp.remote_addr, tcp.remote_port),
            established: tcp.state == TcpState::Established,
            owners: socket.associated_pids,
        })
    });
    Some(rows.collect())
}

#[cfg(test)]
mod tests;
