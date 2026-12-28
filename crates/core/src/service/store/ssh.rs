//! The `[connections.ssh]` table (docs/PROJECT.md 28.8). A table that is there and cannot be
//! understood fails the load: read as absent, it would connect directly and send the password
//! there.

use dbased_commands::CoreSentence;
use std::path::PathBuf;

use dbased_commands::{SshLogin, SshTunnel};
use serde::Deserialize;
use toml_edit::{Item, Table};

use super::edit::{put, put_optional_in};
use crate::CoreError;

const SSH: &str = "ssh";

#[derive(Deserialize)]
pub(super) struct SshRecord {
    host: String,
    port: Option<u16>,
    user: Option<String>,
    #[serde(default)]
    login: LoginRecord,
    key_file: Option<String>,
    #[serde(default)]
    pub(super) secret_saved: bool,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum LoginRecord {
    #[default]
    Keys,
    KeyFile,
    Password,
}

impl SshRecord {
    pub(super) fn decode(self, id: u64) -> Result<SshTunnel, CoreError> {
        let login = match self.login {
            LoginRecord::Keys => SshLogin::MyKeys,
            LoginRecord::Password => SshLogin::Password,
            LoginRecord::KeyFile => {
                let file = self.key_file.filter(|file| !file.is_empty());
                let file = file.ok_or_else(|| damaged(id, "key_file"))?;
                SshLogin::KeyFile(PathBuf::from(file))
            }
        };
        if self.host.trim().is_empty() {
            return Err(damaged(id, "host"));
        }
        if self.port == Some(0) {
            return Err(damaged(id, "port"));
        }
        Ok(SshTunnel {
            host: self.host,
            port: self.port,
            user: self.user,
            login,
        })
    }
}

fn damaged(id: u64, field: &str) -> CoreError {
    CoreError::Storage(format!(
        "invalid [[connections]]: connection {id} has no usable `ssh.{field}`"
    ))
}

/// Removes the table without a tunnel, and otherwise changes only its keys.
pub(super) fn write(
    connection: &mut Table,
    tunnel: Option<&SshTunnel>,
    secret_saved: bool,
) -> Result<(), CoreError> {
    let Some(tunnel) = tunnel else {
        connection.remove(SSH);
        return Ok(());
    };
    let table = connection
        .entry(SSH)
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_like_mut()
        .ok_or_else(|| CoreError::Storage(format!("`{SSH}` is not a table")))?;
    let (login, key_file) = match &tunnel.login {
        SshLogin::MyKeys => ("keys", None),
        SshLogin::Password => ("password", None),
        SshLogin::KeyFile(file) => {
            let file = file
                .to_str()
                .ok_or_else(|| CoreError::Storage(CoreSentence::NotUtf8Key.english().to_owned()))?;
            ("key-file", Some(file))
        }
    };
    put(table, "host", tunnel.host.as_str().into());
    put_optional_in(
        table,
        "port",
        tunnel.port.map(|port| i64::from(port).into()),
    );
    put_optional_in(table, "user", tunnel.user.as_deref().map(Into::into));
    put(table, "login", login.into());
    put_optional_in(table, "key_file", key_file.map(Into::into));
    put(table, "secret_saved", secret_saved.into());
    Ok(())
}
