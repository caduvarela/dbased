//! Taking connections to another machine (docs/PROJECT.md 33.3): the file that is written, the
//! plan of what reading one would do, and the single change of the store that does it.

mod apply;
mod export;
mod plan;
mod read;
#[cfg(test)]
mod tests;

use std::path::Path;

use dbased_commands::{
    ConnectionId, FolderId, ImportAction, ImportCounts, ImportPlan, ImportPlanId,
};

use super::decode::decode;
use super::{ConnectionStore, Snapshot};
use crate::CoreError;

/// What the user agreed to.
pub(crate) struct ImportOrder<'a> {
    pub(crate) path: &'a Path,
    pub(crate) plan: ImportPlanId,
    /// One for each connection of the plan, in its order.
    pub(crate) actions: &'a [ImportAction],
    /// The highest id the caller knows, which a new id must pass even if the file lost it.
    pub(crate) highest_known_id: u64,
}

/// The saved secrets of a connection that now leads elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SecretsToForget {
    pub(crate) id: ConnectionId,
    pub(crate) password: bool,
    pub(crate) ssh: bool,
}

pub(crate) enum Import {
    /// The file or the saved connections changed since the plan; nothing was written.
    Stale(Box<ImportPlan>),
    Written(Written),
}

pub(crate) struct Written {
    pub(crate) counts: ImportCounts,
    pub(crate) added: Vec<ConnectionId>,
    pub(crate) replaced: Vec<ConnectionId>,
    /// Those of `replaced` whose saved secrets are gone.
    pub(crate) forgotten: Vec<ConnectionId>,
    pub(crate) snapshot: Snapshot,
}

impl ConnectionStore {
    /// Writes the named connections and folders, and the folders those connections are in.
    pub(crate) fn export_connections(
        &self,
        path: &Path,
        folders: &[FolderId],
        connections: &[ConnectionId],
    ) -> Result<(), CoreError> {
        export::write(self, path, folders, connections)
    }

    /// Reads the file and says what importing it would do. Nothing is written.
    pub(crate) fn plan_import(&self, path: &Path) -> Result<ImportPlan, CoreError> {
        let file = read::read(path)?;
        let contents = decode(&self.read()?)?;
        let planned = plan::make(&file, &contents.into_snapshot());
        Ok(planned.plan)
    }

    /// One write of the store, all or nothing. `forget` removes secrets from the keychain and
    /// runs before the write: a saved password must never be left beside a new destination.
    pub(crate) fn import_connections(
        &self,
        order: &ImportOrder<'_>,
        forget: impl FnOnce(&[SecretsToForget]) -> Result<(), CoreError>,
    ) -> Result<Import, CoreError> {
        let file = read::read(order.path)?;
        self.edit(|document| {
            let contents = decode(&document.to_string())?;
            let planned = plan::make(&file, &contents.clone().into_snapshot());
            if planned.plan.id != order.plan {
                return Ok(Import::Stale(Box::new(planned.plan)));
            }
            let applied = apply::apply(document, &contents, &planned, order)?;
            let snapshot = decode(&document.to_string())?.into_snapshot();
            forget(&applied.secrets)?;
            Ok(Import::Written(Written {
                counts: applied.counts,
                added: applied.added,
                replaced: applied.replaced,
                forgotten: applied.secrets.iter().map(|secrets| secrets.id).collect(),
                snapshot,
            }))
        })
    }
}
