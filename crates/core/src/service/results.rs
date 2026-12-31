use dbased_commands::CoreSentence;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use dbased_commands::{ResultId, TabId, Value, ValuePart, shortened, stored_bytes};
use tokio_util::sync::CancellationToken;

use super::copy::{Origin, ResultSource};
use crate::{ColumnSource, CoreError};

mod order;

use order::RowOrder;

/// Largest window a single `FetchRows` returns (docs/PROJECT.md 11.2).
pub(super) const FETCH_WINDOW_LIMIT: u32 = 200;

/// The rows of one result, appended by the tab actor and read by the dispatcher.
pub(super) type ResultRows = Arc<RwLock<Vec<Vec<Value>>>>;

/// How many releases of not-yet-created results are remembered.
const RELEASED_MEMORY: usize = 256;

enum Owner {
    Tab {
        tab: TabId,
        // @NOTE: tells apart two actors that served the same `TabId` one after the other.
        generation: u64,
    },
    /// A table browse (docs/PROJECT.md 13.1); the dispatcher frees it with its browse.
    Browse,
}

struct StoredResult {
    owner: Owner,
    rows: ResultRows,
    /// `None` until the result is described, which is before anyone can ask to copy it.
    source: Option<Arc<ResultSource>>,
    // @NOTE: parent of the tokens of its copies, so closing or reloading it ends them.
    copies: CancellationToken,
    order: Arc<RowOrder>,
}

impl StoredResult {
    fn new(owner: Owner, rows: ResultRows) -> Self {
        Self {
            owner,
            rows,
            source: None,
            copies: CancellationToken::new(),
            order: Arc::default(),
        }
    }
}

/// What a copy reads, and the token that ends it.
pub(super) struct HeldResult {
    pub rows: ResultRows,
    pub source: Arc<ResultSource>,
    pub token: CancellationToken,
}

#[derive(Default)]
struct StoreState {
    results: HashMap<ResultId, StoredResult>,
    // @NOTE: a `ReleaseResult` can arrive before the buffer is created; remembering it keeps
    // that buffer from being created and then living forever.
    released_early: VecDeque<ResultId>,
}

/// Shared exception 2 of docs/PROJECT.md 11.2. Locks are never held across an `.await`.
#[derive(Clone, Default)]
pub(super) struct ResultStore {
    state: Arc<Mutex<StoreState>>,
}

impl ResultStore {
    /// Registers an empty buffer. Called before `ResultStarted` is emitted, so a `FetchRows`
    /// that follows the event always finds it. `None` when the result was already released.
    pub(super) fn create(
        &self,
        tab: TabId,
        generation: u64,
        result: ResultId,
    ) -> Result<Option<ResultRows>, CoreError> {
        let mut state = self.state.lock().map_err(|_| poisoned())?;
        if let Some(position) = state.released_early.iter().position(|id| *id == result) {
            state.released_early.remove(position);
            return Ok(None);
        }
        let rows = ResultRows::default();
        let stored = StoredResult::new(Owner::Tab { tab, generation }, rows.clone());
        state.results.insert(result, stored);
        Ok(Some(rows))
    }

    /// Registers the buffer of a browse, which no tab owns.
    pub(super) fn create_browse(&self, result: ResultId) -> Result<ResultRows, CoreError> {
        let mut state = self.state.lock().map_err(|_| poisoned())?;
        let rows = ResultRows::default();
        let stored = StoredResult::new(Owner::Browse, rows.clone());
        state.results.insert(result, stored);
        Ok(rows)
    }

    /// Swaps in the rows of a new run of the same result and returns its buffer. `None` once
    /// released.
    pub(super) fn replace(
        &self,
        result: ResultId,
        rows: &ResultRows,
        source: ResultSource,
    ) -> Result<Option<ResultRows>, CoreError> {
        let mut state = self.state.lock().map_err(|_| poisoned())?;
        let Some(stored) = state.results.get_mut(&result) else {
            return Ok(None);
        };
        std::mem::take(&mut stored.copies).cancel();
        stored.source = Some(Arc::new(source));
        let new_rows = std::mem::take(&mut *rows.write().map_err(|_| poisoned())?);
        let mut shown = stored.rows.write().map_err(|_| poisoned())?;
        stored.order.rows_replaced();
        *shown = new_rows;
        drop(shown);
        Ok(Some(stored.rows.clone()))
    }

    pub(super) fn row_count(&self, result: ResultId) -> Option<u64> {
        let rows = self.lock().results.get(&result)?.rows.clone();
        let rows = rows.read().unwrap_or_else(PoisonError::into_inner);
        Some(u64::try_from(rows.len()).unwrap_or(u64::MAX))
    }

    /// Says what a result is, so that it can be copied. A no-op once released.
    pub(super) fn describe(&self, result: ResultId, source: ResultSource) {
        if let Some(stored) = self.lock().results.get_mut(&result) {
            stored.source = Some(Arc::new(source));
        }
    }

    /// Where the columns of a query result come from. A no-op for any other result.
    pub(super) fn set_sources(&self, result: ResultId, sources: Vec<Option<ColumnSource>>) {
        let mut state = self.lock();
        let source = state.results.get_mut(&result);
        let Some(source) = source.and_then(|stored| stored.source.as_mut()) else {
            return;
        };
        if let Origin::Query(query) = &mut Arc::make_mut(source).origin {
            query.sources = sources;
        }
    }

    /// `None` when the result is unknown, or has nothing to copy yet.
    pub(super) fn copy_source(&self, result: ResultId) -> Result<Option<HeldResult>, CoreError> {
        let state = self.state.lock().map_err(|_| poisoned())?;
        let held = state.results.get(&result).and_then(|stored| {
            Some(HeldResult {
                rows: stored.rows.clone(),
                source: stored.source.clone()?,
                token: stored.copies.child_token(),
            })
        });
        Ok(held)
    }

    /// Called before a buffer is emptied, so a copy never mixes old rows with new ones.
    pub(super) fn cancel_copies(&self, result: ResultId) {
        if let Some(stored) = self.lock().results.get_mut(&result) {
            std::mem::take(&mut stored.copies).cancel();
        }
    }

    /// The buffer of a result, to read one cell of.
    pub(super) fn rows(&self, result: ResultId) -> Result<ResultRows, CoreError> {
        let state = self.state.lock().map_err(|_| poisoned())?;
        let stored = state.results.get(&result);
        stored
            .map(|stored| stored.rows.clone())
            .ok_or(CoreError::UnknownResult)
    }

    /// `None` when the result is unknown (released, or never started).
    pub(super) fn window(
        &self,
        result: ResultId,
        start: u64,
        count: u32,
        // @NOTE: cut while copying, so a window of large values never copies them whole.
        cut: Option<usize>,
    ) -> Result<Option<Vec<Vec<Value>>>, CoreError> {
        let rows = {
            let state = self.state.lock().map_err(|_| poisoned())?;
            let Some(stored) = state.results.get(&result) else {
                return Ok(None);
            };
            stored.rows.clone()
        };
        let rows = rows.read().map_err(|_| poisoned())?;
        let first = usize::try_from(start).unwrap_or(usize::MAX).min(rows.len());
        let wanted = usize::try_from(count.min(FETCH_WINDOW_LIMIT)).unwrap_or(0);
        let last = first.saturating_add(wanted).min(rows.len());
        let copy = |row: &Vec<Value>| match cut {
            Some(limit) => row.iter().map(|value| shortened(value, limit)).collect(),
            None => row.clone(),
        };
        Ok(Some(rows[first..last].iter().map(copy).collect()))
    }

    /// Returns the tab whose result it was.
    pub(super) fn release(&self, result: ResultId) -> Option<TabId> {
        let mut state = self.lock();
        if let Some(stored) = state.results.remove(&result) {
            stored.copies.cancel();
            return match stored.owner {
                Owner::Tab { tab, .. } => Some(tab),
                Owner::Browse => None,
            };
        }
        if state.released_early.len() == RELEASED_MEMORY {
            state.released_early.pop_front();
        }
        state.released_early.push_back(result);
        None
    }

    /// Only the actor generation that created the results may release them, so a closing
    /// actor never frees the results of a tab that reused its id.
    pub(super) fn release_tab(&self, tab: TabId, generation: u64) {
        self.lock().results.retain(|_, stored| {
            let released = matches!(
                stored.owner,
                Owner::Tab { tab: owner, generation: created } if owner == tab && created == generation
            );
            if released {
                stored.copies.cancel();
            }
            !released
        });
    }

    // @NOTE: releasing only removes entries, so a poisoned state is still safe to clean.
    fn lock(&self) -> MutexGuard<'_, StoreState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Appends a batch under one write lock and returns the new row count.
pub(super) fn append_rows(
    rows: &ResultRows,
    batch: &mut Vec<Vec<Value>>,
) -> Result<u64, CoreError> {
    let mut rows = rows.write().map_err(|_| poisoned())?;
    rows.append(batch);
    Ok(u64::try_from(rows.len()).unwrap_or(u64::MAX))
}

/// The first `limit` bytes of one cell.
pub(super) fn value_part(
    rows: &ResultRows,
    cell: (u64, u32),
    limit: u64,
) -> Result<ValuePart, CoreError> {
    let rows = rows.read().map_err(|_| poisoned())?;
    Ok(ValuePart::of(cell_of(&rows, cell)?, limit))
}

/// The bytes one cell is saved as.
pub(super) fn stored_cell(rows: &ResultRows, cell: (u64, u32)) -> Result<Arc<[u8]>, CoreError> {
    let rows = rows.read().map_err(|_| poisoned())?;
    let bytes = stored_bytes(cell_of(&rows, cell)?);
    let bytes = bytes.ok_or(CoreError::InvalidSelection(
        CoreSentence::NullNothingToSave.english(),
    ))?;
    Ok(Arc::from(bytes.as_ref()))
}

fn cell_of(rows: &[Vec<Value>], (row, column): (u64, u32)) -> Result<&Value, CoreError> {
    let row = usize::try_from(row).ok().and_then(|row| rows.get(row));
    row.and_then(|values| values.get(column as usize))
        .ok_or(CoreError::InvalidSelection(
            CoreSentence::NoSuchCell.english(),
        ))
}

fn poisoned() -> CoreError {
    CoreError::Internal("a result buffer lock was poisoned".to_owned())
}

#[cfg(test)]
mod tests {
    use dbased_commands::RequestId;

    use super::*;

    const TAB: TabId = TabId(1);

    fn result(statement: u32) -> ResultId {
        ResultId {
            request: RequestId(1),
            statement,
        }
    }

    #[test]
    fn a_release_before_the_create_keeps_the_buffer_from_living() {
        let store = ResultStore::default();
        store.release(result(0));
        assert!(store.create(TAB, 1, result(0)).unwrap().is_none());
        assert!(store.window(result(0), 0, 10, None).unwrap().is_none());
        // The release is consumed: a later create for the same id works again.
        assert!(store.create(TAB, 1, result(0)).unwrap().is_some());
    }

    #[test]
    fn the_early_release_memory_is_bounded() {
        let store = ResultStore::default();
        for statement in 0..=u32::try_from(RELEASED_MEMORY).unwrap() {
            store.release(result(statement));
        }
        assert!(store.create(TAB, 1, result(0)).unwrap().is_some());
    }

    fn described(store: &ResultStore, id: ResultId) -> CancellationToken {
        store.describe(
            id,
            ResultSource {
                columns: Vec::new(),
                kind: dbased_commands::DatabaseKind::Sqlite,
                dialect: None,
                origin: Origin::Query(Default::default()),
            },
        );
        store.copy_source(id).unwrap().unwrap().token
    }

    #[test]
    fn releasing_or_reloading_a_result_cancels_its_copies() {
        let store = ResultStore::default();
        for statement in 0..3 {
            store.create(TAB, 1, result(statement)).unwrap();
        }
        assert!(store.copy_source(result(0)).unwrap().is_none());

        let reloaded = described(&store, result(0));
        store.cancel_copies(result(0));
        assert!(reloaded.is_cancelled());
        let after = store.copy_source(result(0)).unwrap().unwrap().token;
        assert!(!after.is_cancelled());

        store.release(result(0));
        assert!(after.is_cancelled());
        let closed = described(&store, result(1));
        let other = described(&store, result(2));
        other.cancel();
        assert!(!closed.is_cancelled());
        store.release_tab(TAB, 1);
        assert!(closed.is_cancelled());
    }

    #[test]
    fn an_old_actor_generation_cannot_release_a_reused_tab() {
        let store = ResultStore::default();
        store.create(TAB, 1, result(0)).unwrap();
        store.create(TAB, 2, result(1)).unwrap();
        store.release_tab(TAB, 1);
        assert!(store.window(result(0), 0, 10, None).unwrap().is_none());
        assert!(store.window(result(1), 0, 10, None).unwrap().is_some());
        store.release_tab(TAB, 2);
        assert!(store.window(result(1), 0, 10, None).unwrap().is_none());
    }
}
