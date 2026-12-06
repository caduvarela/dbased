use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use sqlx::SqliteConnection;

use crate::{Canceller, CoreError, SessionId};

/// How many virtual machine instructions run between two looks at the flag.
const INSTRUCTIONS_PER_CHECK: i32 = 1_000;

/// The cancel flag of ONE session. SQLite runs in-process, so there is no side connection: a
/// progress handler on the session's own connection stops the statement once the flag is up
/// (docs/PROJECT.md 12.4). Work that runs no virtual machine instructions, such as waiting for a
/// lock, is not reached until it ends on its own.
#[derive(Debug, Clone, Default)]
pub(super) struct Interrupt {
    requested: Arc<AtomicBool>,
}

impl Interrupt {
    /// Must run while the connection is idle: taking the handle waits for the running statement.
    pub(super) async fn install(
        &self,
        connection: &mut SqliteConnection,
    ) -> Result<(), sqlx::Error> {
        let requested = self.requested.clone();
        let mut handle = connection.lock_handle().await?;
        handle.set_progress_handler(INSTRUCTIONS_PER_CHECK, move || {
            !requested.load(Ordering::Relaxed)
        });
        Ok(())
    }

    pub(super) fn raise(&self) {
        self.requested.store(true, Ordering::Relaxed);
    }

    /// Called before each statement, so a cancel never reaches the next one.
    pub(super) fn clear(&self) {
        self.requested.store(false, Ordering::Relaxed);
    }
}

#[async_trait]
impl Canceller for Interrupt {
    async fn cancel_backend(&self, _session: SessionId) -> Result<(), CoreError> {
        // @NOTE: each session owns its flag, so the id cannot point anywhere else.
        self.raise();
        Ok(())
    }
}
