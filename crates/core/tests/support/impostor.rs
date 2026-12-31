//! A server that is not a database: it asks for the password the way one does.

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use dbased_commands::{ErrorInfo, TlsMode};
use dbased_core::drivers::mysql::{MysqlConfig, MysqlDriver};
use dbased_core::drivers::postgres::{PostgresConfig, PostgresDriver};
use dbased_core::{DriverFactory as _, error_info};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{ServerConfig, ServerConnection};
use secrecy::SecretString;

const AUTHORITY: &str = include_str!("../fixtures/tls/authority.pem");
/// For `localhost` only, signed by `AUTHORITY`.
const CERTIFICATE: &str = include_str!("../fixtures/tls/server.pem");
pub const EXPIRED: &str = include_str!("../fixtures/tls/expired.pem");
pub const NOT_YET_VALID: &str = include_str!("../fixtures/tls/not-yet-valid.pem");
const KEY: &str = include_str!("../fixtures/tls/server.key");

pub const PASSWORD: &str = "impostor-must-not-see-this";
const PATIENCE: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy)]
pub enum Protocol {
    Postgres,
    MySql,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tls {
    Offered,
    Refused,
    /// Offered, and then the handshake never happens.
    Broken,
}

/// What the client sent besides the handshake: `plain` outside TLS, after asking for it, and
/// `secret` inside it.
#[derive(Debug, Default)]
pub struct Heard {
    plain: Vec<u8>,
    secret: Vec<u8>,
}

impl Heard {
    pub fn holds(&self, text: &str) -> bool {
        [&self.plain, &self.secret].iter().any(|bytes| {
            bytes
                .windows(text.len())
                .any(|part| part == text.as_bytes())
        })
    }

    pub fn holds_in_clear(&self, text: &str) -> bool {
        self.plain
            .windows(text.len())
            .any(|part| part == text.as_bytes())
    }

    pub fn is_nothing(&self) -> bool {
        self.plain.is_empty() && self.secret.is_empty()
    }
}

pub struct Impostor {
    pub port: u16,
    server: JoinHandle<Heard>,
    listener: TcpListener,
}

impl Impostor {
    /// Serves one client with a good certificate for `localhost`.
    pub fn start(protocol: Protocol, tls: Tls) -> Self {
        Self::serve(protocol, tls, CERTIFICATE)
    }

    /// The same with another certificate of the fixtures.
    pub fn showing(protocol: Protocol, certificate: &'static str) -> Self {
        Self::serve(protocol, Tls::Offered, certificate)
    }

    fn serve(protocol: Protocol, tls: Tls, certificate: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("the address").port();
        let second = listener.try_clone().expect("the listener");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("a client");
            stream.set_read_timeout(Some(PATIENCE)).ok();
            let mut heard = Heard::default();
            // @NOTE: a client that gives up ends the conversation with an error.
            let _ = match protocol {
                Protocol::Postgres => serve_postgres(&mut stream, tls, certificate, &mut heard),
                Protocol::MySql => serve_mysql(&mut stream, tls, certificate, &mut heard),
            };
            heard
        });
        Self {
            port,
            server,
            listener: second,
        }
    }

    /// Whether anyone else has come, once the first client is served.
    pub fn was_approached_again(&self) -> bool {
        while !self.server.is_finished() {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.listener.set_nonblocking(true).expect("non-blocking");
        self.listener.accept().is_ok()
    }

    pub fn heard(self) -> Heard {
        self.server.join().expect("the impostor ends")
    }
}

fn serve_postgres(
    stream: &mut TcpStream,
    tls: Tls,
    certificate: &str,
    heard: &mut Heard,
) -> io::Result<()> {
    let mut request = [0_u8; 8];
    stream.read_exact(&mut request)?;
    if tls == Tls::Refused {
        stream.write_all(b"N")?;
        stream.read_to_end(&mut heard.plain)?;
        return Ok(());
    }
    stream.write_all(b"S")?;
    if tls == Tls::Broken {
        return hang_up(stream);
    }
    let mut session = handshake(stream, certificate)?;
    let mut channel = rustls::Stream::new(&mut session, stream);
    read_postgres_message(&mut channel, 0, &mut heard.secret)?;
    // AuthenticationCleartextPassword.
    channel.write_all(&[b'R', 0, 0, 0, 8, 0, 0, 0, 3])?;
    channel.flush()?;
    read_postgres_message(&mut channel, 1, &mut heard.secret)
}

/// Reads the start of the handshake and closes, as a server whose TLS fails does.
fn hang_up(stream: &mut TcpStream) -> io::Result<()> {
    let mut hello = [0_u8; 5];
    stream.read_exact(&mut hello)?;
    stream.shutdown(std::net::Shutdown::Both)
}

/// A length, which counts itself, after `tag_bytes` of tag.
fn read_postgres_message(
    stream: &mut impl Read,
    tag_bytes: usize,
    into: &mut Vec<u8>,
) -> io::Result<()> {
    let mut head = vec![0_u8; tag_bytes + 4];
    stream.read_exact(&mut head)?;
    let mut length = [0_u8; 4];
    length.copy_from_slice(&head[tag_bytes..]);
    let length = u32::from_be_bytes(length) as usize;
    let mut body = vec![0_u8; length.saturating_sub(4)];
    stream.read_exact(&mut body)?;
    into.extend_from_slice(&body);
    Ok(())
}

const CAPABILITY_SSL: u32 = 0x800;
/// Long password, database, protocol 4.1, transactions, secure connection, plugin
/// authentication with a length, and no EOF packets.
const CAPABILITIES: u32 = 0x1 | 0x8 | 0x200 | 0x2000 | 0x8000 | 0x8_0000 | 0x20_0000 | 0x100_0000;

fn serve_mysql(
    stream: &mut TcpStream,
    tls: Tls,
    certificate: &str,
    heard: &mut Heard,
) -> io::Result<()> {
    let ssl = if tls == Tls::Refused {
        0
    } else {
        CAPABILITY_SSL
    };
    stream.write_all(&mysql_packet(0, &mysql_greeting(CAPABILITIES | ssl)))?;
    if tls == Tls::Refused {
        stream.read_to_end(&mut heard.plain)?;
        return Ok(());
    }
    read_mysql_packet(stream, &mut Vec::new())?;
    if tls == Tls::Broken {
        return hang_up(stream);
    }
    let mut session = handshake(stream, certificate)?;
    let mut channel = rustls::Stream::new(&mut session, stream);
    let sequence = read_mysql_packet(&mut channel, &mut heard.secret)?;
    // `caching_sha2_password`: send the password itself, the channel being encrypted.
    channel.write_all(&mysql_packet(sequence.wrapping_add(1), &[1, 4]))?;
    channel.flush()?;
    read_mysql_packet(&mut channel, &mut heard.secret)?;
    Ok(())
}

fn mysql_greeting(capabilities: u32) -> Vec<u8> {
    let [low, second, third, high] = capabilities.to_le_bytes();
    let mut greeting = vec![10];
    greeting.extend_from_slice(b"8.4.0\0");
    greeting.extend_from_slice(&1_u32.to_le_bytes());
    greeting.extend_from_slice(b"abcdefgh\0");
    greeting.extend_from_slice(&[low, second, 45, 2, 0, third, high, 21]);
    greeting.extend_from_slice(&[0; 10]);
    greeting.extend_from_slice(b"ijklmnopqrst\0");
    greeting.extend_from_slice(b"caching_sha2_password\0");
    greeting
}

fn mysql_packet(sequence: u8, body: &[u8]) -> Vec<u8> {
    let [first, second, third, _] = (body.len() as u32).to_le_bytes();
    let mut packet = vec![first, second, third, sequence];
    packet.extend_from_slice(body);
    packet
}

fn read_mysql_packet(stream: &mut impl Read, into: &mut Vec<u8>) -> io::Result<u8> {
    let mut head = [0_u8; 4];
    stream.read_exact(&mut head)?;
    let length = u32::from_le_bytes([head[0], head[1], head[2], 0]) as usize;
    let mut body = vec![0_u8; length];
    stream.read_exact(&mut body)?;
    into.extend_from_slice(&body);
    Ok(head[3])
}

fn handshake(stream: &mut TcpStream, certificate: &str) -> io::Result<ServerConnection> {
    // @NOTE: deprecated for lacking post-quantum key exchange, which no test needs.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let certificate = CertificateDer::from_pem_slice(certificate.as_bytes()).expect("fixture");
    let key = PrivateKeyDer::from_pem_slice(KEY.as_bytes()).expect("fixture");
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key)
        .map_err(io::Error::other)?;
    let mut session = ServerConnection::new(Arc::new(config)).map_err(io::Error::other)?;
    while session.is_handshaking() {
        session.complete_io(stream)?;
    }
    Ok(session)
}

pub struct AuthorityFile {
    directory: tempfile::TempDir,
}

impl AuthorityFile {
    pub fn path(&self) -> std::path::PathBuf {
        self.directory.path().join("authority.pem")
    }
}

pub fn authority_file() -> AuthorityFile {
    let directory = tempfile::tempdir().expect("a directory");
    std::fs::write(directory.path().join("authority.pem"), AUTHORITY).expect("written");
    AuthorityFile { directory }
}

/// Connects a driver and says why it could not. The impostor is no database, so it never can.
pub async fn attempt(
    protocol: Protocol,
    port: u16,
    host: &str,
    tls: TlsMode,
    ca_file: Option<impl AsRef<Path>>,
) -> Option<ErrorInfo> {
    let ca_file = ca_file.map(|file| file.as_ref().to_path_buf());
    let password = SecretString::from(PASSWORD);
    let outcome = match protocol {
        Protocol::Postgres => {
            let mut config = PostgresConfig::new(host, port, "ana", password, "shop");
            config.tls = tls;
            config.ca_file = ca_file;
            PostgresDriver::connect(config).await
        }
        Protocol::MySql => {
            let mut config = MysqlConfig::new(host, port, "ana", password, "shop");
            config.tls = tls;
            config.ca_file = ca_file;
            MysqlDriver::connect(config).await
        }
    };
    outcome.err().map(|error| error_info(&error))
}
