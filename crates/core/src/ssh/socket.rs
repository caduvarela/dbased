//! The local end of a tunnel, which only our own process may use (docs/PROJECT.md 28.5): sqlx
//! needs a socket, and whoever reaches it reaches the database's login.

use std::net::SocketAddr;
use std::path::PathBuf;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub use unix::remove_stale_sockets;
#[cfg(unix)]
pub(crate) use unix::{LocalListener, LocalStream, SocketDirectory};
#[cfg(windows)]
pub(crate) use windows::{LocalListener, LocalStream, SocketDirectory};

/// Where the database driver connects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    /// Linux and macOS. The socket is named `.s.PGSQL.<target port>`, so that Postgres takes
    /// the directory and that port, and MySQL the path.
    Unix { directory: PathBuf, socket: PathBuf },
    /// Windows, where sqlx has no Unix sockets.
    Loopback(SocketAddr),
}

/// Nothing is left behind on Windows: a port ends with its process.
#[cfg(windows)]
pub async fn remove_stale_sockets(_variables: &std::collections::HashMap<String, String>) {}

/// One row of the system's table of TCP connections.
#[cfg(any(windows, test))]
#[derive(Debug, Clone)]
pub(crate) struct TcpRow {
    local: SocketAddr,
    remote: SocketAddr,
    established: bool,
    owners: Vec<u32>,
}

/// Whether the table says that `process` owns the client's end of the connection from `client`
/// to `listener`. No row, or any other owner, means no.
#[cfg(any(windows, test))]
fn owns_the_client_end(
    rows: &[TcpRow],
    client: SocketAddr,
    listener: SocketAddr,
    process: u32,
) -> bool {
    let mut owners = rows
        .iter()
        .filter(|row| row.established && row.local == client && row.remote == listener)
        .flat_map(|row| row.owners.iter())
        .peekable();
    owners.peek().is_some() && owners.all(|&owner| owner == process)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn address(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    fn row(local: u16, remote: u16, owners: &[u32]) -> TcpRow {
        TcpRow {
            local: address(local),
            remote: address(remote),
            established: true,
            owners: owners.to_vec(),
        }
    }

    #[test]
    fn only_a_client_end_owned_by_this_process_passes() {
        let ours = 10;
        let check = |rows: &[TcpRow]| owns_the_client_end(rows, address(5000), address(1), ours);

        assert!(check(&[row(5000, 1, &[ours]), row(1, 5000, &[ours])]));
        assert!(!check(&[row(5000, 1, &[11]), row(1, 5000, &[ours])]));
        // @NOTE: our own accepted end says nothing about who connected.
        assert!(!check(&[row(1, 5000, &[ours])]));
        assert!(!check(&[row(5000, 2, &[ours])]));
        assert!(!check(&[row(5000, 1, &[])]));
        assert!(!check(&[row(5000, 1, &[ours, 11])]));
        let mut closed = row(5000, 1, &[ours]);
        closed.established = false;
        assert!(!check(&[closed]));
    }
}
