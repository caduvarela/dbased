//! What a server says DBased holds on it (docs/PROJECT.md Part 31).

use std::time::{Duration, Instant};

use sqlx::{AssertSqlSafe, Connection as _, MySqlConnection, PgConnection};

use super::subject::Kind;
use super::{PASSWORD, TestDatabase, mysql};

/// MySQL answers `innodb_trx` from a copy that it does not renew within 100 ms of being read.
const LOOK_AGAIN: Duration = Duration::from_millis(250);

/// Of the connections to one test database, but for the one that asks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Footprint {
    pub connections: i64,
    /// Running or sending a statement.
    pub active: i64,
    /// With a transaction open, the one of a running statement included.
    pub transactions: i64,
    /// Rows a cleanup has to keep: `backend_xmin` on Postgres, a read view on MySQL.
    pub snapshots: i64,
    /// Locks on the tables of the test.
    pub table_locks: i64,
}

impl Footprint {
    /// Connections that hold nothing but themselves.
    pub fn idle(connections: i64) -> Self {
        Self {
            connections,
            ..Self::default()
        }
    }

    pub fn holds_nothing(self) -> bool {
        self == Self::idle(self.connections)
    }
}

pub enum Watcher {
    Postgres(PgConnection, String),
    MySql(MySqlConnection, String),
}

impl Watcher {
    pub async fn postgres(database: &TestDatabase) -> Self {
        Self::Postgres(database.connection().await, database.name.clone())
    }

    pub async fn mysql(database: &mysql::TestDatabase) -> Self {
        Self::MySql(database.connection().await, database.name.clone())
    }

    /// On a server of its own; an empty name is the server's own database.
    pub async fn at(kind: Kind, port: u16, database: &str) -> Self {
        match kind {
            Kind::Postgres => {
                let database = if database.is_empty() {
                    "postgres"
                } else {
                    database
                };
                let options = sqlx::postgres::PgConnectOptions::new_without_pgpass()
                    .host("127.0.0.1")
                    .port(port)
                    .username("postgres")
                    .password(PASSWORD)
                    .database(database)
                    .ssl_mode(sqlx::postgres::PgSslMode::Disable);
                let connection = keep_trying(|| PgConnection::connect_with(&options)).await;
                Self::Postgres(connection, database.to_owned())
            }
            Kind::MySql => {
                let mut options = sqlx::mysql::MySqlConnectOptions::new()
                    .host("127.0.0.1")
                    .port(port)
                    .username("root")
                    .password(mysql::PASSWORD)
                    .ssl_mode(sqlx::mysql::MySqlSslMode::Required);
                if !database.is_empty() {
                    options = options.database(database);
                }
                let connection = keep_trying(|| MySqlConnection::connect_with(&options)).await;
                Self::MySql(connection, database.to_owned())
            }
        }
    }

    /// Runs a statement of somebody else on the test database.
    pub async fn admin(&mut self, sql: &str) -> Result<(), sqlx::Error> {
        match self {
            Self::Postgres(admin, _) => sqlx::raw_sql(AssertSqlSafe(sql.to_owned()))
                .execute(admin)
                .await
                .map(|_| ()),
            Self::MySql(admin, _) => sqlx::raw_sql(AssertSqlSafe(sql.to_owned()))
                .execute(admin)
                .await
                .map(|_| ()),
        }
    }

    pub async fn count(&mut self, sql: &str) -> i64 {
        let sql = AssertSqlSafe(sql.to_owned());
        match self {
            Self::Postgres(admin, _) => sqlx::query_scalar(sql).fetch_one(admin).await.unwrap(),
            Self::MySql(admin, _) => sqlx::query_scalar(sql).fetch_one(admin).await.unwrap(),
        }
    }

    /// Ends every connection to the test database but this one, as an administrator would.
    pub async fn kill_all(&mut self) {
        match self {
            Self::Postgres(admin, database) => {
                sqlx::query(
                    "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
                     WHERE datname = $1 AND pid <> pg_backend_pid()",
                )
                .bind(database.as_str())
                .execute(admin)
                .await
                .unwrap();
            }
            Self::MySql(admin, database) => {
                let ids: Vec<u64> = sqlx::query_scalar(
                    "SELECT id FROM information_schema.processlist \
                     WHERE db = ? AND id <> CONNECTION_ID()",
                )
                .bind(database.as_str())
                .fetch_all(&mut *admin)
                .await
                .unwrap();
                for id in ids {
                    let kill = AssertSqlSafe(format!("KILL {id}"));
                    sqlx::raw_sql(kill).execute(&mut *admin).await.ok();
                }
            }
        }
    }

    pub async fn look(&mut self) -> Footprint {
        let (connections, active, transactions, snapshots, table_locks) = match self {
            Self::Postgres(admin, database) => sqlx::query_as(
                "SELECT count(*), \
                 count(*) FILTER (WHERE state = 'active'), \
                 count(*) FILTER (WHERE xact_start IS NOT NULL), \
                 count(*) FILTER (WHERE backend_xmin IS NOT NULL), \
                 (SELECT count(*) FROM pg_locks l JOIN pg_database d ON d.oid = l.database \
                  WHERE d.datname = $1 AND l.locktype = 'relation' AND l.relation >= 16384 AND l.pid <> pg_backend_pid()) \
                 FROM pg_stat_activity WHERE datname = $1 AND backend_type = 'client backend' \
                 AND pid <> pg_backend_pid()",
            )
            .bind(database.as_str())
            .fetch_one(admin)
            .await
            .unwrap(),
            Self::MySql(admin, database) => sqlx::query_as(
                "SELECT COUNT(*), \
                 CAST(COALESCE(SUM(p.command NOT IN ('Sleep')), 0) AS SIGNED), \
                 CAST(COALESCE(SUM(t.trx_id IS NOT NULL), 0) AS SIGNED), \
                 CAST(COALESCE(SUM(t.trx_id IS NOT NULL \
                      AND t.trx_isolation_level = 'REPEATABLE READ'), 0) AS SIGNED), \
                 (SELECT COUNT(*) FROM performance_schema.metadata_locks \
                  WHERE object_schema = ? AND object_type = 'TABLE') \
                 FROM information_schema.processlist p \
                 LEFT JOIN information_schema.innodb_trx t ON t.trx_mysql_thread_id = p.id \
                 WHERE p.db = ? AND p.id <> CONNECTION_ID()",
            )
            .bind(database.as_str())
            .bind(database.as_str())
            .fetch_one(admin)
            .await
            .unwrap(),
        };
        Footprint {
            connections,
            active,
            transactions,
            snapshots,
            table_locks,
        }
    }

    /// Looks until `wanted` holds, since a server ends a session a moment after its client.
    pub async fn until(
        &mut self,
        limit: Duration,
        wanted: impl Fn(Footprint) -> bool,
    ) -> Footprint {
        let deadline = Instant::now() + limit;
        loop {
            let found = self.look().await;
            if wanted(found) {
                return found;
            }
            assert!(Instant::now() < deadline, "still {found:?}");
            tokio::time::sleep(LOOK_AGAIN).await;
        }
    }
}

/// A server says it is ready a moment before it takes connections.
async fn keep_trying<C, F>(connect: impl Fn() -> F) -> C
where
    F: Future<Output = Result<C, sqlx::Error>>,
{
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        match connect().await {
            Ok(connection) => return connection,
            Err(error) => assert!(Instant::now() < deadline, "never ready: {error}"),
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}
