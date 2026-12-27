//! The inputs by name, for the tests and scenarios that type into them.

use gpui::Entity;
use gpui_component::input::InputState;

use super::ConnectionDialog;

#[derive(Debug, Clone, Copy)]
// @NOTE: the scenarios fill only some of them.
#[cfg_attr(not(test), allow(dead_code))]
pub enum Field {
    Name,
    Host,
    Port,
    Database,
    User,
    Password,
    Path,
    CaFile,
    CustomName,
    SshHost,
    SshPort,
    SshUser,
    KeyFile,
    SshPassword,
}

impl ConnectionDialog {
    pub fn input(&self, field: Field) -> &Entity<InputState> {
        match field {
            Field::Name => &self.name,
            Field::Host => &self.host,
            Field::Port => &self.port,
            Field::Database => &self.database,
            Field::User => &self.user,
            Field::Password => &self.password,
            Field::Path => &self.path,
            Field::CaFile => &self.ca_file,
            Field::CustomName => &self.custom_name,
            Field::SshHost => &self.ssh.host,
            Field::SshPort => &self.ssh.port,
            Field::SshUser => &self.ssh.user,
            Field::KeyFile => &self.ssh.key_file,
            Field::SshPassword => &self.ssh.password,
        }
    }
}
