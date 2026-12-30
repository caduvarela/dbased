//! The service's side of SSH with a scripted driver: what is saved and forgotten, what is
//! handed to the connector, and what a dropped tunnel does (docs/PROJECT.md 28.6 and 28.8).

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, ConnectionState, Endpoint, ErrorKind, Event,
    ExecuteTarget, HostKey, Parameter, ParameterValue, Parameters, PasswordSource, PasswordUpdate,
    RequestId, ServerKind, SshLogin, SshTunnel, TabId, TransactionMode,
};
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::watch;

use super::SecretStore;
use super::test_support::{Harness, ScriptedConnector, settings};

const TAB: TabId = TabId(1);

fn tunnelled(login: SshLogin) -> ConnectionSettings {
    let mut settings = settings("behind");
    let Endpoint::Server(server) = &mut settings.endpoint else {
        unreachable!("a server connection");
    };
    server.ssh = Some(SshTunnel {
        host: "bastion".into(),
        port: None,
        user: Some("ana".into()),
        login,
    });
    settings
}

fn text(secret: &str) -> SecretString {
    SecretString::from(secret)
}

async fn save(
    harness: &Harness,
    request: u64,
    id: Option<ConnectionId>,
    settings: ConnectionSettings,
    (password, ssh_secret): (PasswordUpdate, PasswordUpdate),
) -> Vec<Event> {
    let command = Command::SaveConnection {
        request: RequestId(request),
        id,
        settings,
        password,
        ssh_secret,
        folder: None,
    };
    harness.request(command, RequestId(request)).await
}

fn saved_id(events: &[Event]) -> ConnectionId {
    match events.last() {
        Some(Event::ConnectionSaved { id, .. }) => *id,
        other => panic!("not saved: {other:?}"),
    }
}

fn flag(events: &[Event]) -> bool {
    let listed = events.iter().rev().find_map(|event| match event {
        Event::ConnectionsChanged { connections, .. } => connections.last(),
        _ => None,
    });
    listed.expect("a list").ssh_secret_saved
}

fn ssh_saved(harness: &Harness, id: ConnectionId) -> Option<String> {
    let secret = harness.secrets.get_ssh(id).unwrap();
    secret.map(|secret| secret.expose_secret().to_owned())
}

async fn connect(
    harness: &Harness,
    request: u64,
    id: ConnectionId,
    password: PasswordSource,
    ssh_secret: PasswordSource,
) -> Vec<Event> {
    let command = Command::Connect {
        request: RequestId(request),
        id,
        password,
        ssh_secret,
    };
    harness.request(command, RequestId(request)).await
}

/// What the connector was given, call by call.
fn secrets_given(harness: &Harness) -> Vec<Option<String>> {
    let options = harness.connector.options_given.lock().unwrap();
    options
        .iter()
        .map(|options| {
            let secret = options.ssh_secret.as_ref();
            secret.map(|secret| secret.expose_secret().to_owned())
        })
        .collect()
}

#[tokio::test]
async fn the_ssh_secret_is_saved_apart_and_forgotten_with_its_login() {
    let harness = Harness::new().await;
    let secrets = (
        PasswordUpdate::Save(text("database")),
        PasswordUpdate::Save(text("phrase")),
    );
    let events = save(&harness, 1, None, tunnelled(SshLogin::MyKeys), secrets).await;
    let id = saved_id(&events);
    assert!(flag(&events));
    assert_eq!(ssh_saved(&harness, id).as_deref(), Some("phrase"));

    let keep = || (PasswordUpdate::Keep, PasswordUpdate::Keep);
    let events = save(&harness, 2, Some(id), tunnelled(SshLogin::MyKeys), keep()).await;
    assert!(flag(&events));

    let events = save(&harness, 3, Some(id), tunnelled(SshLogin::Password), keep()).await;
    assert!(!flag(&events));
    assert_eq!(ssh_saved(&harness, id), None);

    let again = (PasswordUpdate::Keep, PasswordUpdate::Save(text("word")));
    save(&harness, 4, Some(id), tunnelled(SshLogin::Password), again).await;
    let events = save(&harness, 5, Some(id), settings("behind"), keep()).await;
    assert!(!flag(&events));
    assert_eq!(ssh_saved(&harness, id), None);
    assert!(harness.secrets.get(id).unwrap().is_some());
}

#[tokio::test]
async fn deleting_a_connection_deletes_both_secrets() {
    let harness = Harness::new().await;
    let secrets = (
        PasswordUpdate::Save(text("database")),
        PasswordUpdate::Save(text("phrase")),
    );
    let events = save(&harness, 1, None, tunnelled(SshLogin::Password), secrets).await;
    let id = saved_id(&events);

    let delete = Command::DeleteConnection {
        request: RequestId(2),
        id,
    };
    harness.request(delete, RequestId(2)).await;

    assert_eq!(ssh_saved(&harness, id), None);
    assert!(harness.secrets.get(id).unwrap().is_none());
}

#[tokio::test]
async fn what_could_not_be_loaded_again_is_not_saved() {
    let harness = Harness::new().await;
    let keep = || (PasswordUpdate::Keep, PasswordUpdate::Keep);
    let mut no_host = tunnelled(SshLogin::MyKeys);
    let mut no_port = tunnelled(SshLogin::MyKeys);
    let no_file = tunnelled(SshLogin::KeyFile(PathBuf::new()));
    for (settings, host, port) in [(&mut no_host, " ", None), (&mut no_port, "b", Some(0))] {
        if let Endpoint::Server(server) = &mut settings.endpoint
            && let Some(ssh) = &mut server.ssh
        {
            ssh.host = host.into();
            ssh.port = port;
        }
    }
    let without_ssh = (PasswordUpdate::Keep, PasswordUpdate::Save(text("x")));

    let cases = [
        (no_host, keep()),
        (no_port, keep()),
        (no_file, keep()),
        (settings("direct"), without_ssh),
    ];
    for (request, (settings, secrets)) in cases.into_iter().enumerate() {
        let events = save(&harness, 10 + request as u64, None, settings, secrets).await;
        assert!(
            matches!(events.last(), Some(Event::RequestFailed { error, .. })
                if error.kind == ErrorKind::Configuration),
            "{request}: {events:?}"
        );
    }
}

#[tokio::test]
async fn the_connector_gets_the_saved_or_typed_secret_and_the_keepalive() {
    let harness = Harness::new().await;
    let secrets = (
        PasswordUpdate::Save(text("database")),
        PasswordUpdate::Save(text("phrase")),
    );
    let events = save(&harness, 1, None, tunnelled(SshLogin::Password), secrets).await;
    let id = saved_id(&events);
    connect(
        &harness,
        2,
        id,
        PasswordSource::Saved,
        PasswordSource::Saved,
    )
    .await;

    // @NOTE: an edited login must not be tried with the secret of the saved one.
    let test = Command::TestConnection {
        request: RequestId(3),
        id: Some(id),
        settings: tunnelled(SshLogin::MyKeys),
        password: PasswordSource::Saved,
        ssh_secret: PasswordSource::Saved,
    };
    harness.request(test, RequestId(3)).await;

    assert_eq!(secrets_given(&harness), [Some("phrase".to_owned()), None]);
    let options = harness.connector.options_given.lock().unwrap();
    assert_eq!(
        options[0].keepalive.map(|interval| interval.as_secs()),
        Some(15)
    );
    assert_eq!(
        options[0].known_hosts,
        harness.config_path.with_file_name("known_hosts")
    );
}

/// A tunnelled connection opened with secrets typed for this time only, a tab inside a
/// transaction, and the switch that pulls the cable.
pub(super) struct Dropped {
    pub(super) harness: Harness,
    pub(super) id: ConnectionId,
    pub(super) cable: watch::Sender<bool>,
}

pub(super) async fn open_with_a_transaction() -> Dropped {
    open_with_a_transaction_on(ServerKind::Postgres).await
}

async fn open_with_a_transaction_on(kind: ServerKind) -> Dropped {
    let (cable, _) = watch::channel(false);
    let connector = ScriptedConnector {
        tunnel: Some(cable.clone()),
        ..ScriptedConnector::default()
    };
    let harness = Harness::with_connector(connector).await;
    let keep = (PasswordUpdate::Keep, PasswordUpdate::Keep);
    let mut settings = tunnelled(SshLogin::Password);
    if let Endpoint::Server(server) = &mut settings.endpoint {
        server.kind = kind;
    }
    let events = save(&harness, 1, None, settings, keep).await;
    let id = saved_id(&events);
    let typed = |secret| PasswordSource::Typed(text(secret));
    connect(&harness, 2, id, typed("database"), typed("once")).await;
    harness
        .send(Command::OpenTab {
            tab: TAB,
            connection: id,
        })
        .await;
    harness
        .send(Command::SetTransactionMode {
            tab: TAB,
            mode: Some(TransactionMode::Smart),
        })
        .await;
    run(&harness, 3, "insert 1").await;
    Dropped { harness, id, cable }
}

async fn run(harness: &Harness, request: u64, script: &str) -> Vec<Event> {
    run_with(harness, request, script, Parameters::AsWritten).await
}

async fn run_with(
    harness: &Harness,
    request: u64,
    script: &str,
    parameters: Parameters,
) -> Vec<Event> {
    let command = Command::Execute {
        request: RequestId(request),
        tab: TAB,
        script: script.into(),
        target: ExecuteTarget::All,
        confirmed: true,
        parameters,
    };
    harness.send(command).await;
    let mut seen = Vec::new();
    loop {
        let event = harness.next_event().await;
        let done = matches!(
            &event,
            Event::ExecutionFinished { request: ended, .. }
            | Event::RequestFailed { request: ended, .. } if ended.0 == request
        );
        seen.push(event);
        if done {
            return seen;
        }
    }
}

pub(super) fn losses(events: &[Event]) -> usize {
    let lost = |event: &&Event| matches!(event, Event::Error { error } if matches!(error.kind, ErrorKind::SshLost(_)));
    events.iter().filter(lost).count()
}

#[tokio::test]
async fn a_dropped_tunnel_is_told_once_and_the_next_run_reconnects_once() {
    let dropped = open_with_a_transaction().await;
    let harness = &dropped.harness;

    dropped.cable.send_replace(true);
    let mut seen = Vec::new();
    while !seen
        .iter()
        .any(|event| matches!(event, Event::ChangesLost { .. }))
        || losses(&seen) == 0
    {
        seen.push(harness.next_event().await);
    }
    assert_eq!(losses(&seen), 1);
    assert!(seen.contains(&Event::ConnectionStateChanged {
        id: dropped.id,
        state: ConnectionState::Disconnected,
    }));
    assert_eq!(harness.connector.connects.load(Ordering::SeqCst), 1);

    dropped.cable.send_replace(false);
    let again = run(harness, 4, "rows 1").await;

    assert_eq!(losses(&again), 0, "{again:?}");
    assert_eq!(harness.connector.connects.load(Ordering::SeqCst), 2);
    assert_eq!(
        secrets_given(harness),
        [Some("once".to_owned()), Some("once".to_owned())]
    );
    let executed = harness.connector.sessions.executed.lock().unwrap().clone();
    assert_eq!(executed, ["insert 1", "rows 1"]);
}

#[tokio::test]
async fn a_dropped_tunnel_runs_a_statement_with_values_once() {
    let dropped = open_with_a_transaction_on(ServerKind::MySql).await;
    let harness = &dropped.harness;

    dropped.cable.send_replace(true);
    let mut seen = Vec::new();
    while losses(&seen) == 0 {
        seen.push(harness.next_event().await);
    }
    dropped.cable.send_replace(false);
    let again = run_with(harness, 4, "rows :a", values_of(":a")).await;

    assert_eq!(losses(&again), 0, "{again:?}");
    assert_eq!(harness.connector.connects.load(Ordering::SeqCst), 2);
    let sessions = &harness.connector.sessions;
    let executed = sessions.executed.lock().unwrap().clone();
    assert_eq!(executed, ["insert 1", "rows :a"]);
    assert_eq!(*sessions.values_sent.lock().unwrap(), [0, 1]);
}

#[tokio::test]
async fn an_error_position_is_reported_in_the_typed_text() {
    let dropped = open_with_a_transaction_on(ServerKind::MySql).await;
    // @NOTE: sent as `at 8 ? x`, where the `x` is the eighth character.
    let script = "at 8 :customer x";

    let events = run_with(&dropped.harness, 4, script, values_of(":customer")).await;

    let position = events.iter().find_map(|event| match event {
        Event::ResultFinished { outcome, .. } => outcome.error.as_ref()?.position,
        _ => None,
    });
    let typed = u32::try_from(script.find('x').unwrap()).unwrap() + 1;
    assert_eq!(position, Some(typed), "{events:?}");
}

fn values_of(name: &str) -> Parameters {
    Parameters::Values(vec![Parameter {
        name: name.to_owned(),
        value: ParameterValue::Null,
        secret: false,
    }])
}

#[tokio::test]
async fn a_disconnect_forgets_what_was_typed_for_this_time_only() {
    let dropped = open_with_a_transaction().await;
    let harness = &dropped.harness;
    let disconnect = Command::Disconnect {
        request: RequestId(4),
        id: dropped.id,
    };
    harness.request(disconnect, RequestId(4)).await;

    let events = connect(
        harness,
        5,
        dropped.id,
        PasswordSource::Saved,
        PasswordSource::Saved,
    )
    .await;

    assert!(
        matches!(events.last(), Some(Event::RequestFailed { error, .. })
            if error.kind == ErrorKind::PasswordRequired),
        "{events:?}"
    );
}

#[tokio::test]
async fn a_host_key_answer_is_written_beside_the_config_file() {
    let harness = Harness::new().await;
    let key = HostKey {
        host: "bastion".into(),
        port: 2222,
        openssh: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XFSqti"
            .into(),
        fingerprint: "SHA256:shown".into(),
    };
    let file = harness.config_path.with_file_name("known_hosts");

    let trust = Command::TrustHostKey {
        request: RequestId(1),
        key: key.clone(),
    };
    let events = harness.request(trust, RequestId(1)).await;
    assert!(
        matches!(events.last(), Some(Event::RequestCompleted { .. })),
        "{events:?}"
    );
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.starts_with("[bastion]:2222 ssh-ed25519 "), "{saved}");

    let forget = Command::ForgetHostKey {
        request: RequestId(2),
        key,
    };
    harness.request(forget, RequestId(2)).await;
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "");
}

#[test]
fn the_secret_stays_out_of_debug_output() {
    let options = super::ConnectOptions {
        timeout: std::time::Duration::from_secs(1),
        ssh_secret: Some(text("hunter2")),
        keepalive: None,
        known_hosts: PathBuf::from("known_hosts"),
        server: Default::default(),
    };
    assert!(!format!("{options:?}").contains("hunter2"));
}
