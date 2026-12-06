//! SQLite driver (docs/PROJECT.md Part 12).

mod browse;
mod config;
mod create;
mod dialect;
mod errors;
mod interrupt;
mod metadata;
mod session;
mod sql;
mod transaction;
mod values;

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use sqlx::{Connection as _, SqliteConnection};

use self::errors::{map_sqlx_error, open_error};
use self::session::SqliteSession;
use super::session_support::SessionSettings;
use crate::browse::{ApplyReport, BrowsePage, EditDialect, EditPlan, PageCursor, TableShape};
use crate::{
    Column, CoreError, Driver, DriverFactory, PageRequest, Routine, Schema, Session, SessionId,
    SessionLimits, TableRef, ViewRef,
};

pub use self::config::SqliteConfig;
pub(crate) use self::create::create_database_file;

pub struct SqliteDriver {
    options: SqliteConnectOptions,
    pool: SqlitePool,
    settings: SessionSettings,
    read_only: bool,
    /// There is no backend id in-process, so sessions are numbered.
    next_session: AtomicU64,
}

#[async_trait]
impl DriverFactory for SqliteDriver {
    type Config = SqliteConfig;

    async fn connect(config: SqliteConfig) -> Result<Box<dyn Driver>, CoreError> {
        let options = config.connect_options();
        validate_file(&options)
            .await
            .map_err(|error| open_error(&config.path, error))?;
        let pool = SqlitePoolOptions::new()
            .max_connections(config.pool_max_connections)
            .acquire_timeout(Duration::from_secs(10))
            .connect_lazy_with(options.clone());
        Ok(Box::new(Self {
            options,
            pool,
            settings: SessionSettings {
                limits: config.limits,
                drain_timeout: config.drain_timeout,
                health_check_timeout: config.health_check_timeout,
            },
            read_only: config.read_only,
            next_session: AtomicU64::new(1),
        }))
    }
}

// @NOTE: SQLite opens lazily, so a file that is not a database only fails at the first read.
async fn validate_file(options: &SqliteConnectOptions) -> Result<(), sqlx::Error> {
    let mut connection = SqliteConnection::connect_with(options).await?;
    let read = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM sqlite_schema")
        .fetch_one(&mut connection)
        .await;
    connection.close().await.ok();
    read.map(drop)
}

impl SqliteDriver {
    async fn open_with(&self, settings: SessionSettings) -> Result<Box<dyn Session>, CoreError> {
        // @NOTE: sessions are opened outside the pool so session state never leaks into pooled
        // work. Without a cache, the header prepare would not keep every user statement.
        let options = self.options.clone().statement_cache_capacity(0);
        let connection = SqliteConnection::connect_with(&options)
            .await
            .map_err(map_sqlx_error)?;
        let session_id = SessionId(self.next_session.fetch_add(1, Ordering::Relaxed));
        let session = SqliteSession::open(session_id, connection, settings).await?;
        // @TODO: idle timeout and automatic reconnect for sessions (docs/PROJECT.md 2.2).
        Ok(Box::new(session))
    }
}

#[async_trait]
impl Driver for SqliteDriver {
    async fn open_session(&self) -> Result<Box<dyn Session>, CoreError> {
        self.open_with(self.settings.clone()).await
    }

    async fn open_export_session(&self) -> Result<Box<dyn Session>, CoreError> {
        self.open_with(self.settings.unlimited()).await
    }

    async fn list_schemas(&self) -> Result<Vec<Schema>, CoreError> {
        metadata::list_schemas(&self.pool).await
    }

    async fn list_tables(&self, schema: &str) -> Result<Vec<TableRef>, CoreError> {
        metadata::list_tables(&self.pool, schema).await
    }

    async fn list_columns(&self, table: &TableRef) -> Result<Vec<Column>, CoreError> {
        metadata::list_columns(&self.pool, table).await
    }

    async fn list_views(&self, schema: &str) -> Result<Vec<ViewRef>, CoreError> {
        metadata::list_views(&self.pool, schema).await
    }

    async fn list_routines(&self, _schema: &str) -> Result<Vec<Routine>, CoreError> {
        // SQLite has no stored functions or procedures.
        Ok(Vec::new())
    }

    async fn describe_table(&self, table: &TableRef) -> Result<TableShape, CoreError> {
        browse::describe_table(&self.pool, table, self.read_only).await
    }

    async fn fetch_browse_page(
        &self,
        shape: &TableShape,
        cursor: &PageCursor,
        limit: u64,
    ) -> Result<BrowsePage, CoreError> {
        browse::fetch_page(&self.pool, shape, cursor, limit).await
    }

    async fn apply_edits(&self, plan: &EditPlan) -> Result<ApplyReport, CoreError> {
        browse::apply_edits(&self.pool, plan).await
    }

    fn edit_dialect(&self) -> Option<&'static dyn EditDialect> {
        Some(&dialect::DIALECT)
    }

    fn session_limits(&self) -> SessionLimits {
        self.settings.limits
    }

    async fn close(&self) {
        self.pool.close().await;
    }

    fn quote_identifier(&self, identifier: &str) -> String {
        quote_identifier(identifier)
    }

    fn paginate(&self, base_sql: &str, page: PageRequest) -> String {
        paginate(base_sql, page)
    }
}

fn quote_identifier(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}

fn paginate(base_sql: &str, page: PageRequest) -> String {
    let base = base_sql.trim_end().trim_end_matches(';');
    format!(
        "SELECT * FROM ({base}) AS dbased_page LIMIT {} OFFSET {}",
        page.limit, page.offset
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_identifiers_and_doubles_embedded_quotes() {
        assert_eq!(quote_identifier("users"), "\"users\"");
        assert_eq!(quote_identifier("we\"ird"), "\"we\"\"ird\"");
    }

    #[test]
    fn paginate_wraps_the_query() {
        let page = PageRequest {
            limit: 200,
            offset: 400,
        };
        assert_eq!(
            paginate("select * from t;\n", page),
            "SELECT * FROM (select * from t) AS dbased_page LIMIT 200 OFFSET 400"
        );
    }
}
