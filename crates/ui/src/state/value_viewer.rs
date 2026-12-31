//! What every grid shares about the value viewer (docs/PROJECT.md 23.1, 23.5): whether it is
//! open, how wide it is, and the saves not yet answered.

use std::collections::HashMap;
use std::path::PathBuf;

use dbased_commands::{ErrorInfo, RequestId};
use gpui::Context;

use super::UiState;

/// The width before the user drags it.
pub const VIEWER_WIDTH: f32 = 360.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveKind {
    File,
    /// A copy for the system's application.
    Opened,
}

/// What the last save did, until dismissed.
#[derive(Debug, Clone, PartialEq)]
pub enum ValueNotice {
    Saved { path: PathBuf, bytes: u64 },
    Opened { path: PathBuf },
    Failed(ErrorInfo),
}

#[derive(Debug)]
pub struct ViewerState {
    pub open: bool,
    pub width: f32,
    pub notice: Option<ValueNotice>,
    saves: HashMap<RequestId, SaveKind>,
    to_open: Vec<PathBuf>,
}

impl Default for ViewerState {
    fn default() -> Self {
        Self {
            open: false,
            width: VIEWER_WIDTH,
            notice: None,
            saves: HashMap::new(),
            to_open: Vec::new(),
        }
    }
}

impl ViewerState {
    pub fn saving(&mut self, request: RequestId, kind: SaveKind) {
        self.saves.insert(request, kind);
        self.notice = None;
    }

    pub fn saved(&mut self, request: RequestId, path: PathBuf, bytes: u64) {
        let Some(kind) = self.saves.remove(&request) else {
            return;
        };
        self.notice = Some(match kind {
            SaveKind::File => ValueNotice::Saved { path, bytes },
            SaveKind::Opened => {
                self.to_open.push(path.clone());
                ValueNotice::Opened { path }
            }
        });
    }

    /// Whether the failed request was a save.
    pub fn failed(&mut self, request: RequestId, error: &ErrorInfo) -> bool {
        let was_save = self.saves.remove(&request).is_some();
        if was_save {
            self.notice = Some(ValueNotice::Failed(error.clone()));
        }
        was_save
    }

    /// The copies waiting to be handed to the system's application.
    pub fn take_to_open(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.to_open)
    }
}

impl UiState {
    pub fn open_value_viewer(&mut self, cx: &mut Context<Self>) {
        if !self.viewer.open {
            self.toggle_value_viewer(cx);
        }
    }

    pub fn toggle_value_viewer(&mut self, cx: &mut Context<Self>) {
        self.viewer.open = !self.viewer.open;
        self.viewer.notice = None;
        cx.notify();
    }
}
