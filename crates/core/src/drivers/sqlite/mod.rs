//! SQLite driver (docs/PROJECT.md Part 12).

mod browse;
mod config;
mod context;
mod count;
mod create;
mod details;
mod details_keys;
mod details_triggers;
mod dialect;
mod errors;
mod interrupt;
mod metadata;
mod objects;
mod session;
mod shadow;
mod sql;
mod transaction;
mod values;

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use dbased_commands::{DetailObject, DetailSection, Details, MetadataNode, ObjectNames};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use sqlx::{Connection as _, SqliteConnection};
use tokio_util::sync::CancellationToken;

use self::errors::{map_sqlx_error, open_error};
use self::session::SqliteSession;
use super::session_support::SessionSettings;
use crate::browse::{ApplyReport, BrowsePage, EditDialect, EditPlan, PageCursor, TableShape};
use crate::driver::CancelPatience;
use crate::{
    Column, CoreError, Driver, DriverFactory, ObjectList, Routine, RowSink, Schema, Session,
    SessionId, SessionLimits, TableRef, ViewRef,
};

pub use self::config::SqliteConfig;
pub(crate) use self::create::create_database_file;

pub struct SqliteDriver {
    options: SqliteConnectOptions,
    pool: SqlitePool,
    settings: SessionSettings,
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
                patience: CancelPatience::default(),
                limits: config.limits,
                drain_timeout: config.drain_timeout,
                health_check_timeout: config.health_check_timeout,
                read_only: config.read_only,
            },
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

    async fn columns_of(
        &self,
        tables: &[TableRef],
    ) -> Result<Vec<(TableRef, Vec<Column>)>, CoreError> {
        metadata::columns_of(&self.pool, tables).await
    }

    async fn list_views(&self, schema: &str) -> Result<Vec<ViewRef>, CoreError> {
        metadata::list_views(&self.pool, schema).await
    }

    async fn list_routines(&self, _schema: &str) -> Result<Vec<Routine>, CoreError> {
        // @NOTE: SQLite has no stored functions or procedures.
        Ok(Vec::new())
    }

    async fn object_names(&self, limit: usize) -> Result<ObjectNames, CoreError> {
        metadata::object_names(&self.pool, limit).await
    }

    async fn list_objects(
        &self,
        node: &MetadataNode,
        limit: usize,
    ) -> Result<ObjectList, CoreError> {
        objects::list(&self.pool, node, limit).await
    }

    async fn details(
        &self,
        object: &DetailObject,
        section: DetailSection,
    ) -> Result<Details, CoreError> {
        details::load(&self.pool, object, section).await
    }

    async fn describe_table(&self, table: &TableRef) -> Result<TableShape, CoreError> {
        browse::describe_table(&self.pool, table, self.settings.read_only).await
    }

    async fn fetch_browse_page(
        &self,
        shape: &TableShape,
        cursor: &PageCursor,
        limit: u64,
    ) -> Result<BrowsePage, CoreError> {
        let stop = CancellationToken::new();
        self.fetch_browse_page_until(shape, cursor, limit, &stop)
            .await
    }

    async fn fetch_browse_page_until(
        &self,
        shape: &TableShape,
        cursor: &PageCursor,
        limit: u64,
        stop: &CancellationToken,
    ) -> Result<BrowsePage, CoreError> {
        browse::fetch_page(&self.pool, shape, cursor, limit, stop).await
    }

    async fn stream_browse(
        &self,
        shape: &TableShape,
        cursor: &PageCursor,
        sink: RowSink,
        stop: &CancellationToken,
    ) -> Result<bool, CoreError> {
        browse::stream_rows(&self.pool, shape, cursor, sink, stop).await
    }

    async fn count_table(
        &self,
        shape: &TableShape,
        stop: &CancellationToken,
    ) -> Result<Option<u64>, CoreError> {
        count::count_table(&self.pool, shape, stop).await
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
}

fn quote_identifier(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}

#[cfg(test)]
pub(crate) fn test_dialect() -> &'static dyn crate::browse::EditDialect {
    &dialect::DIALECT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_identifiers_and_doubles_embedded_quotes() {
        assert_eq!(quote_identifier("users"), "\"users\"");
        assert_eq!(quote_identifier("we\"ird"), "\"we\"\"ird\"");
    }
}
