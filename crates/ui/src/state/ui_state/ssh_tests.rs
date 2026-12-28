//! A run that needed a secret or a key accepted, then ran (docs/PROJECT.md 28.8). The fake
//! never refuses an execute, so the refusal is played by hand.

use dbased_commands::{
    Command, ConnectionId, ConnectionState, ErrorInfo, ErrorKind, Event, ExecuteTarget, HostKey,
    IdentityProblem, NetworkCause, PasswordSource, RequestId, SshLoginProblem, SshSecret, TabId,
};
use secrecy::SecretString;

use super::tests::Harness;
use crate::state::{ssh_flow::Secret, tabs::LastRun};

const KEY_FINGERPRINT: &str = "SHA256:shown";

fn refused(harness: &mut Harness, error: ErrorInfo) -> TabId {
    let tab = harness.state.tabs.iter().next().map(|tab| tab.id);
    let tab = tab.expect("a tab is open");
    let commands = harness
        .state
        .execute(tab, "select 3".to_string(), ExecuteTarget::All);
    let Some(Command::Execute { request, .. }) = commands.last().cloned() else {
        panic!("an execute");
    };
    let replies = harness.state.apply(Event::RequestFailed { request, error });
    assert!(replies.is_empty());
    tab
}

fn ssh_error(kind: ErrorKind, identity: Option<IdentityProblem>) -> ErrorInfo {
    ErrorInfo {
        kind,
        message: "refused".to_string(),
        database: None,
        identity: identity.map(Box::new),
    }
}

fn unknown_key(may_trust: bool) -> ErrorInfo {
    let presented = HostKey {
        host: "bastion".to_string(),
        port: 22,
        openssh: "ssh-ed25519 AAAA".to_string(),
        fingerprint: KEY_FINGERPRINT.to_string(),
    };
    let identity = IdentityProblem::HostKey {
        presented,
        known: None,
        may_trust,
    };
    ssh_error(ErrorKind::SshHostKeyUnknown, Some(identity))
}

fn ran_after(harness: &mut Harness, tab: TabId, commands: Vec<Command>) {
    harness.run(commands);
    let tab = harness.state.tabs.get(tab).expect("the tab");
    assert_eq!(tab.results.len(), 1, "the script ran after connecting");
}

#[test]
fn a_run_carries_on_after_the_ssh_secret() {
    let mut harness = Harness::new();
    let tab = refused(
        &mut harness,
        ssh_error(ErrorKind::SshSecretRequired(SshSecret::Password), None),
    );
    let prompt = harness.state.flow.questions.password_prompt.take();
    let prompt = prompt.expect("a prompt");

    let secret = SecretString::from("open sesame");
    let commands = harness.state.submit_secret(prompt, secret, false);

    assert!(matches!(
        commands.as_slice(),
        [Command::Connect {
            id: ConnectionId(1),
            password: PasswordSource::Saved,
            ssh_secret: PasswordSource::Typed(_),
            ..
        }]
    ));
    ran_after(&mut harness, tab, commands);
}

#[test]
fn a_run_carries_on_after_the_key_is_trusted() {
    let mut harness = Harness::new();
    let tab = refused(&mut harness, unknown_key(true));
    let question = harness.state.flow.questions.host_key.take();
    let question = question.expect("a question");

    let commands = harness.state.trust_host_key(question);

    let [Command::TrustHostKey { key, .. }] = commands.as_slice() else {
        panic!("{commands:?}");
    };
    assert_eq!(key.fingerprint, KEY_FINGERPRINT, "the key that was shown");
    ran_after(&mut harness, tab, commands);
}

#[test]
fn a_key_that_may_not_be_trusted_never_is() {
    let mut harness = Harness::new();
    refused(&mut harness, unknown_key(false));
    let question = harness.state.flow.questions.host_key.take();
    let question = question.expect("a question");

    assert!(harness.state.trust_host_key(question.clone()).is_empty());
    assert!(harness.state.forget_host_key(question).is_empty());
}

#[test]
fn a_connect_that_fails_otherwise_asks_nothing() {
    let mut harness = Harness::new();
    let commands = harness.state.connect(ConnectionId(1));
    let Some(Command::Connect { request, .. }) = commands.first() else {
        panic!("a connect");
    };
    let request: RequestId = *request;

    harness.state.apply(Event::RequestFailed {
        request,
        error: ssh_error(
            ErrorKind::SshLoginRefused(SshLoginProblem::KeysRejected),
            None,
        ),
    });

    assert!(harness.state.flow.questions.password_prompt.is_none());
    assert!(harness.state.flow.questions.host_key.is_none());
    assert!(harness.state.notice.is_some());
}

#[test]
fn a_wrong_passphrase_on_connect_is_asked_for_again() {
    let mut harness = Harness::new();
    let problem = SshLoginProblem::WrongPassphrase("/keys/work".into());
    let wrong = ErrorKind::SshLoginRefused(problem);
    let tab = refused(&mut harness, ssh_error(wrong, None));
    let prompt = harness.state.flow.questions.password_prompt.take();
    let prompt = prompt.expect("a prompt");
    assert!(prompt.wrong);
    assert_eq!(prompt.detail.as_deref(), Some("/keys/work"));

    let secret = SecretString::from("open sesame");
    let commands = harness.state.submit_secret(prompt, secret, false);

    assert!(matches!(
        commands.as_slice(),
        [Command::Connect {
            ssh_secret: PasswordSource::Typed(_),
            ..
        }]
    ));
    ran_after(&mut harness, tab, commands);
}

#[test]
fn a_connect_that_succeeds_clears_the_old_trouble_and_nothing_else() {
    let mut harness = Harness::new();
    let connected = Event::ConnectionStateChanged {
        id: ConnectionId(1),
        state: ConnectionState::Connected,
    };
    let lost = ssh_error(ErrorKind::SshLost(NetworkCause::Closed), None);
    harness.state.apply(Event::Error { error: lost });
    assert!(harness.state.notice.is_some());

    harness.state.apply(connected.clone());

    assert_eq!(harness.state.notice, None);
    let storage = ssh_error(ErrorKind::Storage, None);
    harness.state.apply(Event::Error { error: storage });
    harness.state.apply(connected);
    assert!(harness.state.notice.is_some(), "not about connecting");
}

/// A disconnected connection with both secrets saved, or with none.
fn secrets_saved(harness: &mut Harness, saved: bool) {
    let mut connections = harness.state.connections.items().to_vec();
    for connection in &mut connections {
        connection.password_saved = saved;
        connection.ssh_secret_saved = saved;
        connection.state = ConnectionState::Disconnected;
    }
    harness.state.connections.replace(connections);
}

fn rejected_kinds() -> [(ErrorKind, Secret); 2] {
    let ssh = ErrorKind::SshLoginRefused(SshLoginProblem::PasswordRejected);
    [
        (ErrorKind::Authentication, Secret::Database),
        (ssh, Secret::Ssh),
    ]
}

#[test]
fn a_refused_saved_password_is_asked_for_once_per_attempt_until_cancelled() {
    for (kind, secret) in rejected_kinds() {
        let mut harness = Harness::new();
        secrets_saved(&mut harness, true);
        refused(&mut harness, ssh_error(kind.clone(), None));
        let prompt = harness.state.flow.questions.password_prompt.take();
        let prompt = prompt.expect("a prompt");
        assert_eq!((prompt.secret, prompt.wrong), (secret, true));

        let typed = SecretString::from("still wrong");
        let commands = harness.state.submit_secret(prompt, typed, false);
        let Some(Command::Connect { request, .. }) = commands.first() else {
            panic!("a connect");
        };
        assert!(!harness.state.flow.questions.is_asking(), "not on its own");
        let error = ssh_error(kind, None);
        let replies = harness.state.apply(Event::RequestFailed {
            request: *request,
            error,
        });

        assert!(replies.is_empty(), "nothing retries by itself");
        assert!(harness.state.flow.questions.is_asking(), "asked again");
        harness.state.cancel_password();
        assert!(!harness.state.flow.questions.is_asking());
    }
}

#[test]
fn a_refusal_without_a_password_sent_is_only_told() {
    for (kind, _) in rejected_kinds() {
        let mut harness = Harness::new();
        secrets_saved(&mut harness, false);

        refused(&mut harness, ssh_error(kind, None));

        assert!(!harness.state.flow.questions.is_asking());
    }
}

#[test]
fn a_cancelled_question_leaves_the_reason_on_the_tab() {
    let mut harness = Harness::new();
    let tab = refused(&mut harness, ssh_error(ErrorKind::PasswordRequired, None));
    assert!(harness.state.flow.questions.password_prompt.is_some());

    harness.state.cancel_password();

    let model = harness.state.tabs.get(tab).expect("the tab");
    let said = model.last_run.as_ref().map(LastRun::label);
    assert!(
        said.as_deref()
            .is_some_and(|said| said.contains("refused")),
        "{said:?}"
    );
}

#[test]
fn a_login_refused_for_another_reason_asks_for_no_password() {
    let mut harness = Harness::new();
    secrets_saved(&mut harness, true);

    refused(&mut harness, ssh_error(ErrorKind::LoginRefused, None));

    assert!(harness.state.flow.questions.password_prompt.is_none());
}
