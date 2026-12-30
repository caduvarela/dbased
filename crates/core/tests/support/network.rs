//! A way to a server that can be cut, silenced, or led to another port.

use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};

use tokio::io::{AsyncWriteExt as _, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Loss {
    /// The client sees its connection closed.
    Closed,
    /// Nothing goes through any more, and nobody is told.
    Silent,
}

pub struct Network {
    pub port: u16,
    target: Arc<AtomicU16>,
    loss: watch::Sender<Loss>,
}

impl Network {
    pub async fn to(server_port: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let target = Arc::new(AtomicU16::new(server_port));
        let (loss, watched) = watch::channel(Loss::Closed);
        let aim = target.clone();
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                let mut losses = watched.clone();
                losses.mark_unchanged();
                tokio::spawn(forward(client, aim.load(Ordering::SeqCst), losses));
            }
        });
        Self { port, target, loss }
    }

    /// Cuts the connections open now; later ones work.
    pub fn cut(&self) {
        self.loss.send_replace(Loss::Closed);
    }

    /// The connections open now go silent; later ones work.
    pub fn silence(&self) {
        self.loss.send_replace(Loss::Silent);
    }

    pub fn lead_to(&self, server_port: u16) {
        self.target.store(server_port, Ordering::SeqCst);
    }
}

async fn forward(mut client: TcpStream, port: u16, mut losses: watch::Receiver<Loss>) {
    let Ok(mut server) = TcpStream::connect(("127.0.0.1", port)).await else {
        return;
    };
    tokio::select! {
        _ = copy_bidirectional(&mut client, &mut server) => return,
        _ = losses.changed() => {}
    }
    if *losses.borrow() == Loss::Closed {
        client.shutdown().await.ok();
        return;
    }
    std::future::pending::<()>().await;
}
