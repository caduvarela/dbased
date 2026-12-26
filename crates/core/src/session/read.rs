//! Reading a claimed directory. Damage never blocks startup and nothing is deleted: what cannot
//! be understood is renamed, or the whole directory is left as it is.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use dbased_commands::{SavedEditor, SavedTab, SavedTabId, SessionLayout, SessionNotice};

use super::directory::SessionDirectory;
use super::format;
use crate::files::with_suffix;

/// What a directory holds.
#[derive(Default)]
pub(super) struct Found {
    pub(super) layout: SessionLayout,
    /// The text of every editor the layout names.
    pub(super) texts: BTreeMap<u64, String>,
    pub(super) notices: Vec<SessionNotice>,
    /// Ids whose file must be written, being missing or set aside.
    pub(super) to_write: BTreeSet<u64>,
    /// Whether the list on disk no longer says what `layout` does.
    pub(super) changed: bool,
}

/// The path that could not be read or must not be touched.
type Untouched = PathBuf;

pub(super) fn read(directory: &mut SessionDirectory) -> Result<Found, Untouched> {
    let mut found = Found::default();
    read_list(directory, &mut found)?;

    let listed: Vec<u64> = found.layout.editors().map(|editor| editor.id.0).collect();
    for tab in &listed {
        read_text(directory, &mut found, *tab)?;
    }
    let present = directory
        .text_ids()
        .map_err(|_| directory.path().to_path_buf())?;
    for tab in present.difference(&listed.iter().copied().collect()) {
        recover(directory, &mut found, *tab)?;
    }
    directory.known = present
        .into_iter()
        .filter(|tab| found.texts.contains_key(tab) && !found.to_write.contains(tab))
        .collect();
    Ok(found)
}

fn read_list(directory: &SessionDirectory, found: &mut Found) -> Result<(), Untouched> {
    let path = directory.list_path();
    let list = match fs::read(&path) {
        Ok(list) => list,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(path),
    };
    match format::decode(&list) {
        Ok(layout) => found.layout = layout,
        Err(format::Unreadable::Newer) => return Err(path),
        Err(format::Unreadable::Damaged) => {
            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs());
            let wanted = path.with_file_name(format!("session.broken-{time}.json"));
            let kept_as = set_aside(&path, wanted).map_err(|_| path.clone())?;
            found
                .notices
                .push(SessionNotice::ListUnreadable { kept_as });
            found.changed = true;
        }
    }
    Ok(())
}

/// Renames without ever replacing an earlier copy.
fn set_aside(path: &Path, wanted: PathBuf) -> io::Result<PathBuf> {
    let mut kept_as = wanted.clone();
    let mut copy = 1;
    while kept_as.exists() {
        copy += 1;
        kept_as = with_suffix(&wanted, &format!(".{copy}"));
    }
    fs::rename(path, &kept_as)?;
    Ok(kept_as)
}

/// A missing or undecodable text opens empty, with a notice.
fn read_text(directory: &SessionDirectory, found: &mut Found, tab: u64) -> Result<(), Untouched> {
    let path = directory.text_path(tab);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            found.notices.push(SessionNotice::TextMissing {
                tab: SavedTabId(tab),
            });
            found.texts.insert(tab, String::new());
            found.to_write.insert(tab);
            return Ok(());
        }
        Err(_) => return Err(path),
    };
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => {
            let wanted = with_suffix(&path, ".broken");
            let kept_as = set_aside(&path, wanted).map_err(|_| path.clone())?;
            found.notices.push(SessionNotice::TextUnreadable {
                tab: SavedTabId(tab),
                kept_as,
            });
            found.to_write.insert(tab);
            String::new()
        }
    };
    found.texts.insert(tab, text);
    Ok(())
}

/// A text no list names, left by a crash between the two writes.
fn recover(directory: &SessionDirectory, found: &mut Found, tab: u64) -> Result<(), Untouched> {
    read_text(directory, found, tab)?;
    let is_blank = found.texts.get(&tab).is_some_and(String::is_empty);
    if is_blank && !found.to_write.contains(&tab) {
        found.texts.remove(&tab);
        return Ok(());
    }
    let highest = found.layout.editors().map(|editor| editor.number).max();
    found.layout.tabs.push(SavedTab::Editor(SavedEditor {
        id: SavedTabId(tab),
        connection: None,
        number: highest.unwrap_or(0) + 1,
        anchor: 0,
        cursor: 0,
        scroll: (0.0, 0.0),
    }));
    found.notices.push(SessionNotice::Recovered {
        tab: SavedTabId(tab),
    });
    found.changed = true;
    Ok(())
}
