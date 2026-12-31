//! What importing a file would do, given what is saved. Each saved connection answers for at
//! most one of the file, so importing a file twice finds all of it saved.

use std::collections::{HashMap, HashSet};

use dbased_commands::{
    ConnectionId, ConnectionSettings, Endpoint, Environment, ImportFound, ImportPlan, ImportPlanId,
    ImportWarning, PlannedConnection, PlannedFolder, TlsMode,
};
use ring::digest;

use super::super::{Snapshot, StoredConnection};
use super::read::{SharedConnection, SharedFile, folder_key};

pub(super) struct Planned {
    pub(super) plan: ImportPlan,
    /// Beside each connection of the plan.
    pub(super) targets: Vec<Target>,
}

#[derive(Default)]
pub(super) struct Target {
    /// The name `ImportAction::Add` saves it under; `None` cannot be added.
    pub(super) add_as: Option<String>,
    /// The connection `ImportAction::Replace` writes over.
    pub(super) replaces: Option<ConnectionId>,
}

/// A connection is known by its folder, whatever the case, and its name.
type Place = (Option<String>, String);

/// Which saved connection, if any, each one of the file was paired with.
enum Match {
    Same,
    NameTaken(usize),
    Unpaired,
}

/// Whether a saved password would go somewhere it was not typed for.
pub(super) fn leads_elsewhere(saved: &ConnectionSettings, wanted: &ConnectionSettings) -> bool {
    saved.endpoint != wanted.endpoint
}

pub(super) fn make(file: &SharedFile, snapshot: &Snapshot) -> Planned {
    let saved = Saved::of(snapshot);
    let matches = saved.pair(&file.connections);
    let mut names = Names::taken_by(&saved, &file.connections);
    let mut connections = Vec::with_capacity(file.connections.len());
    let mut targets = Vec::with_capacity(file.connections.len());
    for (entry, found) in file.connections.iter().zip(matches) {
        let (planned, target) = planned_connection(entry, found, &saved, &mut names);
        connections.push(planned);
        targets.push(target);
    }
    let plan = ImportPlan {
        id: digest_of(&file.bytes, snapshot),
        folders: planned_folders(file, snapshot),
        connections,
        unknown_keys: file.unknown_keys,
    };
    Planned { plan, targets }
}

fn planned_folders(file: &SharedFile, snapshot: &Snapshot) -> Vec<PlannedFolder> {
    let saved: HashSet<String> = snapshot
        .folders
        .iter()
        .map(|folder| folder_key(&folder.name))
        .collect();
    file.folders
        .iter()
        .map(|name| PlannedFolder {
            name: name.clone(),
            exists: saved.contains(&folder_key(name)),
        })
        .collect()
}

fn planned_connection(
    entry: &SharedConnection,
    found: Match,
    saved: &Saved<'_>,
    names: &mut Names,
) -> (PlannedConnection, Target) {
    let mut name = entry.name.clone();
    let mut target = Target::default();
    let found = match &entry.settings {
        Err(problem) => ImportFound::Invalid(problem.clone()),
        Ok(settings) => {
            let place = place_of(entry.folder.as_deref(), &settings.name);
            let mut settings = Box::new(settings.clone());
            match found {
                Match::Same => {
                    target.add_as = Some(names.free(&place));
                    ImportFound::Same { settings }
                }
                Match::NameTaken(index) => {
                    let (connection, _) = &saved.connections[index];
                    let renamed = names.free(&place);
                    target.add_as = Some(renamed.clone());
                    target.replaces = Some(connection.id);
                    let has_secret = connection.password_saved || connection.ssh_secret_saved;
                    ImportFound::NameTaken {
                        forgets_secrets: has_secret
                            && leads_elsewhere(&connection.settings, &settings),
                        warnings: warnings_of(&settings),
                        settings,
                        renamed,
                    }
                }
                Match::Unpaired => {
                    // @NOTE: the name is saved, and every holder of it pairs with another one.
                    if saved.by_place.contains_key(&place) {
                        name = names.free(&place);
                        settings.name.clone_from(&name);
                    }
                    target.add_as = Some(name.clone());
                    ImportFound::New {
                        warnings: warnings_of(&settings),
                        settings,
                    }
                }
            }
        }
    };
    let planned = PlannedConnection {
        name,
        folder: entry.folder.clone(),
        found,
    };
    (planned, target)
}

fn warnings_of(settings: &ConnectionSettings) -> Vec<ImportWarning> {
    let mut warnings = Vec::new();
    if let Endpoint::Server(server) = &settings.endpoint
        && server.tls != TlsMode::VerifyFull
    {
        warnings.push(ImportWarning::WeakTls);
    }
    if settings.environment == Some(Environment::Production) && !settings.confirm_writes {
        warnings.push(ImportWarning::WritesNotConfirmed);
    }
    warnings
}

fn place_of(folder: Option<&str>, name: &str) -> Place {
    (folder.map(folder_key), name.to_owned())
}

/// The saved connections, in display order, each with its settings as a file would say them.
struct Saved<'a> {
    connections: Vec<(&'a StoredConnection, ConnectionSettings)>,
    by_place: HashMap<Place, Vec<usize>>,
    /// Those named "name (2)" and so on, under "name".
    copies: HashMap<Place, Vec<usize>>,
}

impl<'a> Saved<'a> {
    fn of(snapshot: &'a Snapshot) -> Self {
        let folders: HashMap<_, _> = snapshot
            .folders
            .iter()
            .map(|folder| (folder.id, folder.name.as_str()))
            .collect();
        let mut saved = Self {
            connections: Vec::new(),
            by_place: HashMap::new(),
            copies: HashMap::new(),
        };
        for connection in &snapshot.connections {
            let folder = connection.folder.and_then(|id| folders.get(&id).copied());
            let settings = trimmed(&connection.settings);
            let index = saved.connections.len();
            if let Some(base) = copied_name(&settings.name) {
                let place = place_of(folder, base);
                saved.copies.entry(place).or_default().push(index);
            }
            let place = place_of(folder, &settings.name);
            saved.by_place.entry(place).or_default().push(index);
            saved.connections.push((connection, settings));
        }
        saved
    }

    /// Equal ones first, then the copies an earlier import made, then those of the same name.
    fn pair(&self, entries: &[SharedConnection]) -> Vec<Match> {
        let mut matches: Vec<Match> = entries.iter().map(|_| Match::Unpaired).collect();
        let mut paired = HashSet::new();
        let valid: Vec<(usize, Place, &ConnectionSettings)> = entries
            .iter()
            .enumerate()
            .filter_map(|(at, entry)| {
                let settings = entry.settings.as_ref().ok()?;
                let place = place_of(entry.folder.as_deref(), &settings.name);
                Some((at, place, settings))
            })
            .collect();
        for (at, place, settings) in &valid {
            let equal = |index: &usize| self.connections[*index].1 == **settings;
            if claim(self.by_place.get(place), &mut paired, equal).is_some() {
                matches[*at] = Match::Same;
            }
        }
        for (at, place, settings) in &valid {
            if !matches!(matches[*at], Match::Unpaired) || !self.by_place.contains_key(place) {
                continue;
            }
            let equal = |index: &usize| {
                let mut copy = self.connections[*index].1.clone();
                copy.name.clone_from(&settings.name);
                copy == **settings
            };
            if claim(self.copies.get(place), &mut paired, equal).is_some() {
                matches[*at] = Match::Same;
            }
        }
        for (at, place, _) in &valid {
            if !matches!(matches[*at], Match::Unpaired) {
                continue;
            }
            if let Some(index) = claim(self.by_place.get(place), &mut paired, |_| true) {
                matches[*at] = Match::NameTaken(index);
            }
        }
        matches
    }
}

fn claim(
    candidates: Option<&Vec<usize>>,
    paired: &mut HashSet<usize>,
    wanted: impl Fn(&usize) -> bool,
) -> Option<usize> {
    let found = candidates?
        .iter()
        .find(|index| !paired.contains(*index) && wanted(index))?;
    paired.insert(*found);
    Some(*found)
}

/// `name` of "name (2)".
fn copied_name(name: &str) -> Option<&str> {
    let (base, number) = name.strip_suffix(')')?.rsplit_once(" (")?;
    let is_number = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
    is_number.then_some(base)
}

/// The names in use, saved or in the file, so that a new one collides with neither.
struct Names {
    taken: HashSet<Place>,
    next: HashMap<Place, u64>,
}

impl Names {
    fn taken_by(saved: &Saved<'_>, entries: &[SharedConnection]) -> Self {
        let in_file = entries
            .iter()
            .map(|entry| place_of(entry.folder.as_deref(), &entry.name));
        Self {
            taken: saved.by_place.keys().cloned().chain(in_file).collect(),
            next: HashMap::new(),
        }
    }

    /// "name (2)", or the first number after it that is free, which is then taken.
    fn free(&mut self, place: &Place) -> String {
        let number = self.next.entry(place.clone()).or_insert(2);
        loop {
            let candidate = format!("{} ({number})", place.1);
            *number += 1;
            if self.taken.insert((place.0.clone(), candidate.clone())) {
                return candidate;
            }
        }
    }
}

/// A hand-edited value with spaces around it is the same connection as its trimmed import.
fn trimmed(settings: &ConnectionSettings) -> ConnectionSettings {
    let mut settings = settings.clone();
    let trim = |text: &mut String| *text = text.trim().to_owned();
    trim(&mut settings.name);
    if let Endpoint::Server(server) = &mut settings.endpoint {
        trim(&mut server.host);
        trim(&mut server.user);
        trim(&mut server.database);
    }
    settings
}

fn digest_of(bytes: &[u8], snapshot: &Snapshot) -> ImportPlanId {
    let mut context = digest::Context::new(&digest::SHA256);
    context.update(&(bytes.len() as u64).to_le_bytes());
    context.update(bytes);
    context.update(format!("{snapshot:?}").as_bytes());
    let digest = context.finish();
    let mut id = [0; 8];
    id.copy_from_slice(&digest.as_ref()[..8]);
    ImportPlanId(u64::from_le_bytes(id))
}
