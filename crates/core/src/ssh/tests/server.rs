//! A small SSH server whose rules a test sets, and that records what the client sent.

#![allow(clippy::unwrap_used)]

use std::borrow::Cow;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::{PrivateKey, PublicKey};
use russh::server::{self, Auth, Handler, Msg, PublicKeyOffer, Response, Session};
use russh::{Channel, ChannelOpenFailure, MethodKind, MethodSet};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use super::PASSWORD;

#[derive(Clone)]
pub(crate) struct Rules {
    pub host_keys: Vec<PrivateKey>,
    pub methods: Vec<MethodKind>,
    pub authorized: Vec<PublicKey>,
    /// The questions of "keyboard-interactive", each with whether it echoes.
    pub questions: Vec<(&'static str, bool)>,
    pub forwarding: bool,
    /// Names the server resolves as its own network would, each with what they stand for.
    pub aliases: Vec<(&'static str, &'static str)>,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            host_keys: vec![super::key(1)],
            methods: vec![MethodKind::Password, MethodKind::PublicKey],
            authorized: Vec::new(),
            questions: vec![("Password: ", false)],
            forwarding: true,
            aliases: Vec::new(),
        }
    }
}

/// Everything the client sent to log in or to open channels.
#[derive(Debug, Default)]
pub(crate) struct Seen {
    /// One per secret or key sent.
    pub attempts: Vec<String>,
    pub channels: usize,
}

pub(crate) struct TestServer {
    pub port: u16,
    pub rules: Arc<Mutex<Rules>>,
    pub seen: Arc<Mutex<Seen>>,
    accepting: JoinHandle<()>,
    sessions: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl TestServer {
    pub(crate) async fn start(rules: Rules) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let rules = Arc::new(Mutex::new(rules));
        let seen = Arc::new(Mutex::new(Seen::default()));
        let sessions = Arc::new(Mutex::new(Vec::new()));
        let (shared_rules, shared_seen, shared_sessions) =
            (rules.clone(), seen.clone(), sessions.clone());
        let accepting = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                // @NOTE: read at each connection, so a test can change the server.
                let rules = shared_rules.lock().unwrap().clone();
                let session = serve(stream, rules, shared_seen.clone());
                shared_sessions.lock().unwrap().push(tokio::spawn(session));
            }
        });
        Self {
            port,
            rules,
            seen,
            accepting,
            sessions,
        }
    }

    pub(crate) fn attempts(&self) -> Vec<String> {
        self.seen.lock().unwrap().attempts.clone()
    }

    pub(crate) fn channels(&self) -> usize {
        self.seen.lock().unwrap().channels
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.accepting.abort();
        for session in self.sessions.lock().unwrap().drain(..) {
            session.abort();
        }
    }
}

async fn serve(stream: TcpStream, rules: Rules, seen: Arc<Mutex<Seen>>) {
    let mut methods = MethodSet::empty();
    for method in &rules.methods {
        methods.push(*method);
    }
    let mut config = server::Config::default();
    config.keys = rules.host_keys.clone();
    config.methods = methods;
    config.auth_rejection_time = Duration::from_millis(1);
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    let client = Client { rules, seen };
    if let Ok(session) = server::run_stream(Arc::new(config), stream, client).await {
        session.await.ok();
    }
}

struct Client {
    rules: Rules,
    seen: Arc<Mutex<Seen>>,
}

impl Client {
    fn record(&self, attempt: impl Into<String>) {
        self.seen.lock().unwrap().attempts.push(attempt.into());
    }

    fn knows(&self, key: &PublicKey) -> bool {
        self.rules
            .authorized
            .iter()
            .any(|known| known.key_data() == key.key_data())
    }
}

fn decide(accept: bool) -> Result<Auth, russh::Error> {
    Ok(if accept { Auth::Accept } else { Auth::reject() })
}

impl Handler for Client {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, password: &str) -> Result<Auth, Self::Error> {
        self.record(format!("password:{password}"));
        decide(password == PASSWORD)
    }

    async fn auth_publickey_offered(
        &mut self,
        _: &str,
        offer: PublicKeyOffer<'_>,
    ) -> Result<Auth, Self::Error> {
        self.record("publickey");
        decide(self.knows(offer.public_key))
    }

    async fn auth_publickey(
        &mut self,
        _: &str,
        key: server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        decide(self.knows(key.public_key))
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        _: &str,
        _: &str,
        response: Option<Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        let Some(response) = response else {
            let prompts: Vec<(Cow<'static, str>, bool)> = self
                .rules
                .questions
                .iter()
                .map(|(prompt, echo)| (Cow::Borrowed(*prompt), *echo))
                .collect();
            return Ok(Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: prompts.into(),
            });
        };
        let answers: Vec<String> = response
            .map(|answer| String::from_utf8_lossy(&answer).into_owned())
            .collect();
        self.record(format!("answers:{}", answers.join(",")));
        decide(answers == [PASSWORD])
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host: &str,
        port: u32,
        _: &str,
        _: u32,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        self.seen.lock().unwrap().channels += 1;
        if !self.rules.forwarding {
            reply
                .reject(ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return Ok(());
        }
        let alias = self.rules.aliases.iter().find(|(name, _)| *name == host);
        let address = alias.map_or(host, |(_, address)| *address);
        let target = TcpStream::connect((address.to_string(), port as u16)).await;
        let Ok(mut target) = target else {
            reply.reject(ChannelOpenFailure::ConnectFailed).await;
            return Ok(());
        };
        reply.accept().await;
        tokio::spawn(async move {
            let mut stream = channel.into_stream();
            tokio::io::copy_bidirectional(&mut stream, &mut target)
                .await
                .ok();
        });
        Ok(())
    }
}
