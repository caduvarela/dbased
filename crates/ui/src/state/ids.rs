use dbased_commands::{BrowseId, RequestId, TabId};

/// Hands out the ids the UI owns (docs/PROJECT.md 11.1): one process-wide counter each.
#[derive(Debug, Default)]
pub struct IdAllocator {
    last_tab: u64,
    last_request: u64,
    last_browse: u64,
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

    pub fn request(&mut self) -> RequestId {
        self.last_request += 1;
        RequestId(self.last_request)
    }
}
