//! Test support: one database container per test binary, one database per test.
//! The images come from the repo-root `.env` so versions never drift (docs/PROJECT.md Part 7).
//! `DBASED_TEST_POSTGRES_IMAGE` runs the same suites on another Postgres version.
// @NOTE: each test binary uses a different part of this shared module.
#![allow(dead_code)]
// @NOTE: clippy.toml only exempts test functions, not the helpers they call.
#![allow(clippy::unwrap_used, clippy::expect_used)]

pub mod browse;
pub mod copy;
pub mod count;
pub mod details_corpus;
pub mod details_corpus_18;
pub mod details_corpus_more;
pub mod details_server;
pub mod filtering;
pub mod footprint;
pub mod image;
pub mod mysql;
pub mod mysql_details;
pub mod names;
pub mod network;
pub mod objects;
pub mod parameters;
pub mod pooler;
pub mod portions;
pub mod proxy;
pub mod restart;
pub mod rig;
pub mod sorting;
pub mod sqlite;
pub mod subject;
pub mod transactions;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dbased_commands::TlsMode;
use dbased_core::drivers::postgres::PostgresConfig;
use dbased_core::{RowSink, RowSinkMessage, Session, StatementOutcome, UserSql};
use secrecy::SecretString;
use sqlx::{Connection, PgConnection};
use testcontainers::core::{IntoContainerPort, WaitFor};
use testcontainers::runners::AsyncRunner;
use testcontainers::{GenericImage, ImageExt};
use tokio_util::sync::CancellationToken;

pub const PASSWORD: &str = "test-password";

const ENV_FILE: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../.env"));

const IMAGE_OVERRIDE: &str = "DBASED_TEST_POSTGRES_IMAGE";

/// `POSTGRES_IMAGE` from `.env` or the override, split into repository and tag.
pub fn postgres_image() -> (String, String) {
    let declared = ENV_FILE
        .lines()
        .filter_map(|line| line.trim().strip_prefix("POSTGRES_IMAGE="))
        .next()
        .expect("POSTGRES_IMAGE is declared in .env");
    let chosen = std::env::var(IMAGE_OVERRIDE)
        .ok()
        .filter(|image| !image.is_empty());
    let image = chosen.as_deref().unwrap_or(declared);
    let (name, tag) = image.split_once(':').unwrap_or((image, "latest"));
    (name.to_owned(), tag.to_owned())
}

/// The running container. It lives on its own thread and runtime so it is
/// removed when the last test using it finishes, whatever runtime that test had.
pub struct Server {
    pub port: u16,
    shutdown: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shutdown.take();
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

static SERVER: Mutex<Weak<Server>> = Mutex::new(Weak::new());
static TLS_SERVER: Mutex<Weak<Server>> = Mutex::new(Weak::new());

/// Serves TLS with a self-signed certificate made at start, as `compose.yaml` does. Plaintext
/// clients are still accepted, which the helpers below rely on. Its own `DateStyle` and
/// `TimeZone` are unusual ones, to show that sessions take the server's settings.
const TLS_STARTUP: &str = "openssl req -new -x509 -days 1 -nodes -subj /CN=localhost \
    -keyout /tmp/server.key -out /tmp/server.crt \
    && chown postgres:postgres /tmp/server.key /tmp/server.crt && chmod 600 /tmp/server.key \
    && exec docker-entrypoint.sh postgres -c ssl=on \
    -c ssl_cert_file=/tmp/server.crt -c ssl_key_file=/tmp/server.key \
    -c datestyle='SQL, DMY' -c timezone=America/Sao_Paulo";

fn start_server(tls: bool) -> Arc<Server> {
    let (port_sender, port_receiver) = mpsc::channel();
    let (shutdown_sender, shutdown_receiver) = mpsc::channel::<()>();
    let thread = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime for the container");
        runtime.block_on(async move {
            let (name, tag) = postgres_image();
            let image = GenericImage::new(name, tag)
                .with_exposed_port(5432.tcp())
                .with_wait_for(WaitFor::message_on_stderr(
                    "database system is ready to accept connections",
                ))
                .with_env_var("POSTGRES_PASSWORD", PASSWORD);
            let command: &[&str] = if tls {
                &["bash", "-c", TLS_STARTUP]
            } else {
                &["postgres"]
            };
            let container = image
                .with_cmd(command.iter().copied())
                .start()
                .await
                .expect("container starts");
            let port = container
                .get_host_port_ipv4(5432.tcp())
                .await
                .expect("mapped port");
            port_sender.send(port).ok();
            // @NOTE: blocks until every test dropped its handle (the sender is dropped).
            shutdown_receiver.recv().ok();
            container.rm().await.ok();
        });
    });
    let port = port_receiver.recv().expect("container port");
    Arc::new(Server {
        port,
        shutdown: Some(shutdown_sender),
        thread: Some(thread),
    })
}

fn acquire_server(tls: bool) -> Arc<Server> {
    let shared = if tls { &TLS_SERVER } else { &SERVER };
    let mut slot = shared.lock().expect("server lock");
    if let Some(server) = slot.upgrade() {
        return server;
    }
    let server = start_server(tls);
    *slot = Arc::downgrade(&server);
    server
}

pub struct TestDatabase {
    pub server: Arc<Server>,
    pub name: String,
    pub tls: bool,
}

static DATABASE_COUNTER: AtomicU32 = AtomicU32::new(0);

impl TestDatabase {
    pub async fn create() -> Self {
        Self::create_on(false).await
    }

    /// A database on the server that speaks TLS; `config()` then requires it.
    pub async fn create_tls() -> Self {
        Self::create_on(true).await
    }

    async fn create_on(tls: bool) -> Self {
        let server = acquire_server(tls);
        let name = format!(
            "test_{}_{}",
            std::process::id(),
            DATABASE_COUNTER.fetch_add(1, Ordering::SeqCst)
        );
        let mut admin = connect_admin(&server).await;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE DATABASE \"{name}\"")))
            .execute(&mut admin)
            .await
            .expect("create database");
        admin.close().await.ok();
        Self { server, name, tls }
    }

    /// Plaintext on purpose on the default server, which has no TLS.
    pub fn config(&self) -> PostgresConfig {
        let mut config = PostgresConfig::new(
            "127.0.0.1",
            self.server.port,
            "postgres",
            SecretString::from(PASSWORD),
            self.name.clone(),
        );
        config.tls = self.tls_mode();
        config
    }

    pub fn tls_mode(&self) -> TlsMode {
        if self.tls {
            TlsMode::Require
        } else {
            TlsMode::Disable
        }
    }

    pub async fn admin(&self) -> PgConnection {
        connect_admin(&self.server).await
    }

    /// A plain connection to this test's database, for changes made behind the Core's back.
    pub async fn connection(&self) -> PgConnection {
        let options = sqlx::postgres::PgConnectOptions::new_without_pgpass()
            .host("127.0.0.1")
            .port(self.server.port)
            .username("postgres")
            .password(PASSWORD)
            .database(&self.name)
            .ssl_mode(sqlx::postgres::PgSslMode::Disable);
        PgConnection::connect_with(&options)
            .await
            .expect("connect to the test database")
    }
}

async fn connect_admin(server: &Server) -> PgConnection {
    let options = sqlx::postgres::PgConnectOptions::new_without_pgpass()
        .host("127.0.0.1")
        .port(server.port)
        .username("postgres")
        .password(PASSWORD)
        .database("postgres")
        .ssl_mode(sqlx::postgres::PgSslMode::Disable);
    // @NOTE: the readiness log line also appears for the init-time server, so retry.
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match PgConnection::connect_with(&options).await {
            Ok(connection) => return connection,
            Err(error) if Instant::now() > deadline => {
                panic!("postgres never became ready: {error}")
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(250)).await,
        }
    }
}

#[derive(Debug)]
pub struct Collected {
    pub columns: Vec<dbased_commands::ColumnMeta>,
    pub rows: Vec<Vec<dbased_commands::Value>>,
    pub outcome: StatementOutcome,
}

/// Runs one statement, consuming the sink concurrently like the Core's buffer would.
pub async fn run_with(
    session: &mut Box<dyn Session>,
    sql: &str,
    token: CancellationToken,
) -> Collected {
    let (sink, mut receiver) = RowSink::channel(8);
    let collecting = async {
        let mut columns = Vec::new();
        let mut rows = Vec::new();
        let mut outcome = None;
        while let Some(message) = receiver.recv().await {
            match message {
                RowSinkMessage::Columns(found) => columns = found,
                RowSinkMessage::Row(row) => rows.push(row),
                RowSinkMessage::Outcome(found) => outcome = Some(found),
                RowSinkMessage::Origins(_) => {}
                RowSinkMessage::Paused => panic!("no portion was asked for"),
            }
        }
        (columns, rows, outcome)
    };
    let executing = session.execute(UserSql::new(sql), sink, token);
    let (result, (columns, rows, streamed_outcome)) = tokio::join!(executing, collecting);
    let outcome = result.expect("execute returns an outcome");
    assert_eq!(
        streamed_outcome.as_ref(),
        Some(&outcome),
        "sink and return agree"
    );
    Collected {
        columns,
        rows,
        outcome,
    }
}

pub async fn run(session: &mut Box<dyn Session>, sql: &str) -> Collected {
    run_with(session, sql, CancellationToken::new()).await
}

/// Forwards bytes to a server until the client sends `COMMIT`: the server gets it, but its
/// answer never comes back.
pub async fn commit_swallowing_proxy(target: u16) -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("proxy port");
    let port = listener.local_addr().expect("proxy address").port();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            tokio::spawn(async move {
                let Ok(server) = tokio::net::TcpStream::connect(("127.0.0.1", target)).await else {
                    return;
                };
                let (mut from_client, mut to_client) = client.into_split();
                let (mut from_server, mut to_server) = server.into_split();
                let mut request = vec![0_u8; 65_536];
                let mut response = vec![0_u8; 65_536];
                loop {
                    tokio::select! {
                        read = from_client.read(&mut request) => {
                            let Ok(length @ 1..) = read else { return };
                            to_server.write_all(&request[..length]).await.ok();
                            if request[..length].windows(6).any(|word| word == b"COMMIT") {
                                tokio::time::sleep(Duration::from_millis(500)).await;
                                return;
                            }
                        }
                        read = from_server.read(&mut response) => {
                            let Ok(length @ 1..) = read else { return };
                            to_client.write_all(&response[..length]).await.ok();
                        }
                    }
                }
            });
        }
    });
    port
}
