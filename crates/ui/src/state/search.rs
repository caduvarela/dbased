//! What the search box shows for the text typed into it (docs/PROJECT.md 14.1, 14.2, 14.4).
//! Pure: the box gathers the sources, this matches and orders them.

use std::{ops::Range, sync::Arc};

use dbased_commands::{
    BrowseId, ConnectionId, ConnectionState, Environment, ObjectKind, TabId, TableName,
};

use super::{
    matcher::{
        Match, Tier, lowercase, match_lowercased, match_ranges, match_title, normalize_query,
    },
    name_index::{NameIndex, is_routine},
};
use crate::registry::ActionId;

/// The most rows a query shows: the list lays out every row it has, so this is not to be
/// raised without measuring.
const RECENT_SHOWN: usize = 5;
const OPEN_TABS_SHOWN: usize = 10;
const CONNECTIONS_SHOWN: usize = 10;
/// The only prefix: what follows is searched among the commands.
pub const COMMAND_PREFIX: char = '>';

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSource {
    pub id: ActionId,
    pub title: &'static str,
    /// Also searched, whatever the language.
    pub english_title: &'static str,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabSource {
    pub id: TabKind,
    pub title: String,
    pub connection: ConnectionId,
    pub connection_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabKind {
    Editor(TabId),
    Browse(BrowseId, TableName),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionSource {
    pub id: ConnectionId,
    pub name: String,
    pub detail: String,
    pub environment: Option<Environment>,
    pub state: ConnectionState,
}

#[derive(Debug, Clone)]
pub struct IndexSource {
    pub connection: ConnectionId,
    pub connection_name: String,
    pub index: Arc<NameIndex>,
}

/// An index is never changed in place, so the same one is the same names.
impl PartialEq for IndexSource {
    fn eq(&self, other: &Self) -> bool {
        self.connection == other.connection
            && self.connection_name == other.connection_name
            && Arc::ptr_eq(&self.index, &other.index)
    }
}

/// An object that was opened or picked during this session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentObject {
    pub connection: ConnectionId,
    pub schema: String,
    pub name: String,
    pub routine: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchSources {
    pub commands: Vec<CommandSource>,
    pub tabs: Vec<TabSource>,
    pub connections: Vec<ConnectionSource>,
    pub indexes: Vec<IndexSource>,
    /// The connection of the tab on screen: it wins ties.
    pub active: Option<ConnectionId>,
    /// Newest first.
    pub recents: Vec<RecentObject>,
    /// `search_results`: how many matches are listed.
    pub result_limit: usize,
}

/// What a row stands for, whatever its position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Command(ActionId),
    EditorTab(TabId),
    BrowseTab(BrowseId),
    Connection(ConnectionId),
    Schema {
        connection: ConnectionId,
        schema: String,
    },
    Object {
        connection: ConnectionId,
        schema: String,
        name: String,
        kind: ObjectKind,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Command,
    EditorTab,
    BrowseTab,
    Connection,
    Schema,
    Object(ObjectKind),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchRow {
    pub target: Target,
    pub kind: RowKind,
    pub name: String,
    /// The muted text on the right; empty for commands, which show their shortcut there.
    pub detail: String,
    /// Byte ranges of `name` to highlight.
    pub highlight: Vec<Range<usize>>,
    pub enabled: bool,
    /// Only on a connection's own row.
    pub environment: Option<Environment>,
    /// Only on a connection's own row.
    pub connection: Option<ConnectionState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionTitle {
    Recent,
    OpenTabs,
    Connections,
    Commands,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// Only the empty box groups its rows.
    pub title: Option<SectionTitle>,
    pub rows: Vec<SearchRow>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchResults {
    pub sections: Vec<Section>,
    /// How many candidates matched, shown or not.
    pub total: usize,
}

impl SearchResults {
    #[cfg(test)]
    pub fn rows(&self) -> impl Iterator<Item = &SearchRow> {
        self.sections.iter().flat_map(|section| section.rows.iter())
    }

    pub fn shown(&self) -> usize {
        self.sections.iter().map(|section| section.rows.len()).sum()
    }

    fn flat(rows: Vec<SearchRow>, total: usize) -> Self {
        let sections = if rows.is_empty() {
            Vec::new()
        } else {
            vec![Section { title: None, rows }]
        };
        Self { sections, total }
    }
}

pub fn search(sources: &SearchSources, text: &str) -> SearchResults {
    if let Some(command_text) = text.trim_start().strip_prefix(COMMAND_PREFIX) {
        return search_commands(sources, &normalize_query(command_text));
    }
    let query = normalize_query(text);
    if query.is_empty() {
        return suggestions(sources);
    }
    search_everything(sources, &query)
}

/// Where a candidate comes from; turned into a row only if it is shown.
#[derive(Debug, Clone, Copy)]
enum Candidate<'a> {
    Command(&'a CommandSource),
    Tab(&'a TabSource),
    Connection(&'a ConnectionSource),
    Schema(&'a IndexSource, usize),
    Object(&'a IndexSource, usize, ObjectKind, &'a str),
}

/// The order of the results (docs/PROJECT.md 14.4), as the fields compare. It is total.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Order<'a> {
    tier: Tier,
    older: bool,
    kind: u8,
    position: u32,
    length: usize,
    name: &'a str,
    inactive: bool,
    connection: &'a str,
    schema: &'a str,
    serial: usize,
}

const TAB_RANK: u8 = 0;
const RELATION_RANK: u8 = 1;
const PLACE_RANK: u8 = 2;
const ROUTINE_RANK: u8 = 3;
const COMMAND_RANK: u8 = 4;

struct Hit<'a> {
    matched: Match,
    kind: u8,
    name: &'a str,
    connection: Option<ConnectionId>,
    connection_name: &'a str,
    schema: &'a str,
    recent: bool,
}

impl<'a> Hit<'a> {
    fn new(matched: Match, kind: u8, name: &'a str) -> Self {
        Self {
            matched,
            kind,
            name,
            connection: None,
            connection_name: "",
            schema: "",
            recent: false,
        }
    }
}

/// Every hit is counted, but only those that can still be shown are kept: a short query
/// hits tens of thousands of names, and storing them all costs more than matching them.
struct Hits<'a> {
    kept: Vec<(Order<'a>, Candidate<'a>)>,
    /// How many are kept after a trim, and how many are shown.
    limit: usize,
    /// Everything kept is at least as good as this; a worse hit cannot be shown.
    worst: Option<Order<'a>>,
    total: usize,
    active: Option<ConnectionId>,
}

impl<'a> Hits<'a> {
    fn new(limit: usize, active: Option<ConnectionId>) -> Self {
        Self {
            kept: Vec::with_capacity(limit * 2),
            limit,
            worst: None,
            total: 0,
            active,
        }
    }

    fn add(&mut self, hit: Hit<'a>, candidate: Candidate<'a>) {
        let order = Order {
            tier: hit.matched.tier,
            older: !hit.recent,
            kind: hit.kind,
            position: hit.matched.position,
            length: hit.name.len(),
            name: hit.name,
            inactive: hit.connection.is_none() || hit.connection != self.active,
            connection: hit.connection_name,
            schema: hit.schema,
            serial: self.total,
        };
        self.total += 1;
        if self.worst.as_ref().is_some_and(|worst| order > *worst) {
            return;
        }
        self.kept.push((order, candidate));
        if self.kept.len() == self.limit * 2 {
            self.trim();
        }
    }

    fn trim(&mut self) {
        if self.kept.len() <= self.limit {
            return;
        }
        self.kept
            .select_nth_unstable_by(self.limit - 1, |left, right| left.0.cmp(&right.0));
        self.kept.truncate(self.limit);
        self.worst = self.kept.last().map(|(order, _)| *order);
    }

    /// The best in order, and how many there were.
    fn best(mut self) -> (Vec<Candidate<'a>>, usize) {
        self.trim();
        self.kept
            .sort_unstable_by(|left, right| left.0.cmp(&right.0));
        let best = self.kept.into_iter().map(|(_, candidate)| candidate);
        (best.collect(), self.total)
    }
}

fn search_everything(sources: &SearchSources, query: &str) -> SearchResults {
    let mut hits = Hits::new(sources.result_limit, sources.active);
    let qualified = query.split_once('.');
    for tab in &sources.tabs {
        let matched = match &tab.id {
            TabKind::Browse(_, table) => match_table(query, qualified, table),
            TabKind::Editor(_) => match_title(query, &tab.title),
        };
        if let Some(matched) = matched {
            let mut hit = Hit::new(matched, TAB_RANK, &tab.title);
            hit.connection = Some(tab.connection);
            hit.connection_name = &tab.connection_name;
            hits.add(hit, Candidate::Tab(tab));
        }
    }
    for connection in &sources.connections {
        if let Some(matched) = match_lowercased(query, &lowercase(&connection.name)) {
            let mut hit = Hit::new(matched, PLACE_RANK, &connection.name);
            hit.connection = Some(connection.id);
            hit.connection_name = &connection.name;
            hits.add(hit, Candidate::Connection(connection));
        }
    }
    for source in &sources.indexes {
        add_index_hits(&mut hits, sources, source, query, qualified);
    }
    for command in sources.commands.iter().filter(|command| command.enabled) {
        if let Some(matched) = match_command(query, command) {
            let hit = Hit::new(matched, COMMAND_RANK, command.title);
            hits.add(hit, Candidate::Command(command));
        }
    }
    let (best, total) = hits.best();
    let rows = best
        .into_iter()
        .map(|candidate| row(candidate, query))
        .collect();
    SearchResults::flat(rows, total)
}

/// `schema.table`, or the name alone when the query has no dot.
fn match_table(query: &str, qualified: Option<(&str, &str)>, table: &TableName) -> Option<Match> {
    let Some((schema_query, name_query)) = qualified else {
        return match_lowercased(query, &lowercase(&table.name));
    };
    match_lowercased(schema_query, &lowercase(&table.schema))?;
    match_lowercased(name_query, &lowercase(&table.name))
}

fn add_index_hits<'a>(
    hits: &mut Hits<'a>,
    sources: &'a SearchSources,
    source: &'a IndexSource,
    query: &str,
    qualified: Option<(&str, &str)>,
) {
    let schemas = source.index.schemas();
    let hit_here = |matched, kind, name, schema| {
        let mut hit = Hit::new(matched, kind, name);
        hit.connection = Some(source.connection);
        hit.connection_name = &source.connection_name;
        hit.schema = schema;
        hit
    };
    // @NOTE: a schema is matched once per query, not once per table.
    let schema_matches: Vec<bool> = match qualified {
        Some((schema_query, _)) => schemas
            .iter()
            .map(|schema| match_lowercased(schema_query, &schema.lowered).is_some())
            .collect(),
        None => Vec::new(),
    };
    if qualified.is_none() {
        for (position, schema) in schemas.iter().enumerate() {
            if let Some(matched) = match_lowercased(query, &schema.lowered) {
                let hit = hit_here(matched, PLACE_RANK, &schema.name, "");
                hits.add(hit, Candidate::Schema(source, position));
            }
        }
    }
    let name_query = qualified.map_or(query, |(_, name_query)| name_query);
    let open_tables = open_tables(sources, source.connection);
    for object in source.index.names() {
        if qualified.is_some() && !schema_matches[object.schema] {
            continue;
        }
        let Some(matched) = match_lowercased(name_query, object.lowered) else {
            continue;
        };
        let routine = is_routine(object.kind);
        let schema = &schemas[object.schema].name;
        // @NOTE: a table with an open tab is listed once, as the tab.
        let open = !routine
            && open_tables
                .iter()
                .any(|table| table.name == object.name && table.schema == *schema);
        if open {
            continue;
        }
        let rank = if routine { ROUTINE_RANK } else { RELATION_RANK };
        let mut hit = hit_here(matched, rank, object.name, schema);
        hit.recent = sources.recents.iter().any(|recent| {
            recent.name == object.name
                && recent.schema == *schema
                && recent.routine == routine
                && recent.connection == source.connection
        });
        let candidate = Candidate::Object(source, object.schema, object.kind, object.name);
        hits.add(hit, candidate);
    }
}

fn open_tables(sources: &SearchSources, connection: ConnectionId) -> Vec<&TableName> {
    sources
        .tabs
        .iter()
        .filter(|tab| tab.connection == connection)
        .filter_map(|tab| match &tab.id {
            TabKind::Browse(_, table) => Some(table),
            TabKind::Editor(_) => None,
        })
        .collect()
}

/// The better of the two titles.
fn match_command(query: &str, command: &CommandSource) -> Option<Match> {
    [command.title, command.english_title]
        .into_iter()
        .filter_map(|title| match_title(query, title))
        .min_by_key(|matched| (matched.tier, matched.position))
}

fn search_commands(sources: &SearchSources, query: &str) -> SearchResults {
    let mut matched: Vec<(Tier, u32, usize, usize)> = sources
        .commands
        .iter()
        .enumerate()
        .filter_map(|(serial, command)| {
            if query.is_empty() {
                return Some((Tier::Prefix, 0, 0, serial));
            }
            let found = match_command(query, command)?;
            Some((found.tier, found.position, command.title.len(), serial))
        })
        .collect();
    matched.sort_unstable();
    let rows: Vec<SearchRow> = matched
        .into_iter()
        .map(|(_, _, _, serial)| command_row(&sources.commands[serial], query))
        .collect();
    let total = rows.len();
    SearchResults::flat(rows, total)
}

/// The empty box: what was used lately, what is open, and what can be done.
fn suggestions(sources: &SearchSources) -> SearchResults {
    let recent = sources
        .recents
        .iter()
        .filter_map(|recent| recent_row(sources, recent))
        .take(RECENT_SHOWN)
        .collect();
    let tabs = sources
        .tabs
        .iter()
        .take(OPEN_TABS_SHOWN)
        .map(|tab| row(Candidate::Tab(tab), ""))
        .collect();
    let connections = sources
        .connections
        .iter()
        .take(CONNECTIONS_SHOWN)
        .map(|connection| row(Candidate::Connection(connection), ""))
        .collect();
    let mut available: Vec<&CommandSource> = sources
        .commands
        .iter()
        .filter(|command| command.enabled)
        .collect();
    if sources.connections.is_empty() {
        available.sort_by_key(|command| command.id != ActionId::NewConnection);
    }
    let commands = available
        .into_iter()
        .map(|command| command_row(command, ""))
        .collect();
    let groups: [(SectionTitle, Vec<SearchRow>); 4] = [
        (SectionTitle::Recent, recent),
        (SectionTitle::OpenTabs, tabs),
        (SectionTitle::Connections, connections),
        (SectionTitle::Commands, commands),
    ];
    let sections: Vec<Section> = groups
        .into_iter()
        .filter(|(_, rows)| !rows.is_empty())
        .map(|(title, rows)| Section {
            title: Some(title),
            rows,
        })
        .collect();
    let total = sections.iter().map(|section| section.rows.len()).sum();
    SearchResults { sections, total }
}

/// `None` while the connection's names are not loaded.
fn recent_row(sources: &SearchSources, recent: &RecentObject) -> Option<SearchRow> {
    let source = sources
        .indexes
        .iter()
        .find(|source| source.connection == recent.connection)?;
    let kind = source
        .index
        .kind_of(&recent.schema, &recent.name, recent.routine)?;
    Some(object_row(source, &recent.schema, &recent.name, kind, ""))
}

fn row(candidate: Candidate<'_>, query: &str) -> SearchRow {
    let name_query = query.split_once('.').map_or(query, |(_, name)| name);
    match candidate {
        Candidate::Command(command) => command_row(command, query),
        Candidate::Tab(tab) => {
            let (target, kind) = match &tab.id {
                TabKind::Editor(id) => (Target::EditorTab(*id), RowKind::EditorTab),
                TabKind::Browse(id, _) => (Target::BrowseTab(*id), RowKind::BrowseTab),
            };
            SearchRow {
                target,
                kind,
                name: tab.title.clone(),
                detail: tab.connection_name.clone(),
                environment: None,
                connection: None,
                highlight: match_ranges(query, &tab.title),
                enabled: true,
            }
        }
        Candidate::Connection(connection) => SearchRow {
            target: Target::Connection(connection.id),
            kind: RowKind::Connection,
            name: connection.name.clone(),
            detail: connection.detail.clone(),
            environment: connection.environment.clone(),
            connection: Some(connection.state),
            highlight: match_ranges(query, &connection.name),
            enabled: true,
        },
        Candidate::Schema(source, position) => {
            let schema = &source.index.schemas()[position].name;
            SearchRow {
                target: Target::Schema {
                    connection: source.connection,
                    schema: schema.clone(),
                },
                kind: RowKind::Schema,
                name: schema.clone(),
                detail: source.connection_name.clone(),
                environment: None,
                connection: None,
                highlight: match_ranges(query, schema),
                enabled: true,
            }
        }
        Candidate::Object(source, position, kind, name) => {
            let schema = &source.index.schemas()[position].name;
            object_row(source, schema, name, kind, name_query)
        }
    }
}

fn object_row(
    source: &IndexSource,
    schema: &str,
    name: &str,
    kind: ObjectKind,
    query: &str,
) -> SearchRow {
    SearchRow {
        target: Target::Object {
            connection: source.connection,
            schema: schema.to_string(),
            name: name.to_string(),
            kind,
        },
        kind: RowKind::Object(kind),
        name: name.to_string(),
        detail: format!("{schema} · {}", source.connection_name),
        environment: None,
        connection: None,
        highlight: match_ranges(query, name),
        enabled: true,
    }
}

fn command_row(command: &CommandSource, query: &str) -> SearchRow {
    SearchRow {
        target: Target::Command(command.id),
        kind: RowKind::Command,
        name: command.title.to_string(),
        detail: String::new(),
        environment: None,
        connection: None,
        highlight: match_ranges(query, command.title),
        enabled: command.enabled,
    }
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
