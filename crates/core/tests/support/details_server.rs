//! A server of its own for the round trip, so that `pg_dump` of its image can run in it.

use std::time::{Duration, Instant};

use dbased_commands::TlsMode;
use dbased_core::drivers::postgres::{PostgresConfig, PostgresDriver};
use dbased_core::{Driver, DriverFactory};
use secrecy::SecretString;
use sqlx::{AssertSqlSafe, Connection as _, PgConnection};
use testcontainers::core::{ExecCommand, IntoContainerPort, WaitFor};
use testcontainers::runners::AsyncRunner;
use testcontainers::{ContainerAsync, GenericImage, ImageExt};

use super::{PASSWORD, postgres_image};

pub struct DumpServer {
    container: ContainerAsync<GenericImage>,
    port: u16,
}

impl DumpServer {
    pub async fn start() -> Self {
        let (name, tag) = postgres_image();
        let container = GenericImage::new(name, tag)
            .with_exposed_port(5432.tcp())
            .with_wait_for(WaitFor::message_on_stderr(
                "database system is ready to accept connections",
            ))
            .with_env_var("POSTGRES_PASSWORD", PASSWORD)
            .start()
            .await
            .expect("container starts");
        let port = container
            .get_host_port_ipv4(5432.tcp())
            .await
            .expect("mapped port");
        Self { container, port }
    }

    pub async fn remove(self) {
        self.container.rm().await.ok();
    }

    pub async fn create_database(&self, name: &str) {
        let mut admin = self.connection("postgres").await;
        sqlx::raw_sql(AssertSqlSafe(format!("CREATE DATABASE \"{name}\"")))
            .execute(&mut admin)
            .await
            .expect("create database");
        admin.close().await.ok();
    }

    pub async fn connection(&self, database: &str) -> PgConnection {
        let options = sqlx::postgres::PgConnectOptions::new_without_pgpass()
            .host("127.0.0.1")
            .port(self.port)
            .username("postgres")
            .password(PASSWORD)
            .database(database)
            .ssl_mode(sqlx::postgres::PgSslMode::Disable);
        // @NOTE: the readiness line also appears for the init-time server, so retry.
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            match PgConnection::connect_with(&options).await {
                Ok(connection) => return connection,
                Err(error) if Instant::now() > deadline => panic!("never ready: {error}"),
                Err(_) => tokio::time::sleep(Duration::from_millis(250)).await,
            }
        }
    }

    pub async fn driver(&self, database: &str, user: &str) -> Box<dyn Driver> {
        let mut config = PostgresConfig::new(
            "127.0.0.1",
            self.port,
            user,
            SecretString::from(PASSWORD),
            database,
        );
        config.tls = TlsMode::Disable;
        PostgresDriver::connect(config).await.expect("connect")
    }

    /// The schema as `pg_dump` writes it, as sorted lines: the judge of the round trip.
    pub async fn dump(&self, database: &str, selection: [&str; 2]) -> Vec<String> {
        let [flag, pattern] = selection;
        let command = ExecCommand::new([
            "pg_dump",
            "-U",
            "postgres",
            "--schema-only",
            "-d",
            database,
            flag,
            pattern,
        ]);
        let mut result = self.container.exec(command).await.expect("pg_dump runs");
        let output = result.stdout_to_vec().await.expect("pg_dump output");
        let text = String::from_utf8(output).expect("utf-8");
        let mut lines: Vec<String> = text
            .lines()
            .filter(|line| {
                !line.is_empty()
                    && !line.starts_with("--")
                    && !line.starts_with("\\restrict")
                    && !line.starts_with("\\unrestrict")
            })
            .map(str::to_owned)
            .collect();
        lines.sort();
        lines
    }
}
