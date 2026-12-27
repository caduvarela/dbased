//! The scenarios of `:name` parameters (docs/PROJECT.md Part 29).

use gpui::{Context, Window};

use super::{Workspace, scenario::Step};

const NARROW: f32 = 520.0;

const READ: &str = "select 40 from orders\nwhere customer_id = :customer_id\n  \
                    and status in (:status)\n  and created_at > :since\n  and token = :api_token";
const DELETE: &str = "delete from users\nwhere id = :id and nickname = :nickname";
const NAME: &str = "select 40 from orders\norder by :column limit :rows";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParameterShot {
    Text,
    Ask,
    Filled,
    Empty,
    Menu,
    Name,
    Strip,
    Confirm,
    Refused,
    History,
    Narrow,
    ConfirmNarrow,
}

pub(super) fn parse(name: &str) -> Option<ParameterShot> {
    Some(match name {
        "parameters-text" => ParameterShot::Text,
        "parameters-ask" => ParameterShot::Ask,
        "parameters-filled" => ParameterShot::Filled,
        "parameters-empty" => ParameterShot::Empty,
        "parameters-menu" => ParameterShot::Menu,
        "parameters-name" => ParameterShot::Name,
        "parameters-strip" => ParameterShot::Strip,
        "parameters-confirm" => ParameterShot::Confirm,
        "parameters-refused" => ParameterShot::Refused,
        "parameters-history" => ParameterShot::History,
        "parameters-narrow" => ParameterShot::Narrow,
        "parameters-confirm-narrow" => ParameterShot::ConfirmNarrow,
        _ => return None,
    })
}

fn run(script: &'static str) -> Vec<Step> {
    vec![Step::Connect, Step::Sql(script), Step::RunAll]
}

fn filled() -> Vec<Step> {
    let mut steps = run(READ);
    steps.extend([
        Step::FillParameter(0, "42"),
        Step::FillParameter(1, "late\npaid\nrefunded"),
        Step::FillParameter(2, "2026-01-01"),
        Step::FillParameter(3, "hunter2"),
    ]);
    steps
}

impl ParameterShot {
    pub(super) fn production(self) -> bool {
        matches!(self, Self::Confirm | Self::ConfirmNarrow)
    }

    pub(super) fn refused(self) -> bool {
        self == Self::Refused
    }

    pub(super) fn history(self) -> bool {
        self == Self::History
    }

    pub(super) fn steps(self) -> Vec<Step> {
        match self {
            Self::Text => vec![Step::Connect, Step::Sql(READ)],
            Self::Ask | Self::Refused => run(READ),
            Self::Filled => filled(),
            Self::Empty => {
                let mut steps = run("select 40 where a = :first and b = :second");
                steps.extend([Step::FillParameter(1, "2"), Step::Key("enter")]);
                steps
            }
            Self::Menu => {
                let mut steps = run("select 40 where a in (:ids)");
                steps.extend([Step::Key("tab"), Step::Key("space")]);
                steps
            }
            Self::Name => run(NAME),
            Self::Strip => {
                let mut steps = filled();
                steps.push(Step::Key("enter"));
                steps
            }
            Self::Confirm => run(DELETE),
            Self::History => vec![Step::Key("ctrl-shift-h")],
            Self::Narrow => {
                let mut steps = vec![Step::Resize(NARROW)];
                steps.extend(filled());
                steps
            }
            Self::ConfirmNarrow => {
                let mut steps = vec![Step::Resize(NARROW)];
                steps.extend(run(DELETE));
                steps
            }
        }
    }
}

impl Workspace {
    pub(super) fn fill_parameter(
        &mut self,
        index: usize,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(dialog) = self.parameters_dialog() {
            dialog.update(cx, |dialog, cx| {
                dialog.set_field_text(index, text, window, cx);
                cx.notify();
            });
        }
    }
}
