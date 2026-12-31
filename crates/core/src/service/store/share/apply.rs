//! The change of the document an agreed import makes.

use std::collections::{HashMap, HashSet};

use dbased_commands::{
    ConnectionId, ConnectionSettings, ConnectionsFileProblem, FolderId, ImportAction, ImportCounts,
    ImportFound,
};
use toml_edit::{DocumentMut, Table};

use super::super::decode::{CONNECTIONS, Contents, FOLDERS};
use super::super::edit::{array, entry_of, write_connection};
use super::super::layout::{folder_order, number, record_last_id, siblings};
use super::plan::{Planned, leads_elsewhere};
use super::read::folder_key;
use super::{ImportOrder, SecretsToForget};
use crate::CoreError;

#[derive(Default)]
pub(super) struct Applied {
    pub(super) counts: ImportCounts,
    pub(super) added: Vec<ConnectionId>,
    pub(super) replaced: Vec<ConnectionId>,
    pub(super) secrets: Vec<SecretsToForget>,
}

struct Addition<'a> {
    name: &'a str,
    folder: Option<String>,
    settings: &'a ConnectionSettings,
}

struct Replacement<'a> {
    id: ConnectionId,
    settings: &'a ConnectionSettings,
}

#[derive(Default)]
struct Agreed<'a> {
    additions: Vec<Addition<'a>>,
    replacements: Vec<Replacement<'a>>,
    skipped: u32,
}

pub(super) fn apply(
    document: &mut DocumentMut,
    contents: &Contents,
    planned: &Planned,
    order: &ImportOrder<'_>,
) -> Result<Applied, CoreError> {
    let agreed = agreed(planned, order.actions)?;
    let folders = add_folders(document, contents, planned, &agreed)?;
    let mut applied = Applied::default();
    applied.counts.skipped = agreed.skipped;
    for replacement in &agreed.replacements {
        replace(document, contents, replacement, &mut applied)?;
    }
    let highest = contents.highest_connection_id.max(order.highest_known_id);
    add_connections(
        document,
        contents,
        &folders,
        &agreed,
        (highest, &mut applied),
    )?;
    applied.counts.added = count(applied.added.len());
    applied.counts.replaced = count(applied.replaced.len());
    Ok(applied)
}

fn count(length: usize) -> u32 {
    u32::try_from(length).unwrap_or(u32::MAX)
}

/// Every answer is checked before anything changes.
fn agreed<'a>(planned: &'a Planned, actions: &[ImportAction]) -> Result<Agreed<'a>, CoreError> {
    let mismatch = || CoreError::ConnectionsFile(ConnectionsFileProblem::AnswersMismatch);
    let connections = &planned.plan.connections;
    if actions.len() != connections.len() {
        return Err(mismatch());
    }
    let mut agreed = Agreed::default();
    for ((connection, target), action) in connections.iter().zip(&planned.targets).zip(actions) {
        let settings = match &connection.found {
            ImportFound::New { settings, .. }
            | ImportFound::Same { settings }
            | ImportFound::NameTaken { settings, .. } => Some(settings.as_ref()),
            ImportFound::Invalid(_) => None,
        };
        match action {
            ImportAction::Skip => agreed.skipped += 1,
            ImportAction::Add => {
                let (Some(settings), Some(name)) = (settings, &target.add_as) else {
                    return Err(mismatch());
                };
                agreed.additions.push(Addition {
                    name,
                    folder: connection.folder.as_deref().map(folder_key),
                    settings,
                });
            }
            ImportAction::Replace => {
                let (Some(settings), Some(id)) = (settings, target.replaces) else {
                    return Err(mismatch());
                };
                agreed.replacements.push(Replacement { id, settings });
            }
        }
    }
    Ok(agreed)
}

/// Creates the folders that receive a connection, and those the file has empty. Answers with
/// the id of every folder by its key.
fn add_folders(
    document: &mut DocumentMut,
    contents: &Contents,
    planned: &Planned,
    agreed: &Agreed<'_>,
) -> Result<HashMap<String, FolderId>, CoreError> {
    let order = folder_order(contents);
    let mut ids = HashMap::new();
    for id in &order {
        let folder = contents
            .folders
            .iter()
            .find(|folder| folder.value.id == *id);
        if let Some(folder) = folder {
            ids.entry(folder_key(&folder.value.name)).or_insert(*id);
        }
    }
    let used: HashSet<String> = planned
        .plan
        .connections
        .iter()
        .filter_map(|connection| connection.folder.as_deref().map(folder_key))
        .collect();
    let receiving: HashSet<&str> = agreed
        .additions
        .iter()
        .filter_map(|addition| addition.folder.as_deref())
        .collect();
    let mut highest = contents.highest_folder_id;
    let mut created = Vec::new();
    for folder in &planned.plan.folders {
        let key = folder_key(&folder.name);
        let wanted = receiving.contains(key.as_str()) || !used.contains(&key);
        if folder.exists || !wanted {
            continue;
        }
        highest += 1;
        let mut table = new_entry(highest)?;
        table.insert("name", toml_edit::value(folder.name.as_str()));
        array(document, FOLDERS)?.push(table);
        ids.insert(key, FolderId(highest));
        created.push(FolderId(highest));
    }
    let numbered = contents
        .folders
        .iter()
        .any(|folder| folder.position.is_some());
    if numbered && !created.is_empty() {
        let order = order.iter().chain(&created).map(|id| id.0);
        number(document, FOLDERS, order)?;
    }
    Ok(ids)
}

fn new_entry(id: u64) -> Result<Table, CoreError> {
    let id =
        i64::try_from(id).map_err(|_| CoreError::Storage(format!("the id {id} is too large")))?;
    let mut table = Table::new();
    table.insert("id", toml_edit::value(id));
    Ok(table)
}

fn replace(
    document: &mut DocumentMut,
    contents: &Contents,
    replacement: &Replacement<'_>,
    applied: &mut Applied,
) -> Result<(), CoreError> {
    let id = replacement.id;
    let saved = contents
        .connections
        .iter()
        .find(|connection| connection.value.id == id)
        .ok_or(CoreError::UnknownConnection)?;
    let saved = &saved.value;
    let mut password_saved = saved.password_saved;
    let mut ssh_secret_saved = saved.ssh_secret_saved;
    if leads_elsewhere(&saved.settings, replacement.settings) {
        if password_saved || ssh_secret_saved {
            applied.secrets.push(SecretsToForget {
                id,
                password: password_saved,
                ssh: ssh_secret_saved,
            });
        }
        password_saved = false;
        ssh_secret_saved = false;
    }
    let table = entry_of(document, CONNECTIONS, id.0)?;
    write_connection(
        table,
        replacement.settings,
        password_saved,
        ssh_secret_saved,
    )?;
    applied.replaced.push(id);
    Ok(())
}

/// Appends them in the order of the file, each last in its folder.
fn add_connections(
    document: &mut DocumentMut,
    contents: &Contents,
    folders: &HashMap<String, FolderId>,
    agreed: &Agreed<'_>,
    (mut highest, applied): (u64, &mut Applied),
) -> Result<(), CoreError> {
    let mut by_folder: HashMap<Option<FolderId>, Vec<ConnectionId>> = HashMap::new();
    for addition in &agreed.additions {
        highest += 1;
        let id = ConnectionId(highest);
        let folder = addition
            .folder
            .as_ref()
            .and_then(|key| folders.get(key))
            .copied();
        let mut settings = addition.settings.clone();
        addition.name.clone_into(&mut settings.name);
        let mut table = new_entry(id.0)?;
        write_connection(&mut table, &settings, false, false)?;
        if let Some(folder) = folder {
            let folder = i64::try_from(folder.0)
                .map_err(|_| CoreError::Storage("a folder id is too large".to_owned()))?;
            table.insert("folder", toml_edit::value(folder));
        }
        array(document, CONNECTIONS)?.push(table);
        by_folder.entry(folder).or_default().push(id);
        applied.added.push(id);
    }
    if !applied.added.is_empty() {
        record_last_id(document, highest)?;
    }
    for (folder, added) in by_folder {
        let siblings = siblings(contents, folder);
        // @NOTE: without positions the highest id already comes last.
        if siblings.iter().all(|sibling| sibling.position.is_none()) {
            continue;
        }
        let order = siblings.iter().map(|sibling| sibling.value).chain(added);
        number(document, CONNECTIONS, order.map(|id| id.0))?;
    }
    Ok(())
}
