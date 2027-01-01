//! MySQL driver (docs/PROJECT.md 2.1, 2.2, 3.2).

mod browse;
mod canceller;
mod config;
mod context;
mod count;
mod details;
mod details_columns;
mod details_ddl;
mod details_grants;
mod details_keys;
mod details_objects;
mod details_passwords;
mod details_text;
mod details_triggers;
mod dialect;
mod errors;
mod filter;
mod metadata;
mod objects;
mod session;
mod source;
mod sql;
mod timeouts;
mod transaction;
mod values;
mod write_timeout;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use dbased_commands::{
    BrowseReadOnly, DetailObject, DetailSection, Details, MetadataNode, ObjectNames,
};
use futures_util::future::BoxFuture;
use sqlx::mysql::{MySqlConnectOptions, MySqlPool, MySqlPoolOptions};
use sqlx::{Connection, MySqlConnection};
use tokio_util::sync::CancellationToken;

use self::canceller::MysqlCanceller;
use self::errors::map_sqlx_error;
use self::session::MysqlSession;
use super::carrier::{self, Carrier};
use super::certificate;
use super::pool::{self, release_idle};
use super::session_support::{SessionSettings, close_connection, within};
use crate::browse::{ApplyReport, BrowsePage, EditDialect, EditPlan, PageCursor, TableShape};
use crate::driver::CancelPatience;
use crate::{
    CancelHandle, Column, CoreError, Driver, DriverFactory, ObjectList, Routine, RowSink, Schema,
    Session, SessionId, SessionLimits, TableRef, ViewRef,
};

pub use self::config::MysqlConfig;

const REFUSE_WRITES: &str = "SET SESSION TRANSACTION READ ONLY";
/// The SQLSTATE of a write in a read-only transaction.
const WRITE_REFUSED: &str = "25006";

async fn refuse_writes(connection: &mut MySqlConnection) -> Result<(), sqlx::Error> {
    sqlx::raw_sql(REFUSE_WRITES).execute(connection).await?;
    Ok(())
}

/// @NOTE: must never derive `Debug`; `MySqlConnectOptions` holds the password (guarded by a test).
pub struct MysqlDriver {
    options: MySqlConnectOptions,
    pool: MySqlPool,
    canceller: Arc<MysqlCanceller>,
    connect_timeout: Duration,
    settings: SessionSettings,
    carrier: Option<Arc<dyn Carrier>>,
}

#[async_trait]
impl DriverFactory for MysqlDriver {
    type Config = MysqlConfig;

    async fn connect(config: MysqlConfig) -> Result<Box<dyn Driver>, CoreError> {
        within(config.connect_timeout, Self::connect_now(config)).await
    }
}

impl MysqlDriver {
    async fn connect_now(config: MysqlConfig) -> Result<Box<dyn Driver>, CoreError> {
        let authorities = certificate::authorities(config.tls, config.ca_file.as_deref()).await?;
        config.check_carrier()?;
        let options = config.connect_options(authorities);
        // @NOTE: one direct connect first, because a pool retries and would hide the typed error.
        let probe = MySqlConnection::connect_with(&options)
            .await
            .map_err(map_sqlx_error)?;
        close_connection(probe).await;
        let read_only = config.read_only;
        let pool = release_idle(MySqlPoolOptions::new(), config.pool_idle)
            .max_connections(config.pool_max_connections)
            .acquire_timeout(Duration::from_secs(10))
            .after_connect(move |connection, _| Box::pin(prepare_pooled(connection, read_only)))
            .connect_lazy_with(options.clone());
        let canceller = Arc::new(MysqlCanceller::new(
            pool.clone(),
            options.clone(),
            config.cancel_acquire_timeout,
        ));
        Ok(Box::new(Self {
            options,
            pool,
            canceller,
            connect_timeout: config.connect_timeout,
            carrier: config.carrier,
            settings: SessionSettings {
                patience: CancelPatience::default(),
                limits: config.limits,
                drain_timeout: config.drain_timeout,
                health_check_timeout: config.health_check_timeout,
                read_only,
            },
        }))
    }
}

async fn prepare_pooled(
    connection: &mut MySqlConnection,
    read_only: bool,
) -> Result<(), sqlx::Error> {
    if read_only {
        refuse_writes(&mut *connection).await?;
    }
    // @NOTE: on a server with `autocommit = 0` a pooled connection would keep reading the
    // snapshot of its first statement. Tab sessions keep the server's setting.
    sqlx::raw_sql("SET autocommit = 1")
        .execute(&mut *connection)
        .await?;
    // @NOTE: the catalog caches sizes and row counts for a day otherwise. A server without
    // the variable has no such cache and must still connect.
    match sqlx::raw_sql("SET SESSION information_schema_stats_expiry = 0")
        .execute(connection)
        .await
    {
        Ok(_) | Err(sqlx::Error::Database(_)) => Ok(()),
        Err(error) => Err(error),
    }
}

impl MysqlDriver {
    async fn open_with(&self, settings: SessionSettings) -> Result<Box<dyn Session>, CoreError> {
        // @NOTE: sessions are opened outside the pool so session state never leaks into pooled work.
        let options = self.options.clone().statement_cache_capacity(0);
        let mut connection = MySqlConnection::connect_with(&options)
            .await
            .map_err(map_sqlx_error)?;
        // @NOTE: sqlx always advertises the client capability IGNORE_SPACE, which makes the server
        // add that flag to the session's `sql_mode`. A SQL client must run user SQL under the
        // server's own mode, so the session is put back on the global one.
        sqlx::raw_sql("SET SESSION sql_mode = @@GLOBAL.sql_mode")
            .execute(&mut connection)
            .await
            .map_err(map_sqlx_error)?;
        if settings.read_only {
            refuse_writes(&mut connection)
                .await
                .map_err(map_sqlx_error)?;
        }
        let (connection_id, autocommit) =
            sqlx::query_as::<_, (u64, i64)>("SELECT CONNECTION_ID(), @@autocommit")
                .fetch_one(&mut connection)
                .await
                .map_err(map_sqlx_error)?;
        let session_id = SessionId(connection_id);
        Ok(Box::new(MysqlSession::new(
            session_id,
            connection,
            CancelHandle::new(session_id, self.canceller.clone()),
            settings,
            autocommit != 0,
        )))
    }
}

#[async_trait]
impl Driver for MysqlDriver {
    async fn open_session(&self) -> Result<Box<dyn Session>, CoreError> {
        let opening = within(self.connect_timeout, self.open_with(self.settings.clone()));
        carrier::explain(&self.carrier, opening.await)
    }

    async fn open_export_session(&self) -> Result<Box<dyn Session>, CoreError> {
        let settings = self.settings.unlimited();
        let opening = within(self.connect_timeout, self.open_with(settings));
        carrier::explain(&self.carrier, opening.await)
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

    async fn list_routines(&self, schema: &str) -> Result<Vec<Routine>, CoreError> {
        metadata::list_routines(&self.pool, schema).await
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
        let mut shape = browse::describe_table(&self.pool, table).await?;
        if self.settings.read_only {
            shape
                .read_only
                .get_or_insert(BrowseReadOnly::ReadOnlyConnection);
        }
        Ok(shape)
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
        let canceller = self.canceller.as_ref();
        browse::fetch_page(&self.pool, canceller, shape, cursor, limit, stop).await
    }

    async fn stream_browse(
        &self,
        shape: &TableShape,
        cursor: &PageCursor,
        sink: RowSink,
        stop: &CancellationToken,
    ) -> Result<bool, CoreError> {
        browse::stream_rows(
            &self.pool,
            self.canceller.as_ref(),
            shape,
            cursor,
            sink,
            stop,
        )
        .await
    }

    async fn count_table(
        &self,
        shape: &TableShape,
        stop: &CancellationToken,
    ) -> Result<Option<u64>, CoreError> {
        count::count_table(&self.pool, self.canceller.as_ref(), shape, stop).await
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

    fn lost(&self) -> Option<CoreError> {
        carrier::lost(&self.carrier)
    }

    fn loss(&self) -> Option<BoxFuture<'static, ()>> {
        self.carrier.as_ref().map(|carrier| carrier.loss())
    }

    async fn close(&self) {
        pool::close(&self.pool).await;
        carrier::close(&self.carrier).await;
    }
}

fn quote_identifier(identifier: &str) -> String {
    format!("`{}`", identifier.replace('`', "``"))
}

#[cfg(test)]
pub(crate) fn test_dialect() -> &'static dyn crate::browse::EditDialect {
    &dialect::DIALECT
}

#[cfg(test)]
mod tests {
    use super::*;

    // Compile-time guard: the macro fails to build if the type ever implements `Debug`.
    trait AmbiguousIfDebug<A> {
        fn probe() {}
    }
    impl<T: ?Sized> AmbiguousIfDebug<()> for T {}
    impl<T: ?Sized + std::fmt::Debug> AmbiguousIfDebug<u8> for T {}
    macro_rules! assert_not_debug {
        ($type:ty) => {
            let _ = <$type as AmbiguousIfDebug<_>>::probe;
        };
    }

    #[test]
    fn types_holding_connect_options_do_not_implement_debug() {
        assert_not_debug!(MysqlDriver);
        assert_not_debug!(MysqlCanceller);
    }

    #[test]
    fn quotes_identifiers_and_doubles_embedded_backticks() {
        assert_eq!(quote_identifier("users"), "`users`");
        assert_eq!(quote_identifier("we`ird"), "`we``ird`");
    }
}
