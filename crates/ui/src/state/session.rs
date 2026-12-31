//! What the session save has to do (docs/PROJECT.md 18.3), free of GPUI: what changed, when
//! it is due, which texts go along and what the Core already holds. The view layer owns the
//! clock, the timer and the texts.

mod schedule;
#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeSet, HashSet},
    sync::Arc,
    time::Instant,
};

use dbased_commands::{
    LimitKey, Limits, RequestId, SavedEditor, SavedPane, SavedSide, SavedTab, SavedTabId,
    SessionLayout, StorageProblem,
};

pub use schedule::{Change, SaveSchedule};

/// Above this a text is saved less often while it is being typed.
pub const LARGE_TEXT: usize = 1024 * 1024;

/// A closed editor tab that can come back, with its text.
#[derive(Debug, Clone, PartialEq)]
pub struct ClosedTab {
    pub editor: SavedEditor,
    pub text: Arc<str>,
}

/// What to put in the save for one tab's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextToSend {
    Whole,
    /// Too long to save and never sent: the Core must still have a text for it.
    Empty,
    /// Too long to save: the Core keeps the last version it was given.
    Nothing,
}

/// One save: the layout and the tabs whose text goes with it.
#[derive(Debug, Clone, PartialEq)]
pub struct SavePlan {
    pub layout: SessionLayout,
    pub texts: Vec<SavedTabId>,
}

#[derive(Debug)]
struct InFlight {
    request: RequestId,
    plan: SavePlan,
}

/// Why the text is not reaching the disk, kept as data so it is told in the current language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveFailure {
    Storage(StorageProblem),
    CoreNotResponding,
    CoreUnavailable,
    Internal,
}

#[derive(Debug, Default)]
pub struct SessionTracker {
    saving: bool,
    pub schedule: SaveSchedule,
    /// The tabs the Core has a text for.
    held: HashSet<SavedTabId>,
    changed: BTreeSet<SavedTabId>,
    saved: Option<SessionLayout>,
    observed: SessionLayout,
    in_flight: Option<InFlight>,
    /// Why the last save failed, until one works.
    failure: Option<SaveFailure>,
    closed: Vec<ClosedTab>,
    /// `closed_tabs` and `saved_tab_mb`.
    limits: Limits,
}

impl SessionTracker {
    /// `restored` is what the Core read at the start; without it nothing is held.
    pub fn new(saving: bool) -> Self {
        Self {
            saving,
            ..Self::default()
        }
    }

    /// The Core read `layout` and a text for each of `held`, so only changes are sent.
    pub fn restored(&mut self, layout: SessionLayout, held: impl IntoIterator<Item = SavedTabId>) {
        self.held = held.into_iter().collect();
        self.observed = layout.clone();
        self.saved = Some(layout);
    }

    /// What the window shows right after restoring, the base for later comparisons.
    pub fn restored_view(&mut self, shown: SessionLayout) {
        self.observed = shown;
    }

    pub fn saving(&self) -> bool {
        self.saving
    }

    pub fn failure(&self) -> Option<SaveFailure> {
        self.failure
    }

    /// The Core said at the start that nothing can be saved.
    pub fn fail_from_the_start(&mut self, reason: SaveFailure) {
        self.failure = Some(reason);
    }

    pub fn answers(&self, request: RequestId) -> bool {
        self.in_flight
            .as_ref()
            .is_some_and(|in_flight| in_flight.request == request)
    }

    /// The text of `tab` was edited and is `length` bytes long now.
    pub fn text_changed(&mut self, tab: SavedTabId, length: usize, now: Instant) {
        self.changed.insert(tab);
        if self.saving {
            let large = length > LARGE_TEXT;
            self.schedule.mark(Change::Text { large }, now);
        }
    }

    /// Compares what would be saved now with what was last seen and marks the difference.
    pub fn observe(&mut self, layout: SessionLayout, now: Instant) {
        if layout == self.observed {
            return;
        }
        let change = if without_views(&layout) == without_views(&self.observed) {
            Change::View
        } else {
            Change::Structure
        };
        self.observed = layout;
        if self.saving {
            self.schedule.mark(change, now);
        }
    }

    /// When the next save should run; never while one is in flight.
    pub fn due(&self) -> Option<Instant> {
        if !self.saving || self.in_flight.is_some() {
            return None;
        }
        self.schedule.due()
    }

    /// What to save now, if anything differs from what the Core holds.
    pub fn plan(&mut self, layout: SessionLayout) -> Option<SavePlan> {
        self.schedule.clear();
        let texts = self.texts_for(&layout, &[]);
        let unchanged = texts.is_empty() && self.saved.as_ref() == Some(&layout);
        (!unchanged && self.saving).then_some(SavePlan { layout, texts })
    }

    /// The last save before quitting. It repeats the texts of the one in flight, whose outcome
    /// is not known yet.
    pub fn last_plan(&mut self, layout: SessionLayout) -> Option<SavePlan> {
        let unanswered = self.in_flight.take();
        let was_in_flight = unanswered.is_some();
        let unanswered = unanswered.map_or_else(Vec::new, |in_flight| in_flight.plan.texts);
        self.schedule.clear();
        let texts = self.texts_for(&layout, &unanswered);
        let unchanged = texts.is_empty()
            && !was_in_flight
            && self.failure.is_none()
            && self.saved.as_ref() == Some(&layout);
        (!unchanged && self.saving).then_some(SavePlan { layout, texts })
    }

    fn texts_for(&self, layout: &SessionLayout, unanswered: &[SavedTabId]) -> Vec<SavedTabId> {
        let named: BTreeSet<SavedTabId> = layout.editors().map(|editor| editor.id).collect();
        named
            .into_iter()
            .filter(|tab| {
                self.changed.contains(tab) || !self.held.contains(tab) || unanswered.contains(tab)
            })
            .collect()
    }

    /// What to send as the text of `tab`, which is `length` bytes long.
    pub fn text_to_send(&self, tab: SavedTabId, length: usize) -> TextToSend {
        if length <= self.limits.saved_tab_bytes() {
            TextToSend::Whole
        } else if self.held.contains(&tab) {
            TextToSend::Nothing
        } else {
            TextToSend::Empty
        }
    }

    pub fn started(&mut self, request: RequestId, plan: SavePlan) {
        for tab in &plan.texts {
            self.changed.remove(tab);
        }
        self.in_flight = Some(InFlight { request, plan });
    }

    pub fn completed(&mut self, request: RequestId) -> bool {
        let Some(in_flight) = self.take(request) else {
            return false;
        };
        self.held.extend(in_flight.plan.texts);
        self.saved = Some(in_flight.plan.layout);
        self.failure = None;
        self.schedule.succeeded();
        true
    }

    pub fn failed(&mut self, request: RequestId, reason: SaveFailure, now: Instant) -> bool {
        let Some(in_flight) = self.take(request) else {
            return false;
        };
        self.changed.extend(in_flight.plan.texts);
        self.failure = Some(reason);
        self.schedule.failed(now);
        true
    }

    /// The Core holds less than we thought, so every text is sent again.
    pub fn forget_what_is_held(&mut self) {
        self.held.clear();
    }

    /// The command could not be handed to the Core; try again shortly.
    pub fn not_sent(&mut self, request: RequestId, now: Instant) {
        if let Some(in_flight) = self.take(request) {
            self.changed.extend(in_flight.plan.texts);
            self.schedule.busy(now);
        }
    }

    fn take(&mut self, request: RequestId) -> Option<InFlight> {
        if !self.answers(request) {
            return None;
        }
        self.in_flight.take()
    }

    /// Turning it off forgets what was saved, which the Core deletes; turning it on sends
    /// everything again.
    pub fn set_saving(&mut self, enabled: bool, now: Instant) {
        if self.saving == enabled {
            return;
        }
        self.saving = enabled;
        self.held.clear();
        self.saved = None;
        self.failure = None;
        self.in_flight = None;
        self.schedule.clear();
        if enabled {
            self.schedule.mark_at_once(now);
        }
    }

    pub fn set_limits(&mut self, limits: Limits) {
        self.limits = limits;
        self.closed.truncate(limits.count(LimitKey::ClosedTabs));
    }

    /// Keeps a closed tab that had text, newest first.
    pub fn close(&mut self, closed: ClosedTab) {
        if closed.text.is_empty() {
            return;
        }
        self.closed.insert(0, closed);
        self.closed
            .truncate(self.limits.count(LimitKey::ClosedTabs));
    }

    pub fn closed(&self) -> &[ClosedTab] {
        &self.closed
    }

    pub fn reopen(&mut self) -> Option<ClosedTab> {
        (!self.closed.is_empty()).then(|| self.closed.remove(0))
    }
}

/// The layout without what moves as the user looks around, which is saved less often.
fn without_views(layout: &SessionLayout) -> SessionLayout {
    let still = |editor: &SavedEditor| SavedEditor {
        anchor: 0,
        cursor: 0,
        scroll: (0.0, 0.0),
        ..editor.clone()
    };
    SessionLayout {
        tabs: layout
            .tabs
            .iter()
            .map(|tab| match tab {
                SavedTab::Editor(editor) => SavedTab::Editor(still(editor)),
                browse => browse.clone(),
            })
            .collect(),
        active: layout.active,
        panes: layout.panes.as_ref().map(without_shares),
        closed: layout.closed.iter().map(still).collect(),
        closed_folders: layout.closed_folders.clone(),
        viewer: layout.viewer,
        ..SessionLayout::default()
    }
}

/// The arrangement with the sizes left out: dragging a divider only moves the view.
fn without_shares(pane: &SavedPane) -> SavedPane {
    match pane {
        SavedPane::Split { direction, sides } => SavedPane::Split {
            direction: *direction,
            sides: sides
                .iter()
                .map(|side| SavedSide {
                    share: 0.0,
                    pane: without_shares(&side.pane),
                })
                .collect(),
        },
        group => group.clone(),
    }
}
