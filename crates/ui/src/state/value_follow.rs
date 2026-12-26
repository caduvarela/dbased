//! Which cell the value viewer asks for, and when (docs/PROJECT.md 23.4): a short wait after
//! the last move, one request at a time, and answers for cells already left are dropped.

use dbased_commands::{EditValue, RequestId, ResultId};

use super::RowRef;

/// What a shown value belongs to. Any difference asks again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellKey {
    pub result: ResultId,
    pub row: RowRef,
    pub column: u32,
    /// The staged value of a browse cell, which needs no request.
    pub staged: Option<EditValue>,
    /// How often the buffer was reloaded.
    pub reloads: u64,
}

#[derive(Debug, Default)]
pub struct ValueFollow {
    wanted: Option<CellKey>,
    /// The wait after the last change is over.
    waited: bool,
    in_flight: Option<(RequestId, CellKey)>,
    /// The cell whose answer was taken.
    loaded: Option<CellKey>,
}

impl ValueFollow {
    pub fn wanted(&self) -> Option<&CellKey> {
        self.wanted.as_ref()
    }

    /// Whether what is on screen belongs to another cell than the active one.
    pub fn is_behind(&self) -> bool {
        self.wanted != self.loaded
    }

    /// Notes the active cell; `true` when it is another one, which starts the wait again.
    pub fn want(&mut self, key: Option<CellKey>) -> bool {
        if key == self.wanted {
            return false;
        }
        self.wanted = key;
        self.waited = false;
        true
    }

    /// The wait is over: the cell to load now, if one is to be.
    pub fn wait_over(&mut self) -> Option<CellKey> {
        self.waited = true;
        self.next()
    }

    pub fn sent(&mut self, request: RequestId, key: CellKey) {
        self.in_flight = Some((request, key));
    }

    /// The cell was loaded without a request.
    pub fn took(&mut self, key: CellKey) {
        self.loaded = Some(key);
    }

    /// Takes an answer. `None` when the request is not the one in flight; `Some(true)` when it
    /// is still for the active cell.
    pub fn answered(&mut self, request: RequestId) -> Option<bool> {
        if self
            .in_flight
            .as_ref()
            .is_none_or(|(sent, _)| *sent != request)
        {
            return None;
        }
        let (_, key) = self.in_flight.take()?;
        let current = self.wanted.as_ref() == Some(&key);
        if current {
            self.loaded = Some(key);
        }
        Some(current)
    }

    /// The newer cell that waited for the request in flight.
    pub fn next(&self) -> Option<CellKey> {
        if !self.waited || self.in_flight.is_some() || self.wanted == self.loaded {
            return None;
        }
        self.wanted.clone()
    }

    /// Asks for the same cell again, such as with a higher limit.
    pub fn reload(&mut self) -> Option<CellKey> {
        self.loaded = None;
        self.wait_over()
    }
}

#[cfg(test)]
mod tests {
    use dbased_commands::RequestId;

    use super::*;

    fn key(row: u64) -> CellKey {
        CellKey {
            result: ResultId {
                request: RequestId(1),
                statement: 0,
            },
            row: RowRef::Loaded(row),
            column: 0,
            staged: None,
            reloads: 0,
        }
    }

    #[test]
    fn a_newer_cell_waits_for_the_one_request_in_flight() {
        let mut follow = ValueFollow::default();
        assert!(follow.want(Some(key(0))));
        assert_eq!(follow.wait_over(), Some(key(0)));
        follow.sent(RequestId(2), key(0));

        follow.want(Some(key(1)));
        assert_eq!(follow.wait_over(), None);
        assert_eq!(follow.answered(RequestId(9)), None);
        assert_eq!(follow.answered(RequestId(2)), Some(false));

        assert_eq!(follow.next(), Some(key(1)));
    }

    #[test]
    fn a_loaded_cell_is_not_asked_again_unless_reloaded() {
        let mut follow = ValueFollow::default();
        follow.want(Some(key(0)));
        follow.wait_over();
        follow.sent(RequestId(2), key(0));
        assert_eq!(follow.answered(RequestId(2)), Some(true));

        assert!(!follow.is_behind());
        assert!(!follow.want(Some(key(0))));
        assert_eq!(follow.next(), None);
        assert_eq!(follow.reload(), Some(key(0)));
    }

    #[test]
    fn nothing_is_asked_without_a_cell_or_before_the_wait_is_over() {
        let mut follow = ValueFollow::default();
        follow.want(Some(key(0)));
        assert_eq!(follow.next(), None);
        follow.want(None);
        assert_eq!(follow.wait_over(), None);
    }
}
