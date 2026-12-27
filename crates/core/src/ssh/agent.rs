//! The SSH agent, which signs without giving its keys away. No agent is not an error.

use russh::keys::PublicKey;
use russh::keys::agent::AgentIdentity;
use russh::keys::agent::client::{AgentClient, AgentStream};

use super::config::{AgentChoice, SshEnvironment};

pub(crate) type Agent = AgentClient<Box<dyn AgentStream + Send + Unpin>>;

/// An agent that answered, with the plain keys it holds. Certificates are not supported.
pub(crate) async fn connect(
    environment: &SshEnvironment,
    choice: &AgentChoice,
) -> Option<(Agent, Vec<PublicKey>)> {
    if *choice == AgentChoice::Disabled {
        return None;
    }
    // @NOTE: a stuck agent must not keep the key files from being tried.
    let listed = async {
        let mut agent = open(environment, choice).await?;
        let identities = agent.request_identities().await.ok()?;
        let keys = identities
            .into_iter()
            .filter_map(|identity| match identity {
                AgentIdentity::PublicKey { key, .. } => Some(key),
                AgentIdentity::Certificate { .. } => None,
            })
            .collect();
        Some((agent, keys))
    };
    tokio::time::timeout(environment.connect_timeout, listed)
        .await
        .ok()
        .flatten()
}

#[cfg(unix)]
async fn open(environment: &SshEnvironment, choice: &AgentChoice) -> Option<Agent> {
    let path = match choice {
        AgentChoice::Path(path) => path,
        _ => environment.system_agent.as_ref()?,
    };
    let client = AgentClient::connect_uds(path).await.ok()?;
    Some(client.dynamic())
}

/// The system's pipe, or the one the config names; then Pageant.
#[cfg(windows)]
async fn open(environment: &SshEnvironment, choice: &AgentChoice) -> Option<Agent> {
    let pipe = match choice {
        AgentChoice::Path(path) => Some(path),
        _ => environment.system_agent.as_ref(),
    };
    if let Some(pipe) = pipe
        && let Ok(client) = AgentClient::connect_named_pipe(pipe).await
    {
        return Some(client.dynamic());
    }
    if *choice != AgentChoice::Default || !environment.try_pageant {
        return None;
    }
    let client = AgentClient::connect_pageant().await.ok()?;
    Some(client.dynamic())
}
