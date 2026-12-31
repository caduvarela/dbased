//! The order a tab's result is shown in (docs/PROJECT.md 32.5). The stored rows themselves are
//! moved, so that a window, a copy and a value read all follow without translating positions.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use dbased_commands::{ResultId, SortKey, Value, sorted_order};

use super::{Owner, ResultRows, ResultStore, poisoned};
use crate::CoreError;

/// Shared by a stored result and the threads that sort it.
#[derive(Default)]
pub(super) struct RowOrder {
    /// Moves on when the rows are replaced by those of a new run.
    epoch: AtomicU64,
    /// The newest request, so that an older one still waiting gives way.
    newest: AtomicU64,
    moved: Mutex<Moved>,
}

#[derive(Default)]
struct Moved {
    epoch: u64,
    /// Where each row stood when it arrived; rows past its end have not moved.
    arrived: Vec<u32>,
}

impl RowOrder {
    /// Called while the rows are locked for writing.
    pub(super) fn rows_replaced(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
    }
}

/// One request to reorder a result, to be run off the dispatcher.
pub(in crate::service) struct SortJob {
    store: ResultStore,
    result: ResultId,
    rows: ResultRows,
    order: Arc<RowOrder>,
    number: u64,
}

impl ResultStore {
    /// Only the result of a tab can be sorted: a browse is sorted by the server.
    pub(in crate::service) fn sort_job(
        &self,
        result: ResultId,
        sort: Option<SortKey>,
    ) -> Result<SortJob, CoreError> {
        let state = self.state.lock().map_err(|_| poisoned())?;
        let stored = state.results.get(&result);
        let stored = stored
            .filter(|stored| matches!(stored.owner, Owner::Tab { .. }))
            .ok_or(CoreError::UnknownResult)?;
        let columns = stored.source.as_ref().map(|source| source.columns.len());
        if sort.is_some_and(|key| columns.is_some_and(|count| key.column as usize >= count)) {
            return Err(CoreError::InvalidSelection(
                dbased_commands::CoreSentence::NoSuchCell.english(),
            ));
        }
        Ok(SortJob {
            store: self.clone(),
            result,
            rows: stored.rows.clone(),
            order: stored.order.clone(),
            number: stored.order.newest.fetch_add(1, Ordering::SeqCst) + 1,
        })
    }
}

impl SortJob {
    /// Moves the rows. A newer request, or a new run meanwhile, leaves them as they are.
    pub(in crate::service) fn run(self, sort: Option<SortKey>) -> Result<(), CoreError> {
        // @NOTE: held throughout, so that two sorts never compute over each other's moves.
        // Appends only add at the end, and the rows are only read-locked while comparing.
        let mut moved = self.order.moved.lock().map_err(|_| poisoned())?;
        if self.order.newest.load(Ordering::SeqCst) != self.number {
            return Ok(());
        }
        let by = sort.map(|key| (key.column as usize, key.direction));
        let (epoch, order) = {
            let rows = self.rows.read().map_err(|_| poisoned())?;
            let epoch = self.order.epoch.load(Ordering::SeqCst);
            if moved.epoch != epoch {
                *moved = Moved {
                    epoch,
                    arrived: Vec::new(),
                };
            }
            let known = moved.arrived.len() as u32;
            moved.arrived.extend(known..rows.len() as u32);
            (epoch, sorted_order(&rows, by, &moved.arrived))
        };
        // @NOTE: a copy reads by position, so it ends before the positions change.
        self.store.cancel_copies(self.result);
        let mut rows = self.rows.write().map_err(|_| poisoned())?;
        if self.order.epoch.load(Ordering::SeqCst) != epoch {
            return Ok(());
        }
        apply(&mut rows, &order);
        moved.arrived = order
            .iter()
            .filter_map(|position| moved.arrived.get(*position as usize).copied())
            .collect();
        Ok(())
    }
}

/// Puts the row at `order[place]` in `place`; rows past the end of `order` stay.
fn apply(rows: &mut Vec<Vec<Value>>, order: &[u32]) {
    let tail = rows.split_off(order.len().min(rows.len()));
    let mut head = std::mem::take(rows);
    rows.reserve(head.len() + tail.len());
    for position in order {
        if let Some(row) = head.get_mut(*position as usize) {
            rows.push(std::mem::take(row));
        }
    }
    rows.extend(tail);
}

#[cfg(test)]
mod tests {
    use dbased_commands::{RequestId, SortDirection, TabId};

    use super::*;

    const RESULT: ResultId = ResultId {
        request: RequestId(1),
        statement: 0,
    };

    fn stored(values: &[i64]) -> (ResultStore, ResultRows) {
        let store = ResultStore::default();
        let rows = store.create(TabId(1), 1, RESULT).unwrap().unwrap();
        push(&rows, values);
        (store, rows)
    }

    fn push(rows: &ResultRows, values: &[i64]) {
        let mut batch = values
            .iter()
            .map(|value| vec![Value::Int(*value)])
            .collect();
        super::super::append_rows(rows, &mut batch).unwrap();
    }

    fn shown(rows: &ResultRows) -> Vec<i64> {
        let rows = rows.read().unwrap();
        rows.iter()
            .map(|row| match row[0] {
                Value::Int(number) => number,
                _ => panic!("not a number"),
            })
            .collect()
    }

    fn sort(store: &ResultStore, direction: Option<SortDirection>) {
        let key = direction.map(|direction| SortKey {
            column: 0,
            direction,
        });
        store.sort_job(RESULT, key).unwrap().run(key).unwrap();
    }

    #[test]
    fn rows_loaded_later_join_the_order_and_no_sort_restores_the_arrival() {
        let (store, rows) = stored(&[3, 1, 2]);
        sort(&store, Some(SortDirection::Descending));
        assert_eq!(shown(&rows), [3, 2, 1]);

        push(&rows, &[5, 0]);
        sort(&store, Some(SortDirection::Ascending));
        assert_eq!(shown(&rows), [0, 1, 2, 3, 5]);

        sort(&store, None);
        assert_eq!(shown(&rows), [3, 1, 2, 5, 0]);
    }

    #[test]
    fn an_older_request_gives_way_to_a_newer_one() {
        let (store, rows) = stored(&[2, 3, 1]);
        let ascending = Some(SortKey {
            column: 0,
            direction: SortDirection::Ascending,
        });
        let older = store.sort_job(RESULT, ascending).unwrap();
        let newer = store.sort_job(RESULT, None).unwrap();

        newer.run(None).unwrap();
        older.run(ascending).unwrap();

        assert_eq!(shown(&rows), [2, 3, 1]);
    }
}
