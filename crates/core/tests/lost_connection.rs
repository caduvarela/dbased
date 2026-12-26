#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

//! A session that lost its connection cancels nothing: after a server restart its backend id may
//! belong to another client (docs/PROJECT.md 3.2).

mod support;

use std::time::Duration;

use dbased_core::drivers::mysql::MysqlDriver;
use dbased_core::drivers::postgres::PostgresDriver;
use dbased_core::{CoreError, DriverFactory as _, RowSink, Session, UserSql};
use support::{TestDatabase, mysql};
use tokio::io::{AsyncWriteExt as _, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

/// Forwards to the server until told to cut the client off, keeping the server's side open so
/// that a statement running there goes on.
struct Proxy {
    port: u16,
    cut: watch::Sender<u32>,
}

impl Proxy {
    async fn start(server_port: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (cut, watched) = watch::channel(0);
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                let mut cuts = watched.clone();
                cuts.mark_unchanged();
                tokio::spawn(forward(client, server_port, cuts));
            }
        });
        Self { port, cut }
    }

    /// Cuts the connections open now; later ones work.
    fn cut(&self) {
        self.cut.send_modify(|count| *count += 1);
    }
}

async fn forward(mut client: TcpStream, server_port: u16, mut cuts: watch::Receiver<u32>) {
    let mut server = TcpStream::connect(("127.0.0.1", server_port))
        .await
        .unwrap();
    tokio::select! {
        _ = copy_bidirectional(&mut client, &mut server) => return,
        _ = cuts.changed() => {}
    }
    client.shutdown().await.ok();
    drop(client);
    std::future::pending::<()>().await;
    drop(server);
}

/// Runs `sql` and cuts the connection once `running` sees it on the server.
async fn lose_while_running(
    session: &mut Box<dyn Session>,
    sql: &str,
    proxy: &Proxy,
    mut running: impl AsyncFnMut() -> bool,
) {
    let (sink, mut rows) = RowSink::channel(16);
    let drain = async move { while rows.recv().await.is_some() {} };
    let executing = session.execute(UserSql::new(sql.to_owned()), sink, CancellationToken::new());
    let cutting = async {
        while !running().await {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        proxy.cut();
    };
    let (result, (), ()) = tokio::join!(executing, drain, cutting);
    assert!(
        matches!(result, Err(CoreError::Connection(_))),
        "{result:?}"
    );
    // @NOTE: long enough for a cancel to have taken effect, had one been sent.
    tokio::time::sleep(Duration::from_secs(1)).await;
}

#[tokio::test]
async fn a_lost_mysql_connection_cancels_nothing() {
    let database = mysql::TestDatabase::create_without_tls().await;
    let proxy = Proxy::start(database.server.port).await;
    let mut config = database.config();
    config.port = proxy.port;
    let driver = MysqlDriver::connect(config).await.unwrap();
    let mut session = driver.open_session().await.unwrap();
    let id = session.session_id().0;
    let mut admin = database.admin().await;
    let mut running = async || {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM information_schema.processlist \
             WHERE id = ? AND info LIKE '%SLEEP(60)%'",
        )
        .bind(id)
        .fetch_one(&mut admin)
        .await
        .unwrap();
        count == 1
    };

    lose_while_running(&mut session, "SELECT SLEEP(60)", &proxy, &mut running).await;

    assert!(running().await, "the statement was cancelled");
}

#[tokio::test]
async fn a_lost_postgres_connection_cancels_nothing() {
    let database = TestDatabase::create().await;
    let proxy = Proxy::start(database.server.port).await;
    let mut config = database.config();
    config.port = proxy.port;
    let driver = PostgresDriver::connect(config).await.unwrap();
    let mut session = driver.open_session().await.unwrap();
    let pid = i32::try_from(session.session_id().0).unwrap();
    let mut admin = database.admin().await;
    let mut running = async || {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM pg_stat_activity \
             WHERE pid = $1 AND state = 'active' AND query LIKE '%pg_sleep(60)%'",
        )
        .bind(pid)
        .fetch_one(&mut admin)
        .await
        .unwrap();
        count == 1
    };

    lose_while_running(&mut session, "SELECT pg_sleep(60)", &proxy, &mut running).await;

    assert!(running().await, "the statement was cancelled");
}
