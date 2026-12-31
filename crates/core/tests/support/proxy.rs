//! A Postgres proxy that keeps the text of every statement the client sends, so a test can
//! count round trips. Plaintext only: connect with TLS disabled.

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

const SSL_REQUEST: [u8; 4] = [4, 210, 22, 47];

#[derive(Clone, Default)]
pub struct Sent(Arc<Mutex<Vec<String>>>);

impl Sent {
    /// What was sent since the last call, in order.
    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }

    /// How many of the statements sent since the last `take` contain `part`.
    pub fn count(&self, part: &str) -> usize {
        let sent = self.take();
        sent.iter().filter(|sql| sql.contains(part)).count()
    }

    fn push(&self, body: &[u8], skipped: usize) {
        let text = body.split(|byte| *byte == 0).nth(skipped);
        let text = String::from_utf8_lossy(text.unwrap_or_default()).into_owned();
        self.0.lock().unwrap().push(text);
    }
}

/// Listens on a free port and forwards to `port`. Returns the proxy's port.
pub async fn postgres(port: u16) -> (u16, Sent) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let own = listener.local_addr().unwrap().port();
    let sent = Sent::default();
    let kept = sent.clone();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            tokio::spawn(forward(client, port, kept.clone()));
        }
    });
    (own, sent)
}

async fn forward(client: TcpStream, port: u16, sent: Sent) -> std::io::Result<()> {
    let server = TcpStream::connect(("127.0.0.1", port)).await?;
    let (mut from_client, mut to_client) = client.into_split();
    let (mut from_server, mut to_server) = server.into_split();
    tokio::spawn(async move { tokio::io::copy(&mut from_server, &mut to_client).await });

    // The messages before the session has started carry no type byte.
    loop {
        let body = read_body(&mut from_client, &mut to_server, None).await?;
        if body != SSL_REQUEST {
            break;
        }
    }
    loop {
        let mut kind = [0];
        from_client.read_exact(&mut kind).await?;
        let body = read_body(&mut from_client, &mut to_server, Some(kind[0])).await?;
        match kind[0] {
            b'Q' => sent.push(&body, 0),
            // A `Parse` names its statement before the text.
            b'P' => sent.push(&body, 1),
            _ => {}
        }
    }
}

async fn read_body(
    from: &mut (impl tokio::io::AsyncRead + Unpin),
    to: &mut (impl tokio::io::AsyncWrite + Unpin),
    kind: Option<u8>,
) -> std::io::Result<Vec<u8>> {
    let length = from.read_u32().await?;
    let mut body = vec![0; length as usize - 4];
    from.read_exact(&mut body).await?;
    let mut message: Vec<u8> = kind.into_iter().collect();
    message.extend_from_slice(&length.to_be_bytes());
    message.extend_from_slice(&body);
    to.write_all(&message).await?;
    Ok(body)
}
