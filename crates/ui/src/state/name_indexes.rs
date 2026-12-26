//! The life cycle of the name indexes, one per connected connection (docs/PROJECT.md 14.3).
//! The search box and the editor's suggestions share them.

// @TODO: drop once the search box reads it.
#![allow(dead_code)]

use std::{collections::HashMap, sync::Arc};

use dbased_commands::{ConnectionId, ErrorInfo, RequestId};

use super::{connections::ConnectionsModel, name_index::NameIndex};

#[derive(Debug, Default)]
struct Slot {
    index: Option<Arc<NameIndex>>,
    stale: bool,
    pending: Option<RequestId>,
    error: Option<ErrorInfo>,
}

#[derive(Debug, Default)]
pub struct NameIndexes {
    slots: HashMap<ConnectionId, Slot>,
}

impl NameIndexes {
    /// A stale index stays searchable until its reload answers.
    pub fn index(&self, connection: ConnectionId) -> Option<&Arc<NameIndex>> {
        self.slots.get(&connection)?.index.as_ref()
    }

    pub fn is_loading(&self, connection: ConnectionId) -> bool {
        self.pending(connection).is_some()
    }

    /// Why the last load failed, until another one is sent.
    pub fn error(&self, connection: ConnectionId) -> Option<&ErrorInfo> {
        self.slots.get(&connection)?.error.as_ref()
    }

    /// Whether a load is worth sending: nothing usable or a stale one, and none in flight.
    pub fn is_due(&self, connection: ConnectionId) -> bool {
        self.slots
            .get(&connection)
            .is_none_or(|slot| slot.pending.is_none() && (slot.index.is_none() || slot.stale))
    }

    pub fn start(&mut self, connection: ConnectionId, request: RequestId) {
        let slot = self.slots.entry(connection).or_default();
        slot.pending = Some(request);
        slot.stale = false;
        slot.error = None;
    }

    /// Whether `request` is the load in flight for `connection`.
    pub fn answers(&self, connection: ConnectionId, request: RequestId) -> bool {
        self.pending(connection) == Some(request)
    }

    /// An index whose connection changed schema while it was loading is kept, still stale.
    pub fn install(
        &mut self,
        connection: ConnectionId,
        request: RequestId,
        index: Arc<NameIndex>,
    ) -> bool {
        if !self.answers(connection, request) {
            return false;
        }
        if let Some(slot) = self.slots.get_mut(&connection) {
            slot.pending = None;
            slot.index = Some(index);
        }
        true
    }

    /// True when `request` was a load of names.
    pub fn fail(&mut self, request: RequestId, error: &ErrorInfo) -> bool {
        let slot = self
            .slots
            .values_mut()
            .find(|slot| slot.pending == Some(request));
        let Some(slot) = slot else {
            return false;
        };
        slot.pending = None;
        slot.stale = true;
        slot.error = Some(error.clone());
        true
    }

    /// The schema may have changed: a new reason to load, whatever failed before.
    pub fn mark_stale(&mut self, connection: ConnectionId) {
        if let Some(slot) = self.slots.get_mut(&connection) {
            slot.stale = true;
            slot.error = None;
        }
    }

    pub fn forget(&mut self, connection: ConnectionId) {
        self.slots.remove(&connection);
    }

    pub fn retain(&mut self, connections: &ConnectionsModel) {
        self.slots
            .retain(|connection, _| connections.get(*connection).is_some());
    }

    fn pending(&self, connection: ConnectionId) -> Option<RequestId> {
        self.slots.get(&connection)?.pending
    }
}
