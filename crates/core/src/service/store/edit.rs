//! Changing single keys and tables with `toml_edit`, keeping the comments around them.

use dbased_commands::CoreSentence;
use dbased_commands::{
    ConnectionSettings, Endpoint, Environment, ServerKind, TlsMode, TransactionMode,
};
use toml_edit::{
    ArrayOfTables, DocumentMut, InlineTable, Item, RawString, Table, TableLike, Value,
};

use super::decode::{COLORS, READ_ONLY, TRANSACTION_MODE, environment_of, transaction_mode_of};
use super::ssh;
use crate::CoreError;

/// Sets `key` in the table named `section`, creating the table when it is missing.
pub(super) fn put_in_table(
    document: &mut DocumentMut,
    section: &str,
    key: &str,
    value: Value,
) -> Result<(), CoreError> {
    let table = document
        .entry(section)
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_like_mut()
        .ok_or_else(|| CoreError::Storage(format!("`{section}` is not a table")))?;
    put(table, key, value);
    Ok(())
}

/// Removes `key` from the table named `section`, if both are there.
pub(super) fn remove_from_table(document: &mut DocumentMut, section: &str, key: &str) {
    if let Some(table) = document.get_mut(section).and_then(Item::as_table_like_mut) {
        table.remove(key);
    }
}

/// Sets a key, leaving it untouched when it already holds the value.
pub(super) fn put(table: &mut dyn TableLike, key: &str, mut value: Value) {
    let Some(old) = table.get_mut(key).and_then(Item::as_value_mut) else {
        table.insert(key, Item::Value(value));
        return;
    };
    if holds_the_same(old, &value) {
        return;
    }
    *value.decor_mut() = old.decor().clone();
    *old = value;
}

fn holds_the_same(old: &Value, new: &Value) -> bool {
    match new {
        Value::String(text) => old.as_str() == Some(text.value()),
        Value::Integer(number) => old.as_integer() == Some(*number.value()),
        Value::Boolean(flag) => old.as_bool() == Some(*flag.value()),
        _ => false,
    }
}

fn put_optional(table: &mut Table, key: &str, value: Option<Value>) {
    put_optional_in(table, key, value);
}

pub(super) fn put_optional_in(table: &mut dyn TableLike, key: &str, value: Option<Value>) {
    match value {
        Some(value) => put(table, key, value),
        None => {
            table.remove(key);
        }
    }
}

/// The `[[name]]` entries, turned into that form if they were written inline.
pub(super) fn array<'a>(
    document: &'a mut DocumentMut,
    name: &str,
) -> Result<&'a mut ArrayOfTables, CoreError> {
    let item = document
        .entry(name)
        .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()));
    if !item.is_array_of_tables() {
        let inline = std::mem::take(item);
        *item = match inline.into_array_of_tables() {
            Ok(tables) => Item::ArrayOfTables(tables),
            Err(old) if old.as_array().is_some_and(|array| array.is_empty()) => {
                Item::ArrayOfTables(ArrayOfTables::new())
            }
            Err(old) => {
                *item = old;
                return Err(CoreError::Storage(format!(
                    "`{name}` is not a list of tables"
                )));
            }
        };
    }
    item.as_array_of_tables_mut()
        .ok_or_else(|| CoreError::Internal(format!("`{name}` is not a list of tables")))
}

fn index_of(tables: &ArrayOfTables, id: u64) -> Option<usize> {
    let wanted = i64::try_from(id).ok()?;
    let ids = tables
        .iter()
        .map(|table| table.get("id").and_then(Item::as_integer));
    ids.collect::<Vec<_>>()
        .iter()
        .rposition(|found| *found == Some(wanted))
}

/// The entry with this id, appended with only the id when there is none.
pub(super) fn entry_of<'a>(
    document: &'a mut DocumentMut,
    name: &str,
    id: u64,
) -> Result<&'a mut Table, CoreError> {
    let tables = array(document, name)?;
    let index = match index_of(tables, id) {
        Some(index) => index,
        None => {
            let wanted = i64::try_from(id)
                .map_err(|_| CoreError::Storage(format!("the id {id} is too large")))?;
            let mut table = Table::new();
            table.insert("id", toml_edit::value(wanted));
            tables.push(table);
            tables.len() - 1
        }
    };
    tables
        .get_mut(index)
        .ok_or_else(|| CoreError::Internal("a config entry vanished".to_owned()))
}

/// Removes an entry, if it is there. Comments set apart from it by a blank line are not about
/// it, so they stay.
pub(super) fn remove_entry(
    document: &mut DocumentMut,
    name: &str,
    id: u64,
) -> Result<(), CoreError> {
    let tables = array(document, name)?;
    let Some(index) = index_of(tables, id) else {
        return Ok(());
    };
    let prefix = tables
        .get(index)
        .and_then(|table| table.decor().prefix())
        .and_then(RawString::as_str)
        .unwrap_or_default();
    let apart = detached_comments(prefix).to_owned();
    tables.remove(index);
    if apart.is_empty() {
        return Ok(());
    }
    if let Some(next) = tables.get_mut(index) {
        let below = next
            .decor()
            .prefix()
            .and_then(RawString::as_str)
            .unwrap_or_default();
        let joined = format!("{apart}{}", below.trim_start_matches(['\r', '\n']));
        next.decor_mut().set_prefix(joined);
        return Ok(());
    }
    let trailing = document.trailing().as_str().unwrap_or_default();
    let joined = format!("{apart}{trailing}");
    document.set_trailing(joined);
    Ok(())
}

/// The part of the text above a table header up to its last blank line, if it holds a comment.
fn detached_comments(prefix: &str) -> &str {
    let after_blank_line = ["\n\n", "\n\r\n"]
        .iter()
        .filter_map(|blank| prefix.rfind(blank).map(|at| at + blank.len()))
        .max();
    let apart = &prefix[..after_blank_line.unwrap_or(0)];
    if apart.contains('#') { apart } else { "" }
}

/// Writes what the connection dialog holds. Keys that already say the same are not touched.
pub(super) fn write_connection(
    table: &mut Table,
    settings: &ConnectionSettings,
    password_saved: bool,
    ssh_secret_saved: bool,
) -> Result<(), CoreError> {
    put(table, "name", settings.name.as_str().into());
    write_endpoint(table, &settings.endpoint)?;
    let tunnel = match &settings.endpoint {
        Endpoint::Server(server) => server.ssh.as_ref(),
        Endpoint::File(_) => None,
    };
    ssh::write(table, tunnel, ssh_secret_saved)?;
    put(table, "password_saved", password_saved.into());
    let environment = write_environment(table, settings.environment.as_ref());
    write_confirmation(table, settings.confirm_writes, environment);
    write_transaction_mode(table, settings.transaction_mode);
    write_read_only(table, settings);
    Ok(())
}

// @NOTE: an older version reads this key in every record and ignores it for a server.
fn write_read_only(table: &mut Table, settings: &ConnectionSettings) {
    let is_file = matches!(settings.endpoint, Endpoint::File(_));
    if settings.read_only || is_file {
        put(table, READ_ONLY, settings.read_only.into());
    } else {
        table.remove(READ_ONLY);
    }
}

// @NOTE: a value that already means the same keeps its spelling.
fn write_transaction_mode(table: &mut Table, wanted: TransactionMode) {
    let written = table.get(TRANSACTION_MODE).and_then(as_toml_value);
    if written.as_ref().map(transaction_mode_of) == Some(wanted) {
        return;
    }
    let name = match wanted {
        TransactionMode::Off => None,
        TransactionMode::Smart => Some("smart".into()),
        TransactionMode::Manual => Some("manual".into()),
    };
    put_optional(table, TRANSACTION_MODE, name);
}

fn write_endpoint(table: &mut Table, endpoint: &Endpoint) -> Result<(), CoreError> {
    match endpoint {
        Endpoint::Server(server) => {
            let kind = match server.kind {
                ServerKind::Postgres => "postgres",
                ServerKind::MySql => "mysql",
            };
            let tls = match server.tls {
                TlsMode::Disable => "disable",
                TlsMode::Prefer => "prefer",
                TlsMode::Require => "require",
                TlsMode::VerifyFull => "verify-full",
            };
            let ca_file = server
                .ca_file
                .as_ref()
                .map(|file| {
                    file.to_str().ok_or_else(|| {
                        CoreError::Storage(CoreSentence::NotUtf8Certificate.english().to_owned())
                    })
                })
                .transpose()?;
            put(table, "kind", kind.into());
            put(table, "host", server.host.as_str().into());
            put(table, "port", i64::from(server.port).into());
            put(table, "user", server.user.as_str().into());
            put(table, "database", server.database.as_str().into());
            put(table, "tls", tls.into());
            put_optional(table, "ca_file", ca_file.map(Into::into));
            table.remove("path");
        }
        Endpoint::File(file) => {
            let path = file.path.to_str().ok_or_else(|| {
                CoreError::Storage(CoreSentence::NotUtf8Path.english().to_owned())
            })?;
            put(table, "kind", "sqlite".into());
            put(table, "path", path.into());
            for key in ["host", "port", "user", "database", "tls", "ca_file"] {
                table.remove(key);
            }
        }
    }
    Ok(())
}

/// What the environment now in the file says about confirming writes.
#[derive(Clone, Copy)]
struct WrittenEnvironment {
    /// Whether it confirms them unless told otherwise.
    confirms: bool,
    changed: bool,
}

fn write_environment(table: &mut Table, wanted: Option<&Environment>) -> WrittenEnvironment {
    let written = table.get("environment").and_then(as_toml_value);
    let written = written.as_ref().map(environment_of);
    // @NOTE: an unchanged value keeps its spelling, such as a hand-typed one.
    if let Some((environment, confirms)) = &written
        && Some(environment) == wanted
    {
        return WrittenEnvironment {
            confirms: *confirms,
            changed: false,
        };
    }
    put_optional(table, "environment", wanted.map(environment_value));
    WrittenEnvironment {
        confirms: wanted.is_some_and(Environment::confirms_writes_by_default),
        changed: written.is_some() || wanted.is_some(),
    }
}

// @NOTE: after a change of environment an explicit value that only repeats the default is
// dropped, so it cannot silence a later one typed by hand.
fn write_confirmation(table: &mut Table, wanted: bool, environment: WrittenEnvironment) {
    let written = table.get("confirm_writes").and_then(Item::as_bool);
    if written == Some(wanted) && !environment.changed {
        return;
    }
    let explicit = (wanted != environment.confirms).then(|| wanted.into());
    put_optional(table, "confirm_writes", explicit);
}

// @NOTE: read through the same parser as loading, whatever form the value was written in.
fn as_toml_value(item: &Item) -> Option<toml::Value> {
    let mut document = DocumentMut::new();
    let value = item.clone().into_value().ok()?;
    document.insert("value", Item::Value(value));
    let mut table = document.to_string().parse::<toml::Table>().ok()?;
    table.remove("value")
}

fn environment_value(environment: &Environment) -> Value {
    let (name, color) = match environment {
        Environment::Development => return "development".into(),
        Environment::Staging => return "staging".into(),
        Environment::Production => return "production".into(),
        Environment::Custom { name, color } => (name, color),
    };
    let mut table = InlineTable::new();
    table.insert("name", name.as_str().into());
    if let Some((color_name, _)) = COLORS.iter().find(|(_, known)| known == color) {
        table.insert("color", (*color_name).into());
    }
    Value::InlineTable(table)
}
