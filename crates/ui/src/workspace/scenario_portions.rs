//! Portions and totals of the screenshot scenarios.

use gpui::{Context, Window, px, size};

use super::{Workspace, scenario::Step};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortionShot {
    More,
    Loading,
    RunsAgain,
    All,
    Counting,
    TableEstimate,
    TableCounted,
    Narrow,
}

/// What a scenario does with the result or the table on screen.
#[derive(Debug, Clone, Copy)]
pub enum PortionStep {
    LoadMore,
    CountResult,
    CountTable,
    /// A window as narrow as it is likely to get.
    Narrow,
}

// @NOTE: one long tab row, so that the narrow shot shows the tabs giving way.
const SEVERAL_SELECTS: &str = "select 3;select 3;select 3;select 3;select 3;select 2500";

impl PortionShot {
    pub const ALL: [(&'static str, Self); 8] = [
        ("portion-more", Self::More),
        ("portion-loading", Self::Loading),
        ("portion-runs-again", Self::RunsAgain),
        ("portion-all", Self::All),
        ("portion-counting", Self::Counting),
        ("table-estimate", Self::TableEstimate),
        ("table-counted", Self::TableCounted),
        ("portion-narrow", Self::Narrow),
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|(known, _)| *known == name)
            .map(|(_, shot)| shot)
    }

    pub(super) fn steps(self) -> Vec<Step> {
        use PortionStep::*;
        use Step::{Connect, ExpandPublic, OpenUsers, Portion, RunAll, Sql};
        let run = |script| vec![Connect, Sql(script), RunAll];
        let with = |script, steps: &[PortionStep]| {
            let mut all = run(script);
            all.extend(steps.iter().copied().map(Portion));
            all
        };
        match self {
            Self::More => run("select 2500"),
            Self::Loading => with("select 2500 slow", &[LoadMore]),
            Self::RunsAgain => with("select 4312", &[CountResult]),
            Self::All => with("select 1500", &[LoadMore]),
            Self::Counting => with("select 4312 slow", &[CountResult]),
            Self::TableEstimate => vec![Connect, ExpandPublic, OpenUsers],
            Self::TableCounted => vec![Connect, ExpandPublic, OpenUsers, Portion(CountTable)],
            // @NOTE: narrowed before the run, so the bar is built at this width.
            Self::Narrow => vec![Connect, Portion(Narrow), Sql(SEVERAL_SELECTS), RunAll],
        }
    }
}

impl Workspace {
    pub(super) fn apply_portion_step(
        &mut self,
        step: PortionStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.results.iter().find(|panel| panel.read(cx).is_shown());
        let shown = shown.cloned();
        match step {
            PortionStep::Narrow => window.resize(size(px(900.0), px(700.0))),
            PortionStep::CountTable => {
                if let Some(panel) = self.active_browse(cx) {
                    panel.update(cx, |panel, cx| panel.count_table(cx));
                }
            }
            PortionStep::LoadMore => {
                if let Some(panel) = shown {
                    panel.update(cx, |panel, cx| panel.load_more(None, cx));
                }
            }
            PortionStep::CountResult => {
                if let Some(panel) = shown {
                    panel.update(cx, |panel, cx| panel.count_rows(cx));
                }
            }
        }
    }
}
