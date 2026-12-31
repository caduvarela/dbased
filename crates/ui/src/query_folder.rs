//! Where saved queries go when the settings name no folder (docs/PROJECT.md 32.7):
//! `DBased` in the user's documents.

use std::path::{Path, PathBuf};

const FOLDER: &str = "DBased";

pub fn default_query_folder() -> Option<PathBuf> {
    let home = std::env::home_dir().filter(|home| home.is_absolute())?;
    Some(documents_folder(&home, user_dirs(&home).as_deref()).join(FOLDER))
}

/// The list Linux desktops keep of the user's folders, which may be named in their language.
fn user_dirs(home: &Path) -> Option<String> {
    if !cfg!(any(target_os = "linux", target_os = "freebsd")) {
        return None;
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    std::fs::read_to_string(config.join("user-dirs.dirs")).ok()
}

// @NOTE: on Windows a Documents folder moved elsewhere, as OneDrive does, is not followed:
// asking the system for it takes a library the app does not have.
fn documents_folder(home: &Path, user_dirs: Option<&str>) -> PathBuf {
    let named = user_dirs.and_then(|list| {
        let line = list
            .lines()
            .filter_map(|line| line.trim().strip_prefix("XDG_DOCUMENTS_DIR="))
            .next_back()?;
        let value = line.strip_prefix('"')?.strip_suffix('"')?;
        match value.strip_prefix("$HOME/") {
            // @NOTE: "$HOME/" is how a desktop says there is no such folder.
            Some(rest) => (!rest.is_empty()).then(|| home.join(rest)),
            None => Some(PathBuf::from(value)).filter(|path| path.is_absolute()),
        }
    });
    named.unwrap_or_else(|| home.join("Documents"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn documents_follow_the_desktops_list_and_else_the_usual_name() {
        let home = Path::new("/home/ana");
        let table = [
            (None, "/home/ana/Documents"),
            (
                Some("XDG_DOCUMENTS_DIR=\"$HOME/Documentos\"\n"),
                "/home/ana/Documentos",
            ),
            (Some("XDG_DOCUMENTS_DIR=\"/data/docs\""), "/data/docs"),
            (Some("XDG_DOCUMENTS_DIR=\"$HOME/\""), "/home/ana/Documents"),
            (Some("XDG_DOCUMENTS_DIR=\"docs\""), "/home/ana/Documents"),
            (Some("# XDG_DOCUMENTS_DIR=\"/x\""), "/home/ana/Documents"),
        ];
        for (list, expected) in table {
            assert_eq!(
                documents_folder(home, list),
                Path::new(expected),
                "{list:?}"
            );
        }
    }
}
