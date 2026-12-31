//! The scenarios of the connection dialog's two tabs.

use dbased_commands::{DatabaseKind, EnvironmentColor};
use gpui::Action as _;

use super::scenario::Step;
use crate::{
    actions::{EditSelectedConnection, NewConnection},
    connection_dialog::{DialogTab, EnvironmentPick},
    state::EnvironmentChoice,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogShot {
    Mysql,
    Sqlite,
    Environment,
    MysqlEnvironment,
    SqliteEnvironment,
    Production,
    ProductionEnvironment,
    Custom,
    Errors,
    EnvironmentError,
    Keyboard,
}

pub(super) fn parse(name: &str) -> Option<DialogShot> {
    Some(match name {
        "dialog-mysql" => DialogShot::Mysql,
        "dialog-sqlite" => DialogShot::Sqlite,
        "dialog-environment" => DialogShot::Environment,
        "dialog-mysql-environment" => DialogShot::MysqlEnvironment,
        "dialog-sqlite-environment" => DialogShot::SqliteEnvironment,
        "dialog-production" => DialogShot::Production,
        "dialog-production-environment" => DialogShot::ProductionEnvironment,
        "dialog-custom-environment" => DialogShot::Custom,
        "dialog-errors" => DialogShot::Errors,
        "dialog-environment-error" => DialogShot::EnvironmentError,
        "dialog-tab-focus" => DialogShot::Keyboard,
        _ => return None,
    })
}

fn open_new() -> Step {
    Step::Do(|window, cx| window.dispatch_action(NewConnection.boxed_clone(), cx))
}

fn edit_selected() -> Step {
    Step::Do(|window, cx| window.dispatch_action(EditSelectedConnection.boxed_clone(), cx))
}

impl DialogShot {
    /// Whether the edited connection is marked as Production.
    pub(super) fn production(self) -> bool {
        matches!(self, Self::Production | Self::ProductionEnvironment)
    }

    pub(super) fn steps(self) -> Vec<Step> {
        use Step::{DialogKind, PickEnvironment, ShowTab as Tab, SubmitDialog};
        let environment = Tab(DialogTab::Environment);
        match self {
            Self::Mysql => vec![open_new(), DialogKind(DatabaseKind::MySql)],
            Self::Sqlite => vec![open_new(), DialogKind(DatabaseKind::Sqlite)],
            Self::Environment => vec![open_new(), environment],
            Self::MysqlEnvironment => {
                vec![open_new(), DialogKind(DatabaseKind::MySql), environment]
            }
            Self::SqliteEnvironment => {
                vec![open_new(), DialogKind(DatabaseKind::Sqlite), environment]
            }
            Self::Production => vec![edit_selected()],
            Self::ProductionEnvironment => vec![edit_selected(), environment],
            Self::Custom => vec![
                open_new(),
                environment,
                Step::Environment(EnvironmentPick::Existing {
                    name: "QA".to_string(),
                    color: EnvironmentColor::Purple,
                }),
            ],
            Self::Errors => vec![open_new(), SubmitDialog],
            Self::EnvironmentError => vec![
                edit_selected(),
                environment,
                PickEnvironment(EnvironmentChoice::Custom),
                Tab(DialogTab::Connection),
                SubmitDialog,
            ],
            // @NOTE: from the first field, back to the tabs and right, all by keyboard.
            Self::Keyboard => vec![open_new(), Step::Key("shift-tab"), Step::Key("right")],
        }
    }
}
