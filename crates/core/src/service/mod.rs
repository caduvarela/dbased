//! The Core service: turns `Command` values into driver calls and driver results into `Event`
//! values (docs/PROJECT.md Part 11): connections, metadata, and per-tab execution with
//! streamed, pageable results.

mod connector;
pub(crate) mod copy;
mod count;
mod csv;
mod dispatcher;
mod error_info;
mod export;
mod history_task;
mod keychain;
mod parameters;
mod results;
mod secrets;
mod session_task;
mod store;
mod tab;
mod write_check;

#[cfg(test)]
mod cancel_wait_tests;
#[cfg(test)]
mod details_tests;
#[cfg(test)]
mod execution_tests;
#[cfg(test)]
mod export_tests;
#[cfg(test)]
mod file_tests;
#[cfg(test)]
mod history_file_tests;
#[cfg(test)]
mod history_parameters_tests;
#[cfg(test)]
mod history_tests;
#[cfg(test)]
mod invalidation_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod limits_tests;
#[cfg(test)]
mod metadata_tests;
#[cfg(test)]
mod object_names_tests;
#[cfg(test)]
mod reconnect_tests;
#[cfg(test)]
mod scripted_session;
#[cfg(test)]
mod search_path_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod share_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod transaction_tests;
#[cfg(test)]
mod tunnel_tests;
#[cfg(test)]
mod upkeep_tests;

use std::path::PathBuf;
use std::sync::Arc;

use dbased_commands::{CoreLink, Limits};

use crate::session::SessionStore;

pub use self::connector::{
    ConnectOptions, DefaultConnector, DriverConnector, ServerCare, connect_in,
};
pub(crate) use self::error_info::database_error;
pub use self::error_info::error_info;
pub use self::keychain::KeychainSecretStore;
pub(crate) use self::parameters::refusal_message;
pub use self::secrets::{InMemorySecretStore, SecretStore};
pub use self::store::{ConnectionChange, ConnectionStore, Snapshot, StoredConnection};

/// Everything the Core needs from the outside; nothing is a process-wide default.
pub struct CoreDependencies {
    pub connection_store: ConnectionStore,
    pub secret_store: Arc<dyn SecretStore>,
    pub connector: Arc<dyn DriverConnector>,
    /// `None` refuses every save of the session.
    pub session_store: Option<SessionStore>,
    /// `None` records nothing and fails every search.
    pub history_directory: Option<PathBuf>,
    /// Where the copies opened by other applications go; `None` refuses to open.
    pub opened_directory: Option<PathBuf>,
    /// The numbers in force at the start; `SetLimits` changes them (Part 24).
    pub limits: Limits,
}

pub struct Core {
    dependencies: CoreDependencies,
}

impl Core {
    pub fn new(dependencies: CoreDependencies) -> Self {
        Self { dependencies }
    }

    /// Runs until every command sender is dropped, then closes every driver and returns.
    /// That is the only way out, so a normal exit never skips `Driver::close()`.
    pub async fn run(self, link: CoreLink) {
        dispatcher::Dispatcher::new(self.dependencies, link.events)
            .run(link.commands)
            .await;
    }
}
