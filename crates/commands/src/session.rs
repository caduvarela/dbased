//! The saved session: what was open, so it is there again at the next start
//! (docs/PROJECT.md Part 18). The Core maps these to its own versioned files.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::{
    ConnectionId, FileStamp, FolderId, MetadataNode, SavedParameter, SavedTabId, TableName,
};

/// The text of one editor tab.
#[derive(Clone, PartialEq, Eq)]
pub struct SavedText {
    pub tab: SavedTabId,
    pub text: Arc<str>,
}

// @NOTE: SQL text can hold secrets, so only its length is ever printed.
impl fmt::Debug for SavedText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SavedText")
            .field("tab", &self.tab)
            .field("length", &self.text.len())
            .finish()
    }
}

/// Ids can be used again after a deletion, so a connection is matched by id and name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedConnection {
    pub id: ConnectionId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SavedEditor {
    pub id: SavedTabId,
    pub connection: Option<SavedConnection>,
    /// The `N` of "Query N".
    pub number: u64,
    /// The name the user gave the tab; without one a file's name, then "Query N".
    pub name: Option<String>,
    /// The file the text was saved to.
    pub file: Option<PathBuf>,
    /// What that file held when it was last written.
    pub file_stamp: Option<FileStamp>,
    /// Byte offsets into the text; `anchor` equals `cursor` without a selection.
    pub anchor: usize,
    pub cursor: usize,
    pub scroll: (f32, f32),
    /// The values the tab remembers, by name.
    pub parameters: Vec<SavedParameter>,
    /// Off: the tab runs its text as written. On for a new tab.
    pub asks_parameters: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SavedTab {
    Editor(SavedEditor),
    Browse {
        connection: SavedConnection,
        table: TableName,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SavedWindow {
    /// Left, top, width and height.
    pub bounds: Option<(f32, f32, f32, f32)>,
    pub maximized: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SavedPanel {
    /// Zero or less means the default size.
    pub size: f32,
    pub open: bool,
}

impl SavedPanel {
    pub const CLOSED: Self = Self {
        size: 0.0,
        open: false,
    };
}

/// What the explorer and the results are before anything was saved.
impl Default for SavedPanel {
    fn default() -> Self {
        Self {
            size: 0.0,
            open: true,
        }
    }
}

/// An explorer node that was expanded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedNode {
    pub connection: SavedConnection,
    pub node: MetadataNode,
}

/// Everything that is saved but the texts.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionLayout {
    pub tabs: Vec<SavedTab>,
    pub active: Option<usize>,
    /// Closed editor tabs, newest first, at most `CLOSED_TAB_LIMIT`.
    pub closed: Vec<SavedEditor>,
    pub window: SavedWindow,
    pub explorer: SavedPanel,
    pub results: SavedPanel,
    /// The value viewer beside the grids; closed unless the file says otherwise.
    pub viewer: SavedPanel,
    pub closed_folders: Vec<FolderId>,
    pub expanded: Vec<SavedNode>,
}

impl Default for SessionLayout {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active: None,
            closed: Vec::new(),
            window: SavedWindow::default(),
            explorer: SavedPanel::default(),
            results: SavedPanel::default(),
            viewer: SavedPanel::CLOSED,
            closed_folders: Vec::new(),
            expanded: Vec::new(),
        }
    }
}

pub const CLOSED_TAB_LIMIT: usize = 10;

impl SessionLayout {
    /// Every editor tab that has a text: the open ones, then the closed ones.
    pub fn editors(&self) -> impl Iterator<Item = &SavedEditor> {
        let open = self.tabs.iter().filter_map(|tab| match tab {
            SavedTab::Editor(editor) => Some(editor),
            SavedTab::Browse { .. } => None,
        });
        open.chain(&self.closed)
    }
}

/// Why the session cannot be read or written; the UI says it in the user's language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StorageProblem {
    DiskFull,
    PermissionDenied,
    ReadOnly,
    /// The system names no directory for saved state.
    NoDirectory,
    /// Anything else, with the system's error number when it gave one.
    Other {
        code: Option<i32>,
    },
}

/// Something of the last session that did not come back as it was; the UI translates it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionNotice {
    /// The list of tabs could not be read; each text returned as its own tab.
    ListUnreadable {
        kept_as: PathBuf,
    },
    /// A newer DBased wrote this session, or it could not be read at all: left untouched.
    LeftUntouched {
        path: PathBuf,
    },
    /// The tab opens empty; the file is kept under another name.
    TextUnreadable {
        tab: SavedTabId,
        kept_as: PathBuf,
    },
    TextMissing {
        tab: SavedTabId,
    },
    /// A text that no list named, returned as a tab of its own.
    Recovered {
        tab: SavedTabId,
    },
    /// Nothing can be saved.
    NotSaving {
        problem: StorageProblem,
    },
}

/// What `app` hands to the UI before the window opens.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RestoredSession {
    pub layout: SessionLayout,
    pub texts: Vec<SavedText>,
    pub notices: Vec<SessionNotice>,
    /// The `[session] restore` setting.
    pub saving: bool,
}
