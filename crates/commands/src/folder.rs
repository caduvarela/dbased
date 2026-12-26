//! Explorer folders (docs/PROJECT.md Part 17). They mean nothing to a database.

use crate::FolderId;

/// The longest folder name, in characters.
pub const FOLDER_NAME_LIMIT: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderSummary {
    pub id: FolderId,
    pub name: String,
}

/// The name a folder is saved with, or why it cannot be. `others` are the names of the other
/// folders.
pub fn check_folder_name<'a>(
    name: &'a str,
    mut others: impl Iterator<Item = &'a str>,
) -> Result<&'a str, &'static str> {
    let name = name.trim();
    if name.is_empty() {
        return Err("the folder needs a name");
    }
    if name.chars().count() > FOLDER_NAME_LIMIT {
        return Err("the folder name is longer than 60 characters");
    }
    let wanted = name.to_lowercase();
    if others.any(|other| other.to_lowercase() == wanted) {
        return Err("a folder with that name already exists");
    }
    Ok(name)
}
