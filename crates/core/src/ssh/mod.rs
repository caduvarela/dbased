//! SSH tunnels (docs/PROJECT.md Part 28). This is the only module that uses `russh`.

mod config;
mod config_paths;
mod error;
mod host_keys;
mod socket;

pub use config::{AddressFamily, AgentChoice, ResolvedServer, ServerRequest, SshEnvironment};
pub use error::{LoginProblem, SecretKind, SshError, Unsupported};
pub use host_keys::{HostKey, KnownKey, forget_host_key, trust_host_key};
pub use socket::{Endpoint, remove_stale_sockets};
