//! Fake session: the last one saved stays in memory, for a second UI in the same test.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::{FakeCore, failed};
use crate::{
    ErrorKind, Event, RequestId, RestoredSession, SavedTabId, SavedText, SessionLayout,
    StorageProblem,
};

pub(super) struct SessionState {
    saving: bool,
    refuses: bool,
    layout: SessionLayout,
    texts: BTreeMap<SavedTabId, Arc<str>>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            saving: true,
            refuses: false,
            layout: SessionLayout::default(),
            texts: BTreeMap::new(),
        }
    }
}

impl FakeCore {
    /// Refuses every `SaveSession`, as a full disk would.
    pub fn with_failing_session() -> Self {
        let mut core = Self::new();
        core.session.refuses = true;
        core
    }

    /// What the next start would be handed.
    pub fn saved_session(&self) -> RestoredSession {
        let texts = self
            .session
            .texts
            .iter()
            .map(|(tab, text)| SavedText {
                tab: *tab,
                text: text.clone(),
            })
            .collect();
        RestoredSession {
            layout: self.session.layout.clone(),
            texts,
            notices: Vec::new(),
            saving: self.session.saving,
        }
    }

    pub(super) fn save_session(
        &mut self,
        request: RequestId,
        layout: SessionLayout,
        texts: Vec<SavedText>,
    ) -> Vec<Event> {
        if self.session.refuses {
            return vec![failed(
                request,
                ErrorKind::SessionStorage(StorageProblem::DiskFull),
                "storage failure: cannot save the session",
            )];
        }
        if !self.session.saving {
            let message = "saving the session is turned off";
            return vec![failed(request, ErrorKind::Configuration, message)];
        }
        for text in texts {
            self.session.texts.insert(text.tab, text.text);
        }
        let complete = layout
            .editors()
            .all(|editor| self.session.texts.contains_key(&editor.id));
        if !complete {
            let message = "the layout names a text that was never sent";
            return vec![failed(request, ErrorKind::Internal, message)];
        }
        self.session
            .texts
            .retain(|tab, _| layout.editors().any(|editor| editor.id == *tab));
        self.session.layout = layout;
        vec![Event::RequestCompleted { request }]
    }

    pub(super) fn set_session_saving(&mut self, request: RequestId, enabled: bool) -> Vec<Event> {
        self.session.saving = enabled;
        if !enabled {
            self.session.layout = SessionLayout::default();
            self.session.texts.clear();
        }
        vec![Event::RequestCompleted { request }]
    }
}
