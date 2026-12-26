//! When a save is due (docs/PROJECT.md 18.3).

use std::time::{Duration, Instant};

/// How long typing, or a change to the tabs, must pause.
const EDIT_PAUSE: Duration = Duration::from_millis(500);
/// How long typing without a pause may go unsaved.
const EDIT_LIMIT: Duration = Duration::from_secs(2);
const LARGE_EDIT_LIMIT: Duration = Duration::from_secs(10);
/// How long after the last cursor, scroll, size or window change.
const VIEW_PAUSE: Duration = Duration::from_secs(5);
/// How long after a failed save, when nothing else changes.
const RETRY_PAUSE: Duration = Duration::from_secs(30);
/// How long after finding the Core's channel full.
const BUSY_PAUSE: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Typed or pasted text; `large` when the text is over `LARGE_TEXT`.
    Text { large: bool },
    /// Tabs opened, closed, moved, rebound or switched; folders.
    Structure,
    /// Cursor, scroll, sizes, expansion or window.
    View,
}

#[derive(Debug, Clone, Copy)]
struct Edits {
    since: Instant,
    last: Instant,
    limit: Duration,
}

#[derive(Debug, Default)]
pub struct SaveSchedule {
    edits: Option<Edits>,
    view: Option<Instant>,
    at_once: Option<Instant>,
    retry: Option<Instant>,
}

impl SaveSchedule {
    pub fn mark(&mut self, change: Change, now: Instant) {
        let large = match change {
            Change::View => {
                self.view = Some(now);
                return;
            }
            Change::Structure => false,
            Change::Text { large } => large,
        };
        let limit = if large { LARGE_EDIT_LIMIT } else { EDIT_LIMIT };
        let since = self.edits.map_or(now, |edits| edits.since);
        let limit = self.edits.map_or(limit, |edits| edits.limit.max(limit));
        self.edits = Some(Edits {
            since,
            last: now,
            limit,
        });
    }

    /// Losing the window's focus, quitting and turning saving on.
    pub fn mark_at_once(&mut self, now: Instant) {
        self.at_once = Some(now);
    }

    /// Makes what is waiting due at once; does nothing when nothing is.
    pub fn flush(&mut self, now: Instant) {
        if self.due().is_some() {
            self.mark_at_once(now);
        }
    }

    pub fn due(&self) -> Option<Instant> {
        let edits = self
            .edits
            .map(|edits| (edits.last + EDIT_PAUSE).min(edits.since + edits.limit));
        let view = self.view.map(|last| last + VIEW_PAUSE);
        [edits, view, self.at_once, self.retry]
            .into_iter()
            .flatten()
            .min()
    }

    /// Everything waiting is going into a save.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn succeeded(&mut self) {
        self.retry = None;
    }

    pub fn failed(&mut self, now: Instant) {
        self.retry = Some(now + RETRY_PAUSE);
    }

    pub fn busy(&mut self, now: Instant) {
        self.retry = Some(now + BUSY_PAUSE);
    }
}
