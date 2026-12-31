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

/// The smallest and largest share of a split one side may have.
pub const PANE_SHARES: std::ops::RangeInclusive<f32> = 0.05..=0.95;

/// How many splits and groups may be inside one another, the group counted.
pub const PANE_DEPTH_LIMIT: usize = 8;

// @NOTE: shares are computed and written as decimals, so a limit is not missed by a rounding.
const SHARE_TOLERANCE: f32 = 1e-4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitDirection {
    /// The sides are beside one another.
    Row,
    /// The sides are above one another.
    Column,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SavedSide {
    /// The part of the split's width or height, as a fraction of it.
    pub share: f32,
    pub pane: SavedPane,
}

/// How the open tabs are spread over the tab area (docs/PROJECT.md 33.7).
#[derive(Debug, Clone, PartialEq)]
pub enum SavedPane {
    Split {
        direction: SplitDirection,
        sides: Vec<SavedSide>,
    },
    Group {
        /// Indexes into `SessionLayout::tabs`.
        tabs: Vec<usize>,
        /// A position in `tabs`: the one on screen.
        active: usize,
    },
}

impl SavedPane {
    /// Whether this places each of `tab_count` tabs exactly once, within the limits.
    pub fn fits(&self, tab_count: usize) -> bool {
        let mut placed = vec![false; tab_count];
        self.places(&mut placed, 1) && placed.into_iter().all(|is_placed| is_placed)
    }

    fn places(&self, placed: &mut [bool], depth: usize) -> bool {
        if depth > PANE_DEPTH_LIMIT {
            return false;
        }
        match self {
            Self::Split { sides, .. } => {
                let allowed =
                    PANE_SHARES.start() - SHARE_TOLERANCE..=PANE_SHARES.end() + SHARE_TOLERANCE;
                !sides.is_empty()
                    && sides.iter().all(|side| {
                        allowed.contains(&side.share) && side.pane.places(placed, depth + 1)
                    })
            }
            Self::Group { tabs, active } => {
                *active < tabs.len()
                    && tabs.iter().all(|tab| {
                        placed
                            .get_mut(*tab)
                            .is_some_and(|is_placed| !std::mem::replace(is_placed, true))
                    })
            }
        }
    }

    /// Puts the tab at `index` at the end of the first group.
    pub fn add_tab(&mut self, index: usize) {
        match self {
            Self::Split { sides, .. } => {
                if let Some(first) = sides.first_mut() {
                    first.pane.add_tab(index);
                }
            }
            Self::Group { tabs, .. } => tabs.push(index),
        }
    }
}

/// Everything that is saved but the texts.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionLayout {
    pub tabs: Vec<SavedTab>,
    pub active: Option<usize>,
    /// `None` when all tabs are in one group.
    pub panes: Option<SavedPane>,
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
            panes: None,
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
    /// Adds a tab after the others, in the first group when they are split.
    pub fn push_tab(&mut self, tab: SavedTab) {
        if let Some(panes) = &mut self.panes {
            panes.add_tab(self.tabs.len());
        }
        self.tabs.push(tab);
    }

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
