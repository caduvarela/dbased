//! One server of each kind with a certificate for every case of docs/PROJECT.md 28.1, made by
//! `openssl` when the container starts. A test picks the one its server shows.

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use sqlx::{Connection as _, MySqlConnection, PgConnection};
use testcontainers::core::{ExecCommand, IntoContainerPort, WaitFor};
use testcontainers::runners::AsyncRunner;
use testcontainers::{GenericImage, ImageExt};
use tokio::sync::{Mutex, MutexGuard};

pub const PASSWORD: &str = "test-password";
const ENV_FILE: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../.env"));
const DIRECTORY: &str = "/tmp/certificates";

/// Certificates for `127.0.0.1` unless the name says otherwise. All share `server.key`.
const GENERATE: &str = r#"
set -e
mkdir -p /tmp/certificates && cd /tmp/certificates
openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=test authority" \
  -keyout authority.key -out authority.crt
openssl req -newkey rsa:2048 -nodes -subj /CN=localhost -keyout server.key -out server.csr
sign() {
  name=$1; names=$2; shift 2
  { echo basicConstraints=CA:FALSE; [ -z "$names" ] || echo "subjectAltName=$names"; } > "$name.ext"
  openssl x509 -req -in server.csr -CA authority.crt -CAkey authority.key -CAcreateserial \
    -extfile "$name.ext" -out "$name.crt" "$@"
}
sign good IP:127.0.0.1 -days 30
sign wrong-name DNS:db.internal,DNS:other.internal -days 30
sign no-name "" -days 30
sign expired IP:127.0.0.1 -not_before 20200101000000Z -not_after 20210101000000Z
sign not-yet-valid IP:127.0.0.1 -not_before 21000101000000Z -not_after 21010101000000Z
openssl req -x509 -key server.key -days 30 -subj /CN=localhost \
  -addext "subjectAltName=IP:127.0.0.1" -out self-signed.crt
chmod 644 ./*.crt && chmod 600 server.key
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Database {
    Postgres,
    MySql,
}

pub const DATABASES: [Database; 2] = [Database::Postgres, Database::MySql];

impl Database {
    fn image(self) -> (String, String) {
        let key = match self {
            Self::Postgres => "POSTGRES_IMAGE=",
            Self::MySql => "MYSQL_IMAGE=",
        };
        let image = ENV_FILE
            .lines()
            .find_map(|line| line.trim().strip_prefix(key))
            .expect("the image is declared in .env");
        let (name, tag) = image.split_once(':').unwrap_or((image, "latest"));
        (name.to_owned(), tag.to_owned())
    }

    fn port(self) -> u16 {
        match self {
            Self::Postgres => 5432,
            Self::MySql => 3306,
        }
    }

    /// The script that makes the certificates and then starts the server as the image does.
    fn startup(self) -> String {
        let start = match self {
            // @NOTE: TLS is set afterwards: an option given here would win over `ALTER SYSTEM`.
            Self::Postgres => {
                "chown postgres:postgres . server.key
                 exec docker-entrypoint.sh postgres"
            }
            Self::MySql => {
                "chown mysql:mysql . server.key
                 exec docker-entrypoint.sh mysqld"
            }
        };
        format!("{GENERATE}\n{start}\n")
    }

    fn ready(self) -> WaitFor {
        WaitFor::message_on_stderr(match self {
            Self::Postgres => "database system is ready to accept connections",
            Self::MySql => "port: 3306  MySQL Community",
        })
    }
}

pub struct Server {
    pub database: Database,
    pub port: u16,
    authority: Vec<u8>,
    self_signed: Vec<u8>,
    directory: tempfile::TempDir,
    // @NOTE: held while a test relies on the certificate it chose.
    shown: Mutex<()>,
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

struct Started {
    port: u16,
    authority: Vec<u8>,
    self_signed: Vec<u8>,
}

fn start(database: Database) -> Server {
    let (started_sender, started) = mpsc::channel();
    let (shutdown_sender, shutdown) = mpsc::channel::<()>();
    let thread = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime for the container");
        runtime.block_on(async move {
            let (name, tag) = database.image();
            let image = GenericImage::new(name, tag)
                .with_exposed_port(database.port().tcp())
                .with_wait_for(database.ready())
                .with_entrypoint("bash");
            let environment = match database {
                Database::Postgres => "POSTGRES_PASSWORD",
                Database::MySql => "MYSQL_ROOT_PASSWORD",
            };
            let container = image
                .with_env_var(environment, PASSWORD)
                .with_cmd(["-c".to_owned(), database.startup()])
                .start()
                .await
                .expect("container starts");
            let port = container
                .get_host_port_ipv4(database.port().tcp())
                .await
                .expect("mapped port");
            let mut files = Vec::new();
            for name in ["authority.crt", "self-signed.crt"] {
                let command = ExecCommand::new(["cat".to_owned(), format!("{DIRECTORY}/{name}")]);
                let mut output = container.exec(command).await.expect("cat runs");
                files.push(output.stdout_to_vec().await.expect("the certificate"));
            }
            let self_signed = files.pop().unwrap_or_default();
            let authority = files.pop().unwrap_or_default();
            let started = Started {
                port,
                authority,
                self_signed,
            };
            started_sender.send(started).ok();
            // @NOTE: blocks until every test dropped its handle (the sender is dropped).
            shutdown.recv().ok();
            container.rm().await.ok();
        });
    });
    let started = started.recv().expect("the container started");
    Server {
        database,
        port: started.port,
        authority: started.authority,
        self_signed: started.self_signed,
        directory: tempfile::tempdir().expect("a directory"),
        shown: Mutex::new(()),
        shutdown: Some(shutdown_sender),
        thread: Some(thread),
    }
}

static POSTGRES: std::sync::Mutex<Weak<Server>> = std::sync::Mutex::new(Weak::new());
static MYSQL: std::sync::Mutex<Weak<Server>> = std::sync::Mutex::new(Weak::new());

/// The shared server of this kind.
pub fn server(database: Database) -> Arc<Server> {
    let slot = match database {
        Database::Postgres => &POSTGRES,
        Database::MySql => &MYSQL,
    };
    let mut slot = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(server) = slot.upgrade() {
        return server;
    }
    let server = Arc::new(start(database));
    *slot = Arc::downgrade(&server);
    server
}

impl Server {
    pub fn authority_file(&self) -> PathBuf {
        self.written("authority.crt", &self.authority)
    }

    pub fn self_signed_file(&self) -> PathBuf {
        self.written("self-signed.crt", &self.self_signed)
    }

    fn written(&self, name: &str, content: &[u8]) -> PathBuf {
        let path = self.directory.path().join(name);
        std::fs::write(&path, content).expect("the certificate is written");
        path
    }

    /// Makes the server show `<name>.crt`, until the guard is dropped.
    pub async fn show(&self, name: &str) -> MutexGuard<'_, ()> {
        let guard = self.shown.lock().await;
        match self.database {
            Database::Postgres => self.show_postgres(name).await,
            Database::MySql => self.show_mysql(name).await,
        }
        guard
    }

    async fn show_postgres(&self, name: &str) {
        let options = sqlx::postgres::PgConnectOptions::new_without_pgpass()
            .host("127.0.0.1")
            .port(self.port)
            .username("postgres")
            .password(PASSWORD)
            .database("postgres")
            .ssl_mode(sqlx::postgres::PgSslMode::Disable);
        let mut admin: PgConnection = patiently(|| PgConnection::connect_with(&options)).await;
        let file = format!("{DIRECTORY}/{name}.crt");
        let changes = [
            format!("ALTER SYSTEM SET ssl_cert_file = '{file}'"),
            format!("ALTER SYSTEM SET ssl_key_file = '{DIRECTORY}/server.key'"),
            "ALTER SYSTEM SET ssl = on".to_owned(),
        ];
        for change in changes {
            sqlx::raw_sql(sqlx::AssertSqlSafe(change))
                .execute(&mut admin)
                .await
                .expect("the setting is written");
        }
        sqlx::raw_sql("SELECT pg_reload_conf()")
            .execute(&mut admin)
            .await
            .expect("the server reloads");
        admin.close().await.ok();
        // @NOTE: a new session sees the value once the server has taken the reload.
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let mut fresh = patiently(|| PgConnection::connect_with(&options)).await;
            let shown: String = sqlx::query_scalar("SHOW ssl_cert_file")
                .fetch_one(&mut fresh)
                .await
                .expect("the setting is read");
            fresh.close().await.ok();
            if shown == file {
                return;
            }
            assert!(Instant::now() < deadline, "the certificate never changed");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn show_mysql(&self, name: &str) {
        let options = sqlx::mysql::MySqlConnectOptions::new()
            .host("127.0.0.1")
            .port(self.port)
            .username("root")
            .password(PASSWORD)
            .ssl_mode(sqlx::mysql::MySqlSslMode::Required);
        let mut admin: MySqlConnection =
            patiently(|| MySqlConnection::connect_with(&options)).await;
        // @NOTE: a self-signed certificate is its own authority.
        let authority = if name == "self-signed" {
            name
        } else {
            "authority"
        };
        let statements = [
            format!("SET GLOBAL ssl_ca = '{DIRECTORY}/{authority}.crt'"),
            format!("SET GLOBAL ssl_cert = '{DIRECTORY}/{name}.crt'"),
            format!("SET GLOBAL ssl_key = '{DIRECTORY}/server.key'"),
            "ALTER INSTANCE RELOAD TLS".to_owned(),
        ];
        for statement in statements {
            sqlx::raw_sql(sqlx::AssertSqlSafe(statement))
                .execute(&mut admin)
                .await
                .expect("the certificate is changed");
        }
        admin.close().await.ok();
    }
}

// @NOTE: the readiness log line also appears for the init-time server, so retry.
async fn patiently<T, F>(mut connect: impl FnMut() -> F) -> T
where
    F: Future<Output = Result<T, sqlx::Error>>,
{
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        match connect().await {
            Ok(connection) => return connection,
            Err(error) if Instant::now() > deadline => panic!("never ready: {error}"),
            Err(_) => tokio::time::sleep(Duration::from_millis(250)).await,
        }
    }
}
