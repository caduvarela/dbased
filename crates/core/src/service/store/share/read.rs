//! Reading a file of connections, which may come from anyone: bounded, and one bad entry does
//! not spoil the others. No path it names is touched and nothing is connected to.

use std::collections::HashSet;
use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use dbased_commands::{
    ConnectionSettings, ConnectionsFileProblem, Endpoint, Environment, EnvironmentColor,
    FileEndpoint, ImportInvalid, ServerEndpoint, ServerKind, SshLogin, SshTunnel, TlsMode,
    TransactionMode, check_folder_name,
};
use toml::{Table, Value};

use super::super::decode::COLORS;
use super::export::FORMAT;
use crate::CoreError;

pub(super) const LARGEST_FILE: u64 = 5 * 1024 * 1024;
/// Of connections, and of folders.
pub(super) const MOST_ENTRIES: usize = 5_000;
/// How much of a text that cannot be imported is shown back.
const SHOWN_CHARACTERS: usize = 100;

pub(super) struct SharedFile {
    pub(super) bytes: Vec<u8>,
    /// In the order of the file, each name once whatever its case.
    pub(super) folders: Vec<String>,
    pub(super) connections: Vec<SharedConnection>,
    pub(super) unknown_keys: u32,
}

pub(super) struct SharedConnection {
    pub(super) name: String,
    pub(super) folder: Option<String>,
    pub(super) settings: Result<ConnectionSettings, ImportInvalid>,
}

/// The folders a connection of the file may name.
struct Declared {
    names: Vec<String>,
    known: HashSet<String>,
    refused: HashSet<String>,
}

pub(super) fn read(path: &Path) -> Result<SharedFile, CoreError> {
    let bytes = bounded_bytes(path)?;
    let mut document = parse(&bytes)?;
    check_format(&document)?;
    let mut unknown = Unknown::default();
    document.remove("format");
    document.remove("app");
    let folder_entries = entries(&mut document, "folders")?;
    let connection_entries = entries(&mut document, "connections")?;
    let counts = [
        ("folder_count", folder_entries.len()),
        ("connection_count", connection_entries.len()),
    ];
    check_counts(&mut document, counts, &mut unknown)?;
    unknown.add(&document);
    let declared = declared_folders(folder_entries, &mut unknown);
    let connections = connection_entries
        .into_iter()
        .map(|entry| connection(entry, &declared, &mut unknown))
        .collect();
    Ok(SharedFile {
        bytes,
        folders: declared.names,
        connections,
        unknown_keys: unknown.count,
    })
}

fn refused(problem: ConnectionsFileProblem) -> CoreError {
    CoreError::ConnectionsFile(problem)
}

fn bounded_bytes(path: &Path) -> Result<Vec<u8>, CoreError> {
    let failed = |error: std::io::Error| {
        CoreError::Storage(format!("could not read the file of connections: {error}"))
    };
    let metadata = std::fs::metadata(path).map_err(failed)?;
    // @NOTE: a pipe or a device could block or never end.
    if !metadata.is_file() {
        return Err(refused(ConnectionsFileProblem::Unreadable));
    }
    if metadata.len() > LARGEST_FILE {
        return Err(refused(ConnectionsFileProblem::TooLarge));
    }
    let mut bytes = Vec::new();
    let file = File::open(path).map_err(failed)?;
    file.take(LARGEST_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    if bytes.len() as u64 > LARGEST_FILE {
        return Err(refused(ConnectionsFileProblem::TooLarge));
    }
    Ok(bytes)
}

fn parse(bytes: &[u8]) -> Result<Table, CoreError> {
    let unreadable = || refused(ConnectionsFileProblem::Unreadable);
    let text = std::str::from_utf8(bytes).map_err(|_| unreadable())?;
    // @NOTE: some Windows editors start a UTF-8 file with a mark.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    text.parse::<Table>().map_err(|_| unreadable())
}

fn check_format(document: &Table) -> Result<(), CoreError> {
    let format = document.get("format").and_then(Value::as_integer);
    let Some(format) = format.filter(|format| *format >= FORMAT) else {
        return Err(refused(ConnectionsFileProblem::Unreadable));
    };
    if format > FORMAT {
        let format = u64::try_from(format).unwrap_or_default();
        return Err(refused(ConnectionsFileProblem::Newer { format }));
    }
    Ok(())
}

fn entries(document: &mut Table, key: &str) -> Result<Vec<Value>, CoreError> {
    match document.remove(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(entries)) if entries.len() <= MOST_ENTRIES => Ok(entries),
        Some(Value::Array(_)) => Err(refused(ConnectionsFileProblem::TooMany)),
        Some(_) => Err(refused(ConnectionsFileProblem::Unreadable)),
    }
}

/// A file cut at the end of a line is still valid TOML: the numbers near its top and the
/// `[end]` under it tell. A file written by hand may have none of them.
fn check_counts(
    document: &mut Table,
    counts: [(&str, usize); 2],
    unknown: &mut Unknown,
) -> Result<(), CoreError> {
    let cut = || refused(ConnectionsFileProblem::Unreadable);
    let end = document.remove("end");
    let mut counted = false;
    for (key, found) in counts {
        let Some(declared) = document.remove(key) else {
            continue;
        };
        counted = true;
        if declared.as_integer() != i64::try_from(found).ok() {
            return Err(cut());
        }
    }
    match end {
        Some(Value::Table(table)) => {
            unknown.add(&table);
            Ok(())
        }
        Some(_) => Err(cut()),
        None if counted => Err(cut()),
        None => Ok(()),
    }
}

/// Counts what was left in a table once every known key was taken out of it.
#[derive(Default)]
struct Unknown {
    count: u32,
}

impl Unknown {
    fn add(&mut self, left: &Table) {
        let left = u32::try_from(left.len()).unwrap_or(u32::MAX);
        self.count = self.count.saturating_add(left);
    }
}

fn declared_folders(entries: Vec<Value>, unknown: &mut Unknown) -> Declared {
    let mut declared = Declared {
        names: Vec::new(),
        known: HashSet::new(),
        refused: HashSet::new(),
    };
    for entry in entries {
        let Value::Table(mut table) = entry else {
            continue;
        };
        let name = table.remove("name");
        unknown.add(&table);
        let Some(Value::String(name)) = name else {
            continue;
        };
        match check_folder_name(&name, std::iter::empty()) {
            Ok(checked) if !checked.chars().any(char::is_control) => {
                if declared.known.insert(checked.to_lowercase()) {
                    declared.names.push(checked.to_owned());
                }
            }
            _ => {
                declared.refused.insert(folder_key(&name));
            }
        }
    }
    declared
}

/// What folder names are compared by.
pub(super) fn folder_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Every key a connection may have, taken out of its table before any is judged.
struct Fields {
    name: Option<Value>,
    folder: Option<Value>,
    kind: Option<Value>,
    host: Option<Value>,
    port: Option<Value>,
    user: Option<Value>,
    database: Option<Value>,
    tls: Option<Value>,
    ca_file: Option<Value>,
    path: Option<Value>,
    confirm_writes: Option<Value>,
    read_only: Option<Value>,
    transaction_mode: Option<Value>,
    environment: Option<Value>,
    ssh: Option<Value>,
}

impl Fields {
    fn take(table: &mut Table) -> Self {
        let mut take = |key: &str| table.remove(key);
        Self {
            name: take("name"),
            folder: take("folder"),
            kind: take("kind"),
            host: take("host"),
            port: take("port"),
            user: take("user"),
            database: take("database"),
            tls: take("tls"),
            ca_file: take("ca_file"),
            path: take("path"),
            confirm_writes: take("confirm_writes"),
            read_only: take("read_only"),
            transaction_mode: take("transaction_mode"),
            environment: take("environment"),
            ssh: take("ssh"),
        }
    }
}

fn connection(entry: Value, declared: &Declared, unknown: &mut Unknown) -> SharedConnection {
    let Value::Table(mut table) = entry else {
        return SharedConnection {
            name: String::new(),
            folder: None,
            settings: Err(bad("connections")),
        };
    };
    let mut fields = Fields::take(&mut table);
    unknown.add(&table);
    let shown_name = fields.name.as_ref().and_then(Value::as_str).map(shown);
    let shown_folder = fields.folder.as_ref().and_then(Value::as_str).map(shown);
    let folder = folder_of(fields.folder.take(), declared);
    let settings = settings_of(fields, unknown);
    let outcome = folder.and_then(|folder| Ok((folder, settings?)));
    match outcome {
        Ok((folder, settings)) => SharedConnection {
            name: settings.name.clone(),
            folder,
            settings: Ok(settings),
        },
        Err(problem) => SharedConnection {
            name: shown_name.unwrap_or_default(),
            folder: shown_folder,
            settings: Err(problem),
        },
    }
}

/// Without control characters and short, to show beside why it was refused.
fn shown(text: &str) -> String {
    let readable = text.chars().filter(|character| !character.is_control());
    readable.take(SHOWN_CHARACTERS).collect()
}

fn folder_of(value: Option<Value>, declared: &Declared) -> Result<Option<String>, ImportInvalid> {
    let Some(value) = value else {
        return Ok(None);
    };
    let Value::String(name) = value else {
        return Err(bad("folder"));
    };
    let key = folder_key(&name);
    if let Some(found) = declared.names.iter().find(|known| folder_key(known) == key) {
        return Ok(Some(found.clone()));
    }
    if declared.refused.contains(&key) {
        return Err(bad("folder"));
    }
    Err(ImportInvalid::UnknownFolder { name: shown(&name) })
}

fn settings_of(
    mut fields: Fields,
    unknown: &mut Unknown,
) -> Result<ConnectionSettings, ImportInvalid> {
    // @NOTE: both tables are read first, so their unknown keys count in a refused entry too.
    let environment = fields
        .environment
        .take()
        .map(|value| environment_of(value, unknown))
        .transpose();
    let ssh = fields
        .ssh
        .take()
        .map(|value| tunnel_of(value, unknown))
        .transpose();
    let name = required_text(fields.name.take(), "name")?;
    let kind = required_line(fields.kind.take(), "kind")?;
    let endpoint = match kind.as_str() {
        "postgres" => server_of(ServerKind::Postgres, &mut fields, ssh?)?,
        "mysql" => server_of(ServerKind::MySql, &mut fields, ssh?)?,
        "sqlite" => file_of(fields.path.take())?,
        _ => return Err(bad("kind")),
    };
    let environment = environment?;
    let confirms = environment
        .as_ref()
        .is_some_and(Environment::confirms_writes_by_default);
    let transaction_mode = match line(fields.transaction_mode, "transaction_mode")?.as_deref() {
        None | Some("off") => TransactionMode::Off,
        Some("smart") => TransactionMode::Smart,
        Some("manual") => TransactionMode::Manual,
        Some(_) => return Err(bad("transaction_mode")),
    };
    Ok(ConnectionSettings {
        name,
        endpoint,
        confirm_writes: flag(fields.confirm_writes, "confirm_writes")?.unwrap_or(confirms),
        environment,
        transaction_mode,
        read_only: flag(fields.read_only, "read_only")?.unwrap_or(false),
    })
}

fn server_of(
    kind: ServerKind,
    fields: &mut Fields,
    ssh: Option<SshTunnel>,
) -> Result<Endpoint, ImportInvalid> {
    let host = required_text(fields.host.take(), "host")?;
    let port = port_of(fields.port.take(), "port")?.ok_or_else(|| missing("port"))?;
    let user = required_text(fields.user.take(), "user")?;
    let database = line(fields.database.take(), "database")?.unwrap_or_default();
    // @NOTE: a file that says nothing gets what a new connection gets, the strictest.
    let tls = match line(fields.tls.take(), "tls")?.as_deref() {
        None | Some("verify-full") => TlsMode::VerifyFull,
        Some("require") => TlsMode::Require,
        Some("prefer") => TlsMode::Prefer,
        Some("disable") => TlsMode::Disable,
        Some(_) => return Err(bad("tls")),
    };
    let ca_file = line(fields.ca_file.take(), "ca_file")?.filter(|file| !file.is_empty());
    Ok(Endpoint::Server(ServerEndpoint {
        kind,
        host,
        port,
        user,
        database,
        tls,
        ca_file: ca_file.map(PathBuf::from),
        ssh,
    }))
}

fn file_of(path: Option<Value>) -> Result<Endpoint, ImportInvalid> {
    let path = match path {
        None => return Err(missing("path")),
        Some(Value::String(path)) if !path.chars().any(char::is_control) => path,
        Some(_) => return Err(bad("path")),
    };
    let file = FileEndpoint {
        path: PathBuf::from(path),
    };
    file.check_path().map_err(ImportInvalid::Path)?;
    Ok(Endpoint::File(file))
}

fn tunnel_of(value: Value, unknown: &mut Unknown) -> Result<SshTunnel, ImportInvalid> {
    let Value::Table(mut table) = value else {
        return Err(bad("ssh"));
    };
    let host = table.remove("host");
    let port = table.remove("port");
    let user = table.remove("user");
    let login = table.remove("login");
    let key_file = table.remove("key_file");
    unknown.add(&table);
    let login = match line(login, "ssh.login")?.as_deref() {
        None | Some("keys") => SshLogin::MyKeys,
        Some("password") => SshLogin::Password,
        Some("key-file") => {
            let file = required_text(key_file, "ssh.key_file")?;
            SshLogin::KeyFile(PathBuf::from(file))
        }
        Some(_) => return Err(bad("ssh.login")),
    };
    Ok(SshTunnel {
        host: required_text(host, "ssh.host")?,
        port: port_of(port, "ssh.port")?,
        user: line(user, "ssh.user")?.filter(|user| !user.is_empty()),
        login,
    })
}

fn environment_of(value: Value, unknown: &mut Unknown) -> Result<Environment, ImportInvalid> {
    let mut table = match value {
        Value::String(name) => {
            return match name.as_str() {
                "development" => Ok(Environment::Development),
                "staging" => Ok(Environment::Staging),
                "production" => Ok(Environment::Production),
                _ => Err(bad("environment")),
            };
        }
        Value::Table(table) => table,
        _ => return Err(bad("environment")),
    };
    let name = table.remove("name");
    let color = table.remove("color");
    unknown.add(&table);
    let color = match line(color, "environment.color")? {
        None => EnvironmentColor::Gray,
        Some(wanted) => {
            let known = COLORS.into_iter().find(|(name, _)| *name == wanted);
            known.ok_or_else(|| bad("environment.color"))?.1
        }
    };
    let name = required_text(name, "environment.name")?;
    Environment::Custom { name, color }
        .checked()
        .map_err(|_| bad("environment.name"))
}

fn missing(field: &str) -> ImportInvalid {
    ImportInvalid::Missing {
        field: field.to_owned(),
    }
}

fn bad(field: &str) -> ImportInvalid {
    ImportInvalid::BadValue {
        field: field.to_owned(),
    }
}

/// A one-line text, trimmed as the connection form does; its fields take no control character.
fn line(value: Option<Value>, field: &str) -> Result<Option<String>, ImportInvalid> {
    match value {
        None => Ok(None),
        Some(Value::String(text)) if !text.chars().any(char::is_control) => {
            Ok(Some(text.trim().to_owned()))
        }
        Some(_) => Err(bad(field)),
    }
}

fn required_line(value: Option<Value>, field: &str) -> Result<String, ImportInvalid> {
    line(value, field)?.ok_or_else(|| missing(field))
}

fn required_text(value: Option<Value>, field: &str) -> Result<String, ImportInvalid> {
    let text = required_line(value, field)?;
    if text.is_empty() {
        return Err(bad(field));
    }
    Ok(text)
}

fn port_of(value: Option<Value>, field: &str) -> Result<Option<u16>, ImportInvalid> {
    let Some(value) = value else {
        return Ok(None);
    };
    let port = value
        .as_integer()
        .and_then(|number| u16::try_from(number).ok())
        .filter(|port| *port != 0);
    port.map(Some).ok_or_else(|| bad(field))
}

fn flag(value: Option<Value>, field: &str) -> Result<Option<bool>, ImportInvalid> {
    value
        .map(|value| value.as_bool().ok_or_else(|| bad(field)))
        .transpose()
}
