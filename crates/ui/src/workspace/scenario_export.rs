//! The export dialog of the screenshot scenarios.

use std::sync::LazyLock;

use gpui::Action as _;

use super::scenario::Step;
use crate::{actions::ExportResult, state::ExportKind};

// @NOTE: in the fixed 1440x900 scenario window; update them with the layout.
const SHOW_ALL: (f32, f32) = (571.0, 450.0);
const TABLE_FIELD: (f32, f32) = (720.0, 228.0);

/// As long as the statements people paste: more than three thousand lines.
static LONG_SELECT: LazyLock<String> = LazyLock::new(|| {
    let columns: String = (1..=3_200)
        .map(|one| format!("    orders.column_{one},\n"))
        .collect();
    format!("select\n{columns}    orders.id\nfrom orders\nwhere orders.total > 100\norder by 1")
});
static LONG_DELETE: LazyLock<String> = LazyLock::new(|| {
    let ids: String = (1..=3_200).map(|one| format!("    {one},\n")).collect();
    format!("delete from users\nwhere id in (\n{ids}    0\n)\nreturning *")
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportShot {
    Format(ExportKind),
    InsertNamed,
    Long,
    LongOpen,
    Production,
}

impl ExportShot {
    pub const ALL: [(&'static str, Self); 9] = [
        ("export-dialog", Self::Format(ExportKind::Csv)),
        ("export-excel", Self::Format(ExportKind::Excel)),
        ("export-json", Self::Format(ExportKind::Json)),
        ("export-json-lines", Self::Format(ExportKind::JsonLines)),
        ("export-insert", Self::Format(ExportKind::SqlInsert)),
        ("export-insert-named", Self::InsertNamed),
        ("export-long", Self::Long),
        ("export-long-open", Self::LongOpen),
        ("export-production", Self::Production),
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|(known, _)| *known == name)
            .map(|(_, shot)| shot)
    }

    pub fn production(self) -> bool {
        self == Self::Production
    }

    pub(super) fn steps(self) -> Vec<Step> {
        use Step::*;
        let from_result = |kind| {
            vec![
                Connect,
                Sql("select 3"),
                RunAll,
                ExportAs(kind),
                Do(|window, cx| window.dispatch_action(ExportResult.boxed_clone(), cx)),
            ]
        };
        match self {
            Self::Format(kind) => from_result(kind),
            Self::InsertNamed => {
                let mut steps = from_result(ExportKind::SqlInsert);
                steps.extend([Click(TABLE_FIELD), Type("public.orders")]);
                steps
            }
            Self::Long => vec![Connect, OpenExport(&LONG_SELECT)],
            Self::LongOpen => vec![Connect, OpenExport(&LONG_SELECT), Click(SHOW_ALL)],
            Self::Production => vec![Connect, OpenExport(&LONG_DELETE)],
        }
    }
}
