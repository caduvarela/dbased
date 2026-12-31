use dbased_commands::{BrowseId, RequestId, SavedTabId, TabId};

/// Hands out the ids the UI owns (docs/PROJECT.md 11.1): one process-wide counter each.
#[derive(Debug, Default)]
pub struct IdAllocator {
    last_tab: u64,
    last_request: u64,
    last_browse: u64,
    last_saved_tab: u64,
}

impl IdAllocator {
    pub fn tab(&mut self) -> TabId {
        self.last_tab += 1;
        TabId(self.last_tab)
    }

    pub fn browse(&mut self) -> BrowseId {
        self.last_browse += 1;
        BrowseId(self.last_browse)
    }

    pub fn saved_tab(&mut self) -> SavedTabId {
        self.last_saved_tab += 1;
        SavedTabId(self.last_saved_tab)
    }

    /// Ids already used by a restored session, whose files must keep their names.
    pub fn reserve_saved_tab(&mut self, used: SavedTabId) {
        self.last_saved_tab = self.last_saved_tab.max(used.0);
    }

    /// The number the next request will take.
    pub fn next_request(&self) -> u64 {
        self.last_request + 1
    }

    pub fn request(&mut self) -> RequestId {
        self.last_request += 1;
        RequestId(self.last_request)
    }
}
