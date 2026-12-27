//! The scenarios of SSH tunnels (docs/PROJECT.md 28.3 to 28.7) and of a local server without
//! TLS, each on a fake host that fails in its own way.

use dbased_commands::ConnectionId;
use gpui::{Action as _, Context, Window};

use super::{Workspace, scenario::Step};
use crate::{
    actions::NewConnection,
    connection_dialog::{DialogTab, Field},
    state::{LoginChoice, Retry},
};

/// The id the fake gives the first connection saved in a run.
const SAVED: ConnectionId = ConnectionId(4);
const NARROW: f32 = 520.0;
const NO_TLS_DATABASE: &str = "no-tls";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SshShot {
    TabOff,
    Tab,
    KeyFile,
    Password,
    Errors,
    TabNarrow,
    /// A failed test, with the fake's host for it.
    Failure(&'static str),
    SecretPassword,
    SecretPassphrase,
    HostKey(&'static str),
    Forget,
    HostKeyNarrow,
    Notice,
    Here,
    HereQuestion,
    HereNotice,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum SshStep {
    /// The required database fields and the tunnel through this server.
    Fill(&'static str),
    Enable,
    Login(LoginChoice),
    BadPort,
    /// A database whose server has no TLS, on this computer.
    Here,
    /// So that connecting asks for no database password.
    Password,
    Test,
    AskHere,
    Connect,
}

pub(super) fn parse(name: &str) -> Option<SshShot> {
    Some(match name {
        "ssh-tab-off" => SshShot::TabOff,
        "ssh-tab" => SshShot::Tab,
        "ssh-tab-key-file" => SshShot::KeyFile,
        "ssh-tab-password" => SshShot::Password,
        "ssh-tab-errors" => SshShot::Errors,
        "ssh-tab-narrow" => SshShot::TabNarrow,
        "ssh-unreachable" => SshShot::Failure("ssh-unreachable.test"),
        "ssh-login-refused" => SshShot::Failure("ssh-login-refused.test"),
        "ssh-forwarding" => SshShot::Failure("ssh-forwarding.test"),
        "ssh-target" => SshShot::Failure("ssh-target.test"),
        "ssh-unsupported" => SshShot::Failure("ssh-unsupported.test"),
        "ssh-secret-password" => SshShot::SecretPassword,
        "ssh-secret-passphrase" => SshShot::SecretPassphrase,
        "ssh-host-unknown" => SshShot::HostKey("ssh-unknown-key.test"),
        "ssh-host-strict" => SshShot::HostKey("ssh-strict-key.test"),
        "ssh-host-changed" => SshShot::HostKey("ssh-changed-key.test"),
        "ssh-host-forget" => SshShot::Forget,
        "ssh-host-changed-system" => SshShot::HostKey("ssh-changed-system-key.test"),
        "ssh-host-revoked" => SshShot::HostKey("ssh-revoked-key.test"),
        "ssh-host-narrow" => SshShot::HostKeyNarrow,
        "ssh-notice" => SshShot::Notice,
        "tls-here" => SshShot::Here,
        "tls-here-question" => SshShot::HereQuestion,
        "tls-here-notice" => SshShot::HereNotice,
        _ => return None,
    })
}

fn new_dialog() -> Step {
    Step::Do(|window, cx| window.dispatch_action(NewConnection.boxed_clone(), cx))
}

fn tunnel_through(host: &'static str) -> Vec<Step> {
    vec![new_dialog(), Step::Ssh(SshStep::Fill(host))]
}

fn on_the_tab(mut steps: Vec<Step>) -> Vec<Step> {
    steps.push(Step::ShowTab(DialogTab::Ssh));
    steps
}

fn tested(host: &'static str) -> Vec<Step> {
    let mut steps = tunnel_through(host);
    steps.push(Step::Ssh(SshStep::Test));
    steps
}

fn here() -> Vec<Step> {
    vec![
        new_dialog(),
        Step::Ssh(SshStep::Here),
        Step::Ssh(SshStep::Test),
    ]
}

impl SshShot {
    pub(super) fn steps(self) -> Vec<Step> {
        match self {
            Self::TabOff => vec![new_dialog(), Step::ShowTab(DialogTab::Ssh)],
            Self::Tab => on_the_tab(tunnel_through("bastion.example.com")),
            Self::KeyFile => {
                let mut steps = tunnel_through("bastion.example.com");
                steps.push(Step::Ssh(SshStep::Login(LoginChoice::KeyFile)));
                on_the_tab(steps)
            }
            Self::Password => {
                let mut steps = tunnel_through("bastion.example.com");
                steps.push(Step::Ssh(SshStep::Login(LoginChoice::Password)));
                on_the_tab(steps)
            }
            Self::Errors => vec![
                new_dialog(),
                Step::Ssh(SshStep::Enable),
                Step::Ssh(SshStep::Login(LoginChoice::KeyFile)),
                Step::Ssh(SshStep::BadPort),
                Step::SubmitDialog,
                Step::ShowTab(DialogTab::Ssh),
            ],
            Self::TabNarrow => {
                let mut steps = vec![Step::Resize(NARROW)];
                steps.extend(on_the_tab(tunnel_through("bastion.example.com")));
                steps
            }
            Self::Failure(host) => tested(host),
            Self::SecretPassword => {
                let mut steps = tunnel_through("bastion.example.com");
                steps.push(Step::Ssh(SshStep::Login(LoginChoice::Password)));
                steps.push(Step::Ssh(SshStep::Test));
                steps
            }
            Self::SecretPassphrase => tested("ssh-secret.test"),
            Self::HostKey(host) => tested(host),
            Self::Forget => {
                let mut steps = tested("ssh-changed-key.test");
                // From Cancel to "Forget the old key…".
                steps.extend([Step::Key("tab"), Step::Key("enter")]);
                steps
            }
            Self::HostKeyNarrow => {
                let mut steps = vec![Step::Resize(NARROW)];
                steps.extend(tested("ssh-changed-system-key.test"));
                steps
            }
            Self::Notice => {
                let mut steps = tunnel_through("ssh-target.test");
                steps.extend([
                    Step::Ssh(SshStep::Password),
                    Step::SubmitDialog,
                    Step::Ssh(SshStep::Connect),
                ]);
                steps
            }
            Self::Here => here(),
            Self::HereQuestion => {
                let mut steps = here();
                steps.push(Step::Ssh(SshStep::AskHere));
                steps
            }
            Self::HereNotice => vec![
                new_dialog(),
                Step::Ssh(SshStep::Here),
                Step::Ssh(SshStep::Password),
                Step::SubmitDialog,
                Step::Ssh(SshStep::Connect),
            ],
        }
    }
}

impl Workspace {
    pub(super) fn apply_ssh_step(
        &mut self,
        step: SshStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let SshStep::Connect = step {
            self.connect(SAVED, cx);
            return;
        }
        let Some(dialog) = self.connection_dialog() else {
            return;
        };
        dialog.update(cx, |dialog, cx| match step {
            SshStep::Fill(host) => {
                dialog.fill(Field::Name, "Reports", window, cx);
                dialog.fill(Field::User, "reader", window, cx);
                dialog.set_ssh_enabled(true, cx);
                dialog.fill(Field::SshHost, host, window, cx);
                dialog.fill(Field::SshUser, "ana", window, cx);
            }
            SshStep::Enable => dialog.set_ssh_enabled(true, cx),
            SshStep::Login(login) => dialog.set_ssh_login(login, cx),
            SshStep::BadPort => dialog.fill(Field::SshPort, "99999", window, cx),
            SshStep::Here => {
                dialog.fill(Field::Name, "Local", window, cx);
                dialog.fill(Field::User, "reader", window, cx);
                dialog.fill(Field::Database, NO_TLS_DATABASE, window, cx);
            }
            SshStep::Password => dialog.fill(Field::Password, "s3cret", window, cx),
            SshStep::Test => dialog.test(window, cx),
            SshStep::AskHere => dialog.confirm_retry(Retry::UnencryptedHere, window, cx),
            SshStep::Connect => {}
        });
    }
}
