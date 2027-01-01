//! PostgreSQL driver (docs/PROJECT.md 2.1, 2.2, 3.2).

mod browse;
mod canceller;
mod config;
mod context;
mod count;
mod ddl;
mod details;
mod details_columns;
mod details_indexes;
mod details_keys;
mod details_triggers;
mod dialect;
mod errors;
mod filter;
mod metadata;
mod objects;
mod parameters;
mod read_only;
mod search_path;
mod session;
mod source;
mod sql;
mod startup;
mod timeouts;
mod transaction;
mod values;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use dbased_commands::{
    BrowseReadOnly, DetailObject, DetailSection, Details, MetadataNode, ObjectNames,
};
use futures_util::future::BoxFuture;
use sqlx::PgConnection;
use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::{Connection, postgres::PgConnectOptions};
use tokio_util::sync::CancellationToken;

use self::canceller::PostgresCanceller;
use self::errors::map_sqlx_error;
use self::session::PostgresSession;
use super::carrier::{self, Carrier};
use super::certificate;
use super::pool::{self, release_idle};
use super::session_support::{SessionSettings, close_connection, within};
use crate::NamedSource;
use crate::browse::{ApplyReport, BrowsePage, EditDialect, EditPlan, PageCursor, TableShape};
use crate::driver::CancelPatience;
use crate::{
    CancelHandle, Column, CoreError, Driver, DriverFactory, ObjectList, Routine, RowSink, Schema,
    Session, SessionId, SessionLimits, TableRef, ViewRef,
};

pub use self::config::PostgresConfig;

/// Resolved names of type OIDs that simple-protocol results report as `?`
/// (enums, composites; docs/PROJECT.md 2.5).
#[derive(Default)]
pub(super) struct TypeNameCache {
    names: Mutex<HashMap<u32, String>>,
}

impl TypeNameCache {
    pub(super) fn get(&self, oid: u32) -> Option<String> {
        let names = self.names.lock().unwrap_or_else(PoisonError::into_inner);
        names.get(&oid).cloned()
    }

    pub(super) fn insert(&self, oid: u32, name: String) {
        let mut names = self.names.lock().unwrap_or_else(PoisonError::into_inner);
        names.insert(oid, name);
    }
}

/// @NOTE: must never derive `Debug`; `PgConnectOptions` prints the password (guarded by a test).
pub struct PostgresDriver {
    options: PgConnectOptions,
    pool: PgPool,
    canceller: Arc<PostgresCanceller>,
    connect_timeout: Duration,
    settings: SessionSettings,
    carrier: Option<Arc<dyn Carrier>>,
    type_names: Arc<TypeNameCache>,
}

#[async_trait]
impl DriverFactory for PostgresDriver {
    type Config = PostgresConfig;

    async fn connect(config: PostgresConfig) -> Result<Box<dyn Driver>, CoreError> {
        within(config.connect_timeout, Self::connect_now(config)).await
    }
}

/// The SQLSTATE of a write in a read-only transaction.
const WRITE_REFUSED: &str = "25006";

impl PostgresDriver {
    async fn connect_now(config: PostgresConfig) -> Result<Box<dyn Driver>, CoreError> {
        let authorities = certificate::authorities(config.tls, config.ca_file.as_deref()).await?;
        let base = config.connect_options(authorities);
        // @NOTE: one direct connect first, because a pool retries and would hide the typed error.
        let (mut probe, options) =
            startup::connect(&base, config.server_keepalive, config.read_only).await?;
        let guarded = read_only::check(&mut probe, config.read_only).await;
        close_connection(probe).await;
        guarded.map_err(map_sqlx_error)?;
        let read_only = config.read_only;
        let pool = release_idle(PgPoolOptions::new(), config.pool_idle)
            .max_connections(config.pool_max_connections)
            .acquire_timeout(Duration::from_secs(10))
            // @NOTE: browsed values are read back as input and put into SQL the user may run.
            // Only ISO output means the same under every `DateStyle` and names no zone by an
            // abbreviation. The field order is kept, so typed dates still follow the server.
            .after_connect(move |connection, _| {
                Box::pin(async move {
                    // @NOTE: before any `SET`, so a refused connection leaves nothing behind.
                    read_only::check(connection, read_only).await?;
                    sqlx::raw_sql("SET datestyle = 'ISO'")
                        .execute(&mut *connection)
                        .await?;
                    Ok(())
                })
            })
            .connect_lazy_with(options.clone());
        let canceller = Arc::new(PostgresCanceller::new(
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
            type_names: Arc::default(),
        }))
    }
}

impl PostgresDriver {
    async fn open_with(&self, settings: SessionSettings) -> Result<Box<dyn Session>, CoreError> {
        // @NOTE: sessions are opened outside the pool so session state never leaks into pooled work.
        let options = self.options.clone().statement_cache_capacity(0);
        let read_only = self.settings.read_only;
        let mut connection = PgConnection::connect_with(&options)
            .await
            .map_err(|error| read_only::connect_error(error, read_only))?;
        read_only::check(&mut connection, read_only)
            .await
            .map_err(map_sqlx_error)?;
        let backend_pid = sqlx::query_scalar::<_, i32>("SELECT pg_backend_pid()")
            .fetch_one(&mut connection)
            .await
            .map_err(map_sqlx_error)?;
        let session_id = SessionId(u64::try_from(backend_pid).map_err(|_| {
            CoreError::Protocol("the server returned a negative backend pid".into())
        })?);
        Ok(Box::new(PostgresSession::new(
            session_id,
            connection,
            CancelHandle::new(session_id, self.canceller.clone()),
            settings,
            self.type_names.clone(),
            self.pool.clone(),
        )))
    }
}

#[async_trait]
impl Driver for PostgresDriver {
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
        details::details(&self.pool, object, section).await
    }

    async fn name_source(
        &self,
        table: u32,
        numbers: &[i16],
    ) -> Result<Option<NamedSource>, CoreError> {
        source::name_source(&self.pool, table, numbers).await
    }

    async fn name_columns(
        &self,
        columns: &[(u32, i16)],
    ) -> Result<Vec<Option<(TableRef, String)>>, CoreError> {
        source::name_columns(&self.pool, columns).await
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

    async fn check_filter(&self, shape: &TableShape) -> Result<(), CoreError> {
        filter::check(&self.pool, shape).await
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
    format!("\"{}\"", identifier.replace('"', "\"\""))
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
        assert_not_debug!(PostgresDriver);
        assert_not_debug!(PostgresCanceller);
    }

    #[test]
    fn quotes_identifiers_and_doubles_embedded_quotes() {
        assert_eq!(quote_identifier("users"), "\"users\"");
        assert_eq!(quote_identifier("we\"ird"), "\"we\"\"ird\"");
    }
}
