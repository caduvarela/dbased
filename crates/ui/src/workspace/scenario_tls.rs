//! The scenarios of verified servers (docs/PROJECT.md 28.1), each on a fake host that
//! fails in its own way.

use dbased_commands::{ConnectionId, TlsMode};
use gpui::{Action as _, Context, Window};

use super::{Workspace, scenario::Step};
use crate::{
    actions::NewConnection,
    connection_dialog::{DialogTab, EnvironmentPick, Field},
    state::{EnvironmentChoice, Retry},
};

/// The id the fake gives the first connection saved in a run.
const SAVED: ConnectionId = ConnectionId(4);
const NARROW: f32 = 520.0;

// @NOTE: the fake's hosts, written out: its feature is not on in every build of the scenarios.
const UNKNOWN_AUTHORITY_HOST: &str = "unknown-authority.test";
const WRONG_NAME_HOST: &str = "wrong-name.test";
const NO_NAME_HOST: &str = "no-name.test";
const EXPIRED_HOST: &str = "expired.test";
const NOT_YET_VALID_HOST: &str = "not-yet-valid.test";
const SELF_SIGNED_HOST: &str = "self-signed.test";
const NO_TLS_HOST: &str = "no-tls.test";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsShot {
    Encrypted,
    IfPossible,
    Off,
    UnknownAuthority,
    WrongName,
    NoName,
    Expired,
    NotYetValid,
    SelfSigned,
    NoTlsVerified,
    NoTlsEncrypted,
    /// The question before going on without encryption, on a Production connection.
    NoTlsQuestion,
    Question,
    FileError,
    Narrow,
    Notice,
    NoticeNoTls,
    NoticeNarrow,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum TlsStep {
    Fill(&'static str),
    /// So that connecting asks nothing.
    Password,
    Production,
    Mode(TlsMode),
    CertificateFile(&'static str),
    Test,
    Ask(Retry),
    Connect,
}

pub(super) fn parse(name: &str) -> Option<TlsShot> {
    Some(match name {
        "dialog-tls-encrypted" => TlsShot::Encrypted,
        "dialog-tls-if-possible" => TlsShot::IfPossible,
        "dialog-tls-off" => TlsShot::Off,
        "dialog-tls-unknown-authority" => TlsShot::UnknownAuthority,
        "dialog-tls-wrong-name" => TlsShot::WrongName,
        "dialog-tls-no-name" => TlsShot::NoName,
        "dialog-tls-expired" => TlsShot::Expired,
        "dialog-tls-not-yet-valid" => TlsShot::NotYetValid,
        "dialog-tls-self-signed" => TlsShot::SelfSigned,
        "dialog-tls-none-verified" => TlsShot::NoTlsVerified,
        "dialog-tls-none-encrypted" => TlsShot::NoTlsEncrypted,
        "dialog-tls-none-question" => TlsShot::NoTlsQuestion,
        "dialog-tls-question" => TlsShot::Question,
        "dialog-tls-file-error" => TlsShot::FileError,
        "dialog-tls-narrow" => TlsShot::Narrow,
        "notice-tls" => TlsShot::Notice,
        "notice-tls-none" => TlsShot::NoticeNoTls,
        "notice-tls-narrow" => TlsShot::NoticeNarrow,
        _ => return None,
    })
}

fn tested(host: &'static str) -> Vec<Step> {
    vec![
        Step::Do(|window, cx| window.dispatch_action(NewConnection.boxed_clone(), cx)),
        Step::Tls(TlsStep::Fill(host)),
        Step::Tls(TlsStep::Test),
    ]
}

fn connected(host: &'static str) -> Vec<Step> {
    vec![
        Step::Do(|window, cx| window.dispatch_action(NewConnection.boxed_clone(), cx)),
        Step::Tls(TlsStep::Fill(host)),
        Step::Tls(TlsStep::Password),
        Step::SubmitDialog,
        Step::Tls(TlsStep::Connect),
    ]
}

fn in_mode(mode: TlsMode) -> Vec<Step> {
    vec![
        Step::Do(|window, cx| window.dispatch_action(NewConnection.boxed_clone(), cx)),
        Step::Tls(TlsStep::Mode(mode)),
    ]
}

impl TlsShot {
    pub(super) fn steps(self) -> Vec<Step> {
        match self {
            Self::Encrypted => in_mode(TlsMode::Require),
            Self::IfPossible => in_mode(TlsMode::Prefer),
            Self::Off => in_mode(TlsMode::Disable),
            Self::UnknownAuthority => tested(UNKNOWN_AUTHORITY_HOST),
            Self::WrongName => tested(WRONG_NAME_HOST),
            Self::NoName => tested(NO_NAME_HOST),
            Self::Expired => tested(EXPIRED_HOST),
            Self::NotYetValid => tested(NOT_YET_VALID_HOST),
            Self::SelfSigned => tested(SELF_SIGNED_HOST),
            Self::NoTlsVerified => tested(NO_TLS_HOST),
            Self::NoTlsEncrypted => {
                let mut steps = tested(NO_TLS_HOST);
                steps.insert(2, Step::Tls(TlsStep::Mode(TlsMode::Require)));
                steps
            }
            Self::NoTlsQuestion => {
                let mut steps = tested(NO_TLS_HOST);
                steps.insert(2, Step::Tls(TlsStep::Production));
                steps.push(Step::Tls(TlsStep::Ask(Retry::Unencrypted)));
                steps
            }
            Self::Question => {
                let mut steps = tested(UNKNOWN_AUTHORITY_HOST);
                steps.push(Step::Tls(TlsStep::Ask(Retry::Unchecked)));
                steps
            }
            Self::FileError => vec![
                Step::Do(|window, cx| window.dispatch_action(NewConnection.boxed_clone(), cx)),
                Step::Tls(TlsStep::Fill("localhost")),
                Step::Tls(TlsStep::CertificateFile("certs/rds.pem")),
                Step::ShowTab(DialogTab::Environment),
                Step::SubmitDialog,
            ],
            Self::Narrow => {
                let mut steps = vec![Step::Resize(NARROW)];
                steps.extend(tested(UNKNOWN_AUTHORITY_HOST));
                steps
            }
            Self::Notice => connected(UNKNOWN_AUTHORITY_HOST),
            Self::NoticeNoTls => connected(NO_TLS_HOST),
            Self::NoticeNarrow => {
                let mut steps = vec![Step::Resize(NARROW * 2.0)];
                steps.extend(connected(UNKNOWN_AUTHORITY_HOST));
                steps
            }
        }
    }
}

impl Workspace {
    pub(super) fn apply_tls_step(
        &mut self,
        step: TlsStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let TlsStep::Connect = step {
            self.connect(SAVED, cx);
            return;
        }
        let Some(dialog) = self.connection_dialog() else {
            return;
        };
        dialog.update(cx, |dialog, cx| match step {
            TlsStep::Fill(host) => {
                dialog.fill(Field::Name, "Reports", window, cx);
                dialog.fill(Field::User, "reader", window, cx);
                dialog.fill(Field::Host, host, window, cx);
            }
            TlsStep::Password => dialog.fill(Field::Password, "s3cret", window, cx),
            TlsStep::Mode(mode) => dialog.set_tls(mode, cx),
            TlsStep::Production => {
                let production = EnvironmentPick::Choice(EnvironmentChoice::Production);
                dialog.pick_environment(production, window, cx);
            }
            TlsStep::CertificateFile(path) => dialog.fill(Field::CaFile, path, window, cx),
            TlsStep::Test => dialog.test(window, cx),
            TlsStep::Ask(retry) => dialog.confirm_retry(retry, window, cx),
            TlsStep::Connect => {}
        });
    }
}
