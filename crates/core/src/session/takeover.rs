//! Bringing the session back: ours, then what directories nobody holds were left with. Those
//! are second instances that have quit, and their files go only once ours hold the texts.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dbased_commands::{
    CLOSED_TAB_LIMIT, RestoredSession, SavedTab, SavedTabId, SavedText, SessionLayout,
    SessionNotice,
};

use super::directory::SessionDirectory;
use super::read::{self, Access, Found};

pub(super) fn numbered_directories(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut numbered: Vec<(u32, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let number = entry.file_name().to_str()?.parse().ok()?;
            Some((number, entry.path()))
        })
        .collect();
    numbered.sort();
    numbered.into_iter().map(|(_, path)| path).collect()
}

pub(super) fn restore(
    root: &Path,
    own: &mut SessionDirectory,
    mut found: Found,
    restored: &mut RestoredSession,
) {
    restored.notices.append(&mut found.notices);
    if (found.changed || !found.to_write.is_empty())
        && let Err(error) = own.save(&found.layout, &texts_to_write(&found))
    {
        restored.notices.push(SessionNotice::NotSaving {
            problem: super::problem(&error),
        });
    }
    for path in numbered_directories(root) {
        if path != own.path() {
            take_over(&path, own, &mut found, restored);
        }
    }
    hand_over(found, restored);
}

/// Shows what every directory nobody holds has, writing nothing.
pub(super) fn view(root: &Path, restored: &mut RestoredSession) {
    let mut all = Found::default();
    for path in numbered_directories(root) {
        let Some(mut directory) = SessionDirectory::view(&path) else {
            continue;
        };
        let theirs = match read::read(&mut directory, Access::ViewOnly) {
            Ok(theirs) => theirs,
            Err(path) => {
                restored.notices.push(SessionNotice::LeftUntouched { path });
                continue;
            }
        };
        let merged = merge(&all, theirs);
        add(&mut all, merged, restored);
    }
    hand_over(all, restored);
}

fn hand_over(found: Found, restored: &mut RestoredSession) {
    restored.layout = found.layout;
    restored.texts = found
        .texts
        .into_iter()
        .map(|(tab, text)| saved_text(tab, text.into()))
        .collect();
}

fn add(ours: &mut Found, merged: Merged, restored: &mut RestoredSession) {
    ours.layout = merged.layout;
    for text in merged.texts {
        ours.texts.insert(text.tab.0, text.text.to_string());
    }
    restored.notices.extend(merged.notices);
}

fn saved_text(tab: u64, text: Arc<str>) -> SavedText {
    SavedText {
        tab: SavedTabId(tab),
        text,
    }
}

fn texts_to_write(found: &Found) -> Vec<SavedText> {
    found
        .to_write
        .iter()
        .map(|tab| {
            let text = found.texts.get(tab).map_or("", String::as_str);
            saved_text(*tab, text.into())
        })
        .collect()
}

fn take_over(
    path: &Path,
    own: &mut SessionDirectory,
    ours: &mut Found,
    restored: &mut RestoredSession,
) {
    // @NOTE: a directory that cannot be claimed or read keeps what it has for a later start.
    let Ok(Some(mut other)) = SessionDirectory::claim(path) else {
        return;
    };
    let theirs = match read::read(&mut other, Access::Claimed) {
        Ok(theirs) => theirs,
        Err(path) => {
            restored.notices.push(SessionNotice::LeftUntouched { path });
            return;
        }
    };
    if theirs.layout.tabs.is_empty() && theirs.layout.closed.is_empty() {
        restored.notices.extend(theirs.notices);
        return;
    }
    let merged = merge(ours, theirs);
    if let Err(error) = own.save(&merged.layout, &merged.texts) {
        restored.notices.push(SessionNotice::NotSaving {
            problem: super::problem(&error),
        });
        return;
    }
    add(ours, merged, restored);
    // @NOTE: the list goes first, so a crash here brings a text back rather than losing it.
    fs::remove_file(other.list_path()).ok();
    for tab in &other.known {
        fs::remove_file(other.text_path(*tab)).ok();
    }
}

struct Merged {
    layout: SessionLayout,
    texts: Vec<SavedText>,
    notices: Vec<SessionNotice>,
}

/// Their tabs after ours, under ids that are free here.
fn merge(ours: &Found, theirs: Found) -> Merged {
    let highest = ours.layout.editors().map(|editor| editor.id.0).max();
    let offset = highest.unwrap_or(0);
    let renumbered = |tab: SavedTabId| SavedTabId(tab.0 + offset);

    let mut incoming = theirs.layout;
    let editors = incoming.tabs.iter_mut().filter_map(|tab| match tab {
        SavedTab::Editor(editor) => Some(editor),
        SavedTab::Browse { .. } => None,
    });
    for editor in editors.chain(&mut incoming.closed) {
        editor.id = renumbered(editor.id);
    }

    let is_fresh = ours.layout == SessionLayout::default();
    let mut layout = if is_fresh {
        incoming
    } else {
        let mut layout = ours.layout.clone();
        for tab in incoming.tabs {
            layout.push_tab(tab);
        }
        layout.closed.extend(incoming.closed);
        layout
    };
    layout.closed.truncate(CLOSED_TAB_LIMIT);

    let texts = layout
        .editors()
        .filter(|editor| editor.id.0 > offset)
        .map(|editor| {
            let text = theirs.texts.get(&(editor.id.0 - offset));
            saved_text(editor.id.0, text.map_or("", String::as_str).into())
        })
        .collect();
    let notices = theirs
        .notices
        .into_iter()
        .map(|notice| renumber_notice(notice, renumbered))
        .collect();
    Merged {
        layout,
        texts,
        notices,
    }
}

fn renumber_notice(
    notice: SessionNotice,
    renumbered: impl Fn(SavedTabId) -> SavedTabId,
) -> SessionNotice {
    match notice {
        SessionNotice::TextUnreadable { tab, kept_as } => SessionNotice::TextUnreadable {
            tab: renumbered(tab),
            kept_as,
        },
        SessionNotice::TextMissing { tab } => SessionNotice::TextMissing {
            tab: renumbered(tab),
        },
        SessionNotice::Recovered { tab } => SessionNotice::Recovered {
            tab: renumbered(tab),
        },
        other => other,
    }
}
