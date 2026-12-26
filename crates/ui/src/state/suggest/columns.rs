//! The columns autocomplete has asked for, per connection (docs/PROJECT.md 15.3): one request
//! in flight, in batches, kept until stale or least recently used. System schemas, which the
//! name index leaves out, have their table lists kept here too.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use dbased_commands::{ColumnInfo, ErrorInfo, RequestId, TableColumns, TableName};

pub const BATCH_LIMIT: usize = 50;
pub const TABLE_LIMIT: usize = 1_000;
const RETRY_AFTER: Duration = Duration::from_secs(10);

/// A table of a system schema and whether it is a view.
pub type SystemTable = (String, bool);

#[derive(Debug)]
enum Held {
    Columns(Vec<ColumnInfo>),
    NotFound,
    Failed {
        error: ErrorInfo,
        at: Instant,
        /// Where the statement that asked starts: another one may ask again at once.
        statement: usize,
    },
}

#[derive(Debug)]
struct Entry {
    held: Option<Held>,
    stale: bool,
    used: u64,
}

#[derive(Debug)]
struct InFlight {
    request: RequestId,
    tables: Vec<TableName>,
    /// The schema changed after the request was sent, so its answer is stale already.
    outdated: bool,
    /// The statement that asked, for the retry rule.
    statement: usize,
}

/// What is known of one table.
#[derive(Debug, Clone, Copy)]
pub enum Lookup<'a> {
    Unasked,
    Loading,
    Columns(&'a [ColumnInfo]),
    NotFound,
    Failed(&'a ErrorInfo),
}

#[derive(Debug)]
enum SystemSchema {
    Loading(RequestId),
    Tables(Vec<SystemTable>),
    Failed,
}

#[derive(Debug, Default)]
pub struct ColumnStore {
    entries: HashMap<TableName, Entry>,
    queued: Vec<(TableName, usize)>,
    in_flight: Option<InFlight>,
    system: HashMap<String, SystemSchema>,
    clock: u64,
}

impl ColumnStore {
    pub fn lookup(&self, table: &TableName) -> Lookup<'_> {
        let held = self
            .entries
            .get(table)
            .and_then(|entry| entry.held.as_ref());
        match held {
            Some(Held::Columns(columns)) => Lookup::Columns(columns),
            _ if self.is_pending(table) => Lookup::Loading,
            Some(Held::NotFound) => Lookup::NotFound,
            Some(Held::Failed { error, .. }) => Lookup::Failed(error),
            None => Lookup::Unasked,
        }
    }

    fn is_pending(&self, table: &TableName) -> bool {
        let sent = self
            .in_flight
            .as_ref()
            .is_some_and(|in_flight| in_flight.tables.contains(table));
        sent || self.queued.iter().any(|(queued, _)| queued == table)
    }

    /// Queues the tables a statement names that are not held, or are stale, or failed and
    /// deserve another try. `asked` is the user's explicit request.
    pub fn want(&mut self, tables: &[TableName], statement: usize, asked: bool, now: Instant) {
        for table in tables {
            self.clock += 1;
            if let Some(entry) = self.entries.get_mut(table) {
                entry.used = self.clock;
                let wanted = match &entry.held {
                    Some(Held::Failed {
                        at,
                        statement: failed_in,
                        ..
                    }) => {
                        asked || *failed_in != statement || now.duration_since(*at) >= RETRY_AFTER
                    }
                    _ => entry.stale,
                };
                if !wanted {
                    continue;
                }
            }
            if !self.is_pending(table) {
                self.queued.push((table.clone(), statement));
            }
        }
    }

    /// The next batch to send, unless one is in flight.
    pub fn next_batch(
        &mut self,
        request: impl FnOnce() -> RequestId,
    ) -> Option<(RequestId, Vec<TableName>)> {
        if self.in_flight.is_some() || self.queued.is_empty() {
            return None;
        }
        let count = self.queued.len().min(BATCH_LIMIT);
        let statement = self.queued.first().map_or(0, |(_, statement)| *statement);
        let tables: Vec<TableName> = self.queued.drain(..count).map(|(table, _)| table).collect();
        for table in &tables {
            let entry = self.entries.entry(table.clone()).or_insert(Entry {
                held: None,
                stale: false,
                used: self.clock,
            });
            entry.stale = false;
        }
        let request = request();
        self.in_flight = Some(InFlight {
            request,
            tables: tables.clone(),
            outdated: false,
            statement,
        });
        Some((request, tables))
    }

    fn take_in_flight(&mut self, request: RequestId) -> Option<InFlight> {
        if self.in_flight.as_ref()?.request != request {
            return None;
        }
        self.in_flight.take()
    }

    /// A table that was asked for and is not in the answer does not exist.
    pub fn loaded(&mut self, request: RequestId, answer: Vec<TableColumns>) -> bool {
        let Some(in_flight) = self.take_in_flight(request) else {
            return false;
        };
        let mut found: HashMap<TableName, Vec<ColumnInfo>> = answer
            .into_iter()
            .map(|table| (table.table, table.columns))
            .collect();
        for table in in_flight.tables {
            let Some(entry) = self.entries.get_mut(&table) else {
                continue;
            };
            entry.held = Some(found.remove(&table).map_or(Held::NotFound, Held::Columns));
            entry.stale = in_flight.outdated;
        }
        self.evict();
        true
    }

    pub fn failed(&mut self, request: RequestId, error: &ErrorInfo, now: Instant) -> bool {
        if let Some(schema) = self.system_requested(request) {
            self.system.insert(schema, SystemSchema::Failed);
            return true;
        }
        let Some(in_flight) = self.take_in_flight(request) else {
            return false;
        };
        for table in &in_flight.tables {
            let Some(entry) = self.entries.get_mut(table) else {
                continue;
            };
            // @NOTE: a reload that fails leaves the old columns usable.
            if matches!(entry.held, Some(Held::Columns(_))) {
                entry.stale = true;
                continue;
            }
            entry.held = Some(Held::Failed {
                error: error.clone(),
                at: now,
                statement: in_flight.statement,
            });
        }
        true
    }

    /// "Not found" is dropped at once: the change may have created it.
    pub fn mark_stale(&mut self) {
        self.entries
            .retain(|_, entry| !matches!(entry.held, Some(Held::NotFound)));
        for entry in self.entries.values_mut() {
            entry.stale = true;
        }
        self.system
            .retain(|_, schema| matches!(schema, SystemSchema::Loading(_)));
        if let Some(in_flight) = &mut self.in_flight {
            in_flight.outdated = true;
        }
    }

    fn evict(&mut self) {
        let excess = self.entries.len().saturating_sub(TABLE_LIMIT);
        if excess == 0 {
            return;
        }
        let mut uses: Vec<u64> = self.entries.values().map(|entry| entry.used).collect();
        let (_, oldest_kept, _) = uses.select_nth_unstable(excess);
        let oldest_kept = *oldest_kept;
        self.entries.retain(|_, entry| entry.used >= oldest_kept);
    }

    pub fn system_tables(&self, schema: &str) -> Option<&[SystemTable]> {
        match self.system.get(schema)? {
            SystemSchema::Tables(tables) => Some(tables),
            SystemSchema::Loading(_) | SystemSchema::Failed => None,
        }
    }

    pub fn system_loading(&self, schema: &str) -> bool {
        matches!(self.system.get(schema), Some(SystemSchema::Loading(_)))
    }

    /// Whether the tables of `schema` should be asked for now.
    pub fn system_due(&self, schema: &str, asked: bool) -> bool {
        match self.system.get(schema) {
            None => true,
            Some(SystemSchema::Failed) => asked,
            Some(SystemSchema::Loading(_) | SystemSchema::Tables(_)) => false,
        }
    }

    pub fn start_system(&mut self, schema: String, request: RequestId) {
        self.system.insert(schema, SystemSchema::Loading(request));
    }

    fn system_requested(&self, request: RequestId) -> Option<String> {
        self.system
            .iter()
            .find(|(_, schema)| matches!(schema, SystemSchema::Loading(sent) if *sent == request))
            .map(|(name, _)| name.clone())
    }

    /// True when `request` was for a system schema.
    pub fn system_loaded(&mut self, request: RequestId, tables: Vec<SystemTable>) -> bool {
        let Some(schema) = self.system_requested(request) else {
            return false;
        };
        self.system.insert(schema, SystemSchema::Tables(tables));
        true
    }
}
