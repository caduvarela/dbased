//! What `~/.ssh/config` says about a server, asked from the system with `ssh -G`
//! (docs/PROJECT.md 28.3). It runs only on connect and test: `Match exec` runs commands.

use std::collections::HashMap;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

use super::config_paths::{Tokens, expand, split_list};
use super::error::{SshError, Unsupported};

const DEFAULT_PORT: u16 = 22;
/// The files tried when neither the form nor the config names one, in this order.
const DEFAULT_KEYS: [&str; 3] = ["id_ed25519", "id_ecdsa", "id_rsa"];
/// Every name `ssh` itself puts in the list of default key files.
const OPENSSH_DEFAULT_KEYS: [&str; 8] = [
    "id_rsa",
    "id_ecdsa",
    "id_ecdsa_sk",
    "id_ed25519",
    "id_ed25519_sk",
    "id_xmss",
    "id_dsa",
    "id_mldsa_ed25519",
];
/// Options that change where or how to connect and that DBased cannot do.
const REFUSED_OPTIONS: [(&str, &str); 7] = [
    ("proxyjump", "ProxyJump"),
    ("proxycommand", "ProxyCommand"),
    ("knownhostscommand", "KnownHostsCommand"),
    ("revokedhostkeys", "RevokedHostKeys"),
    ("bindaddress", "BindAddress"),
    ("bindinterface", "BindInterface"),
    ("certificatefile", "CertificateFile"),
];
const PKCS11: (&str, &str) = ("pkcs11provider", "PKCS11Provider");

/// What `core::ssh` takes from the outside, so that tests can give their own.
#[derive(Clone)]
pub struct SshEnvironment {
    /// `ssh`, looked up in `PATH`.
    pub ssh_program: PathBuf,
    /// Given to `ssh -F`; `None` reads the user's and the system's config.
    pub config_file: Option<PathBuf>,
    pub home: PathBuf,
    pub variables: HashMap<String, String>,
    /// Where the agent listens when the config names none: `SSH_AUTH_SOCK`, or on Windows the
    /// system's pipe.
    pub system_agent: Option<PathBuf>,
    /// Windows: ask Pageant when the pipe gives no agent.
    pub try_pageant: bool,
    /// Ours, beside `config.toml`. The only one written.
    pub own_known_hosts: PathBuf,
    /// For each step of a connection.
    pub connect_timeout: Duration,
    /// `None` is off.
    pub keepalive: Option<Duration>,
}

impl SshEnvironment {
    pub fn from_system(
        home: PathBuf,
        own_known_hosts: PathBuf,
        connect_timeout: Duration,
        keepalive: Option<Duration>,
    ) -> Self {
        let variables = std::env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
            .collect::<HashMap<String, String>>();
        let system_agent = if cfg!(windows) {
            Some(PathBuf::from(r"\\.\pipe\openssh-ssh-agent"))
        } else {
            variables.get("SSH_AUTH_SOCK").map(PathBuf::from)
        };
        Self {
            system_agent,
            try_pageant: cfg!(windows),
            ssh_program: PathBuf::from("ssh"),
            config_file: None,
            home,
            variables,
            own_known_hosts,
            connect_timeout,
            keepalive,
        }
    }

    fn local_user(&self) -> String {
        ["USER", "USERNAME", "LOGNAME"]
            .iter()
            .find_map(|name| self.variables.get(*name))
            .cloned()
            .unwrap_or_default()
    }
}

// @NOTE: the variables may hold anybody's secrets.
impl fmt::Debug for SshEnvironment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SshEnvironment")
            .field("ssh_program", &self.ssh_program)
            .field("config_file", &self.config_file)
            .field("own_known_hosts", &self.own_known_hosts)
            .finish_non_exhaustive()
    }
}

/// The server as the form names it. What is set here wins over the config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerRequest {
    /// A host, or a name of `~/.ssh/config`.
    pub name: String,
    pub port: Option<u16>,
    pub user: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressFamily {
    Any,
    Ipv4,
    Ipv6,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentChoice {
    /// `SSH_AUTH_SOCK`; on Windows the system's pipe, then Pageant.
    Default,
    Disabled,
    Path(PathBuf),
}

/// Where to connect and with what, after the form and the config.
#[derive(Debug, Clone)]
pub struct ResolvedServer {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub identity_files: Vec<PathBuf>,
    /// `IdentitiesOnly`: of the agent, only the keys of `identity_files`.
    pub identities_only: bool,
    pub agent: AgentChoice,
    /// The user's and the system's, only ever read.
    pub known_hosts: Vec<PathBuf>,
    pub host_key_alias: Option<String>,
    pub address_family: AddressFamily,
    /// `StrictHostKeyChecking yes`: an unknown server is not to be added.
    pub strict_host_keys: bool,
    /// A config file that was not read because `ssh` is not installed.
    pub ignored_config: Option<PathBuf>,
}

impl ResolvedServer {
    /// The name and port the server's key is saved under.
    pub(crate) fn host_key_name(&self) -> (String, u16) {
        match &self.host_key_alias {
            Some(alias) => (alias.clone(), DEFAULT_PORT),
            None => (self.host.clone(), self.port),
        }
    }
}

pub(crate) async fn resolve(
    environment: &SshEnvironment,
    request: &ServerRequest,
) -> Result<ResolvedServer, SshError> {
    check_name(&request.name, "")?;
    if let Some(user) = &request.user {
        // @NOTE: Windows domain users hold a backslash or a space.
        check_name(user, "\\ ")?;
    }
    match ask_ssh(environment, request).await? {
        Some(output) => from_output(environment, request, &output),
        None => Ok(without_ssh(environment, request)),
    }
}

/// The names reach a shell through `Match exec`, and a leading `-` would be an option.
fn check_name(name: &str, also_allowed: &str) -> Result<(), SshError> {
    let forbidden = |character: char| {
        !also_allowed.contains(character)
            && (character.is_whitespace()
                || character.is_control()
                || "'\"\\`$;&|<>(){}*?!#,".contains(character))
    };
    if name.is_empty() || name.starts_with('-') || name.chars().any(forbidden) {
        return Err(SshError::Unsupported(Unsupported::ServerName(
            name.to_string(),
        )));
    }
    Ok(())
}

/// `None` when there is no `ssh` to ask.
async fn ask_ssh(
    environment: &SshEnvironment,
    request: &ServerRequest,
) -> Result<Option<String>, SshError> {
    let mut command = Command::new(&environment.ssh_program);
    command.arg("-G");
    if let Some(file) = &environment.config_file {
        command.arg("-F").arg(file);
    }
    if let Some(user) = &request.user {
        command.arg("-l").arg(user);
    }
    if let Some(port) = request.port {
        command.arg("-p").arg(port.to_string());
    }
    command.arg("--").arg(&request.name);
    command.stdin(Stdio::null()).kill_on_drop(true);
    // @NOTE: CREATE_NO_WINDOW, or a console window flashes over the app.
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);

    let output = tokio::time::timeout(environment.connect_timeout, command.output())
        .await
        .map_err(|_| SshError::Config("`ssh -G` did not finish in time".to_string()))?;
    let output = match output {
        Ok(output) => output,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(SshError::Config(error.to_string())),
    };
    if !output.status.success() {
        let messages = String::from_utf8_lossy(&output.stderr);
        let message = messages
            .lines()
            .rfind(|line| !line.starts_with("Pseudo-terminal"))
            .unwrap_or("`ssh -G` failed");
        return Err(SshError::Config(message.trim().to_string()));
    }
    Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned()))
}

/// The lines `name value` of `ssh -G`, in their order.
struct Options<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Options<'a> {
    fn parse(output: &'a str) -> Self {
        let lines = output
            .lines()
            .filter_map(|line| line.trim_end().split_once(' '));
        Self(lines.collect())
    }

    fn all(&self, name: &str) -> impl Iterator<Item = &'a str> {
        self.0
            .iter()
            .filter(move |(option, _)| *option == name)
            .map(|(_, value)| *value)
    }

    /// `none` means unset.
    fn get(&self, name: &str) -> Option<&'a str> {
        self.all(name).next().filter(|value| *value != "none")
    }

    fn is_yes(&self, name: &str) -> bool {
        matches!(self.get(name), Some("yes" | "true"))
    }
}

fn refuse_what_cannot_be_done(options: &Options<'_>) -> Result<(), SshError> {
    let refused = |name: &str| Err(SshError::Unsupported(Unsupported::Option(name.to_string())));
    for (option, name) in REFUSED_OPTIONS.iter().chain([&PKCS11]) {
        if options.get(option).is_some() {
            return refused(name);
        }
    }
    let canonicalizes = !matches!(
        options.get("canonicalizehostname"),
        None | Some("no" | "false")
    );
    if canonicalizes && options.get("canonicaldomains").is_some() {
        return refused("CanonicalizeHostname");
    }
    Ok(())
}

fn from_output(
    environment: &SshEnvironment,
    request: &ServerRequest,
    output: &str,
) -> Result<ResolvedServer, SshError> {
    let options = Options::parse(output);
    refuse_what_cannot_be_done(&options)?;

    let missing = |name: &str| SshError::Config(format!("`ssh -G` gave no {name}"));
    let host = options.get("hostname").ok_or_else(|| missing("hostname"))?;
    let user = options.get("user").ok_or_else(|| missing("user"))?;
    let port = options
        .get("port")
        .and_then(|port| port.parse().ok())
        .ok_or_else(|| missing("port"))?;
    let local_user = environment.local_user();
    let tokens = Tokens {
        home: &environment.home,
        host,
        port,
        user,
        local_user: &local_user,
        name: &request.name,
    };
    let path = |value: &str| expand(value, &tokens, &environment.variables);

    let listed: Vec<&str> = options.all("identityfile").collect();
    let identity_files = if is_default_list(&listed) {
        default_keys(environment)
    } else {
        listed
            .iter()
            .filter(|file| **file != "none")
            .map(|file| path(file))
            .collect::<Result<_, _>>()?
    };

    let mut known_hosts = Vec::new();
    for list in ["userknownhostsfile", "globalknownhostsfile"] {
        for file in options.get(list).map(split_list).unwrap_or_default() {
            if file != "none" {
                known_hosts.push(path(&file)?);
            }
        }
    }

    let agent = match options.all("identityagent").next() {
        None | Some("SSH_AUTH_SOCK") => AgentChoice::Default,
        Some("none") => AgentChoice::Disabled,
        Some(value) => match value
            .strip_prefix('$')
            .filter(|name| !name.starts_with('{'))
        {
            Some(name) => match environment.variables.get(name) {
                Some(socket) => AgentChoice::Path(PathBuf::from(socket)),
                None => AgentChoice::Disabled,
            },
            None => AgentChoice::Path(path(value)?),
        },
    };

    let address_family = match options.get("addressfamily") {
        Some("inet") => AddressFamily::Ipv4,
        Some("inet6") => AddressFamily::Ipv6,
        _ => AddressFamily::Any,
    };

    Ok(ResolvedServer {
        host: host.to_string(),
        port,
        user: user.to_string(),
        identity_files,
        identities_only: options.is_yes("identitiesonly"),
        agent,
        known_hosts,
        host_key_alias: options.get("hostkeyalias").map(str::to_string),
        address_family,
        strict_host_keys: options.is_yes("stricthostkeychecking"),
        ignored_config: None,
    })
}

/// Whether the config names no key file, in which case `ssh` lists its own defaults.
fn is_default_list(listed: &[&str]) -> bool {
    let is_default = |file: &&str| {
        file.strip_prefix("~/.ssh/")
            .is_some_and(|name| OPENSSH_DEFAULT_KEYS.contains(&name))
    };
    listed.len() > 1 && listed.iter().all(is_default)
}

fn default_keys(environment: &SshEnvironment) -> Vec<PathBuf> {
    let directory = environment.home.join(".ssh");
    DEFAULT_KEYS
        .iter()
        .map(|name| directory.join(name))
        .collect()
}

/// Without `ssh` the name is a plain host.
fn without_ssh(environment: &SshEnvironment, request: &ServerRequest) -> ResolvedServer {
    let (user_of_name, host) = match request.name.rsplit_once('@') {
        Some((user, host)) => (Some(user.to_string()), host),
        None => (None, request.name.as_str()),
    };
    let directory = environment.home.join(".ssh");
    let mut known_hosts = vec![
        directory.join("known_hosts"),
        directory.join("known_hosts2"),
    ];
    let system = if cfg!(windows) {
        environment
            .variables
            .get("ProgramData")
            .map(|data| PathBuf::from(data).join("ssh").join("ssh_known_hosts"))
    } else {
        Some(PathBuf::from("/etc/ssh/ssh_known_hosts"))
    };
    known_hosts.extend(system);
    let config = directory.join("config");
    ResolvedServer {
        host: host.to_string(),
        port: request.port.unwrap_or(DEFAULT_PORT),
        user: request
            .user
            .clone()
            .or(user_of_name)
            .unwrap_or_else(|| environment.local_user()),
        identity_files: default_keys(environment),
        identities_only: false,
        agent: AgentChoice::Default,
        known_hosts,
        host_key_alias: None,
        address_family: AddressFamily::Any,
        strict_host_keys: false,
        ignored_config: config.exists().then_some(config),
    }
}

#[cfg(test)]
mod tests;
