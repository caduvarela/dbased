//! What each change of connections and folders does to the document (docs/PROJECT.md 17.1).
//! `position` orders siblings, and a move rewrites those of the destination.

use dbased_commands::CoreSentence;
use dbased_commands::{ConnectionId, FolderId, check_folder_name};
use toml_edit::DocumentMut;

use super::ConnectionChange;
use super::decode::{CONNECTIONS, Contents, FOLDERS, IDS, LAST_CONNECTION, Positioned};
use super::edit::{entry_of, put, put_in_table, remove_entry, write_connection};
use crate::CoreError;

pub(super) fn save_connection(
    document: &mut DocumentMut,
    contents: &Contents,
    change: &ConnectionChange,
) -> Result<ConnectionId, CoreError> {
    let highest = contents.highest_connection_id.max(change.highest_known_id);
    let id = change.id.unwrap_or(ConnectionId(highest + 1));
    let table = entry_of(document, CONNECTIONS, id.0)?;
    write_connection(
        table,
        &change.settings,
        change.password_saved,
        change.ssh_secret_saved,
    )?;
    if change.id.is_none() {
        record_last_id(document, id.0)?;
        place_new_connection(document, contents, id, change.folder)?;
    }
    Ok(id)
}

fn place_new_connection(
    document: &mut DocumentMut,
    contents: &Contents,
    id: ConnectionId,
    folder: Option<FolderId>,
) -> Result<(), CoreError> {
    check_folder(contents, folder)?;
    put_folder(document, id, folder)?;
    let siblings = siblings(contents, folder);
    // @NOTE: without positions the highest id already comes last.
    if siblings.iter().all(|sibling| sibling.position.is_none()) {
        return Ok(());
    }
    let mut order: Vec<ConnectionId> = siblings.iter().map(|sibling| sibling.value).collect();
    order.push(id);
    number(document, CONNECTIONS, order.iter().map(|id| id.0))
}

/// Never reuses an id, so it is recorded before its entry goes.
pub(super) fn delete_connection(
    document: &mut DocumentMut,
    contents: &Contents,
    id: ConnectionId,
) -> Result<(), CoreError> {
    record_last_id(document, contents.highest_connection_id.max(id.0))?;
    remove_entry(document, CONNECTIONS, id.0)
}

pub(super) fn save_folder(
    document: &mut DocumentMut,
    contents: &Contents,
    id: Option<FolderId>,
    name: &str,
) -> Result<(), CoreError> {
    if let Some(id) = id {
        check_folder(contents, Some(id))?;
    }
    let others = contents
        .folders
        .iter()
        .filter(|folder| Some(folder.value.id) != id);
    let name = check_folder_name(name, others.map(|folder| folder.value.name.as_str()))
        .map_err(|problem| CoreError::Configuration(problem.to_owned()))?;
    let saved = id.unwrap_or(FolderId(contents.highest_folder_id + 1));
    put(entry_of(document, FOLDERS, saved.0)?, "name", name.into());
    let is_numbered = contents
        .folders
        .iter()
        .any(|folder| folder.position.is_some());
    if id.is_some() || !is_numbered {
        return Ok(());
    }
    let mut order = folder_order(contents);
    order.push(saved);
    number(document, FOLDERS, order.iter().map(|id| id.0))
}

pub(super) fn delete_folder(
    document: &mut DocumentMut,
    contents: &Contents,
    id: FolderId,
) -> Result<(), CoreError> {
    check_folder(contents, Some(id))?;
    remove_entry(document, FOLDERS, id.0)?;
    let moved = siblings(contents, Some(id));
    if moved.is_empty() {
        return Ok(());
    }
    for connection in &moved {
        put_folder(document, connection.value, None)?;
    }
    let root = siblings(contents, None).into_iter().chain(moved);
    number(
        document,
        CONNECTIONS,
        root.map(|connection| connection.value.0),
    )
}

pub(super) fn move_folder(
    document: &mut DocumentMut,
    contents: &Contents,
    id: FolderId,
    before: Option<FolderId>,
) -> Result<(), CoreError> {
    check_folder(contents, Some(id))?;
    let order = moved_before(folder_order(contents), id, before)?;
    number(document, FOLDERS, order.iter().map(|id| id.0))
}

pub(super) fn move_connection(
    document: &mut DocumentMut,
    contents: &Contents,
    id: ConnectionId,
    folder: Option<FolderId>,
    before: Option<ConnectionId>,
) -> Result<(), CoreError> {
    check_folder(contents, folder)?;
    if !contents
        .connections
        .iter()
        .any(|connection| connection.value.id == id)
    {
        return Err(CoreError::Configuration(
            CoreSentence::UnknownConnection.english().to_owned(),
        ));
    }
    let mut order: Vec<ConnectionId> = siblings(contents, folder)
        .iter()
        .map(|sibling| sibling.value)
        .filter(|sibling| *sibling != id)
        .collect();
    order.push(id);
    let order = moved_before(order, id, before)?;
    put_folder(document, id, folder)?;
    number(document, CONNECTIONS, order.iter().map(|id| id.0))
}

pub(super) fn record_last_id(document: &mut DocumentMut, id: u64) -> Result<(), CoreError> {
    let id =
        i64::try_from(id).map_err(|_| CoreError::Storage(format!("the id {id} is too large")))?;
    put_in_table(document, IDS, LAST_CONNECTION, id.into())
}

fn check_folder(contents: &Contents, folder: Option<FolderId>) -> Result<(), CoreError> {
    match folder {
        Some(id) if !contents.has_folder(id) => Err(CoreError::Configuration(
            CoreSentence::UnknownFolder.english().to_owned(),
        )),
        _ => Ok(()),
    }
}

/// The connections of a folder, or of the root, in display order.
pub(super) fn siblings(
    contents: &Contents,
    folder: Option<FolderId>,
) -> Vec<Positioned<ConnectionId>> {
    let mut siblings: Vec<Positioned<ConnectionId>> = contents
        .connections
        .iter()
        .filter(|connection| connection.value.folder == folder)
        .map(|connection| Positioned {
            value: connection.value.id,
            position: connection.position,
        })
        .collect();
    siblings.sort_by_key(|sibling| sibling.key(sibling.value.0));
    siblings
}

pub(super) fn folder_order(contents: &Contents) -> Vec<FolderId> {
    let mut folders: Vec<_> = contents.folders.iter().collect();
    folders.sort_by_key(|folder| folder.key(folder.value.id.0));
    folders.iter().map(|folder| folder.value.id).collect()
}

/// `order` with `id` placed before `before`, or last.
fn moved_before<T: Copy + PartialEq>(
    mut order: Vec<T>,
    id: T,
    before: Option<T>,
) -> Result<Vec<T>, CoreError> {
    order.retain(|other| *other != id);
    let at = match before {
        None => order.len(),
        Some(before) => order
            .iter()
            .position(|other| *other == before)
            .ok_or_else(|| {
                CoreError::Configuration(CoreSentence::MoveTargetMissing.english().to_owned())
            })?,
    };
    order.insert(at, id);
    Ok(order)
}

fn put_folder(
    document: &mut DocumentMut,
    id: ConnectionId,
    folder: Option<FolderId>,
) -> Result<(), CoreError> {
    let table = entry_of(document, CONNECTIONS, id.0)?;
    match folder.map(|folder| i64::try_from(folder.0)) {
        Some(Ok(folder)) => put(table, "folder", folder.into()),
        _ => {
            table.remove("folder");
        }
    }
    Ok(())
}

pub(super) fn number(
    document: &mut DocumentMut,
    name: &str,
    order: impl Iterator<Item = u64>,
) -> Result<(), CoreError> {
    for (id, position) in order.zip(1_i64..) {
        put(entry_of(document, name, id)?, "position", position.into());
    }
    Ok(())
}
