//! The Query History's requests (docs/PROJECT.md 20.6), numbered like every other.

use dbased_commands::{Command, ErrorInfo, HistoryPage, RequestId, SavedConnection};

use super::UiState;
use crate::state::history::HistoryChange;

impl UiState {
    /// A dialog that just opened asks for the newest entries.
    pub fn open_history(&mut self) -> Vec<Command> {
        self.history.open();
        self.search_history()
    }

    /// The first page of what the dialog asks for now.
    pub fn search_history(&mut self) -> Vec<Command> {
        let request = self.ids.request();
        self.history.first_page(request).into_iter().collect()
    }

    pub fn ask_history(&mut self, text: &str) -> Vec<Command> {
        if !self.history.ask(text) {
            return Vec::new();
        }
        self.search_history()
    }

    pub fn filter_history(&mut self, connection: Option<SavedConnection>) -> Vec<Command> {
        if !self.history.filter(connection) {
            return Vec::new();
        }
        self.search_history()
    }

    pub fn load_more_history(&mut self) -> Vec<Command> {
        let request = self.ids.request();
        self.history.next_page(request).into_iter().collect()
    }

    pub fn delete_history_entry(&mut self) -> Vec<Command> {
        let request = self.ids.request();
        let mut commands: Vec<Command> =
            self.history.delete_selected(request).into_iter().collect();
        if self.history.ran_out() {
            commands.extend(self.load_more_history());
        }
        commands
    }

    pub fn clear_history(&mut self) -> Vec<Command> {
        let request = self.ids.request();
        vec![self.history.clear(request)]
    }

    pub fn set_history_keeping(&mut self, enabled: bool) -> Vec<Command> {
        let request = self.ids.request();
        vec![self.history.change_keeping(request, enabled)]
    }

    pub(super) fn history_loaded(&mut self, request: RequestId, page: HistoryPage) -> Vec<Command> {
        if self.history.loaded(request, page) {
            return self.search_history();
        }
        Vec::new()
    }

    /// `None` when `request` was not the history's.
    pub(super) fn history_completed(&mut self, request: RequestId) -> Option<Vec<Command>> {
        self.history.completed(request)?;
        Some(Vec::new())
    }

    /// `None` when `request` was not the history's.
    pub(super) fn history_failed(
        &mut self,
        request: RequestId,
        error: &ErrorInfo,
    ) -> Option<Vec<Command>> {
        if let Some(again) = self.history.search_failed(request, error) {
            return Some(if again {
                self.search_history()
            } else {
                Vec::new()
            });
        }
        match self.history.change_failed(request, error)? {
            // @NOTE: the entry taken off the list is still there.
            HistoryChange::Delete => Some(self.search_history()),
            HistoryChange::Keeping(_) if self.history.leftover().is_none() => {
                let reason = crate::i18n::error_message(error);
                self.show_notice(tr!("settings.not_saved", error = reason));
                Some(Vec::new())
            }
            HistoryChange::Clear | HistoryChange::Keeping(_) => Some(Vec::new()),
        }
    }
}
