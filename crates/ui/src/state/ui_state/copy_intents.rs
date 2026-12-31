//! Asking the Core for the text of a selection (docs/PROJECT.md 22.6).

use dbased_commands::{Command, CopyFormat, CopyOutcome, CopySelection, RequestId, ResultId};

use super::UiState;
use crate::state::GridSelection;

impl UiState {
    pub fn start_copy(
        &mut self,
        result: ResultId,
        selection: GridSelection,
        asked: CopySelection,
        format: CopyFormat,
    ) -> (RequestId, Command) {
        let request = self.ids.request();
        let columns = asked.columns.len();
        self.copy.start(request, result, selection, format, columns);
        let command = Command::CopyRows {
            request,
            result,
            selection: asked,
            format,
        };
        (request, command)
    }

    /// Something newer goes to the clipboard: a copy still running must not overwrite it.
    pub fn drop_copy(&mut self) -> Option<Command> {
        let request = self.copy.forget()?;
        Some(Command::CancelCopy { request })
    }

    /// The text for the clipboard, unless a newer copy or a closed tab made the answer late.
    pub fn copy_answered(&mut self, request: RequestId, outcome: CopyOutcome) -> Option<String> {
        let result = self.copy.waited_result(request)?;
        if !self.shows_result(result) {
            self.copy.forget();
            return None;
        }
        self.copy.answered(request, outcome)
    }

    fn shows_result(&self, result: ResultId) -> bool {
        self.results.contains_key(&result)
            || self
                .browses
                .iter()
                .any(|browse| browse.result() == Some(result))
    }
}
