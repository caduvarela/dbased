//! The screenshots of the grid's daily use (docs/PROJECT.md 32.5).

use dbased_commands::{SortDirection, SortKey};
use gpui::{Context, Window};

use super::{Workspace, scenario::Step, scenario_portions::PortionStep};

const LABEL: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridShot {
    SortedTable,
    SortedResult,
    HeaderMenu,
    LoadAll,
    LoadAllAsk,
    JsonText,
    JsonRead,
}

/// What a scenario does with the grid on screen.
#[derive(Debug, Clone, Copy)]
pub enum GridStep {
    Sort(SortDirection),
    LoadAll,
    ShowValue,
    ReadJson,
}

impl GridShot {
    pub const ALL: [(&'static str, Self); 7] = [
        ("grid-sorted", Self::SortedTable),
        ("grid-sorted-result", Self::SortedResult),
        ("grid-header-menu", Self::HeaderMenu),
        ("grid-load-all", Self::LoadAll),
        ("grid-load-all-ask", Self::LoadAllAsk),
        ("grid-json", Self::JsonText),
        ("grid-json-read", Self::JsonRead),
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|(known, _)| *known == name)
            .map(|(_, shot)| shot)
    }

    pub(super) fn loads_in_portions(self) -> bool {
        matches!(self, Self::SortedResult | Self::LoadAll | Self::LoadAllAsk)
    }

    pub(super) fn steps(self) -> Vec<Step> {
        use Step::{CommitEdit, Connect, Edit, ExpandPublic, Grid, OpenUsers, RunAll, Sql};
        let table = vec![Connect, ExpandPublic, OpenUsers];
        let run = |script| vec![Connect, Sql(script), RunAll];
        let then = |mut steps: Vec<Step>, more: Vec<Step>| {
            steps.extend(more);
            steps
        };
        // @NOTE: a JSON document written as a JSON string, as some services store it.
        let text = r#""{\"plan\":\"pro\",\"seats\":12,\"tags\":[\"billing\",\"beta\"]}""#;
        let json = then(
            vec![Connect, ExpandPublic, OpenUsers],
            vec![Edit { row: 0, text }, CommitEdit, Grid(GridStep::ShowValue)],
        );
        match self {
            Self::SortedTable => then(table, vec![Grid(GridStep::Sort(SortDirection::Descending))]),
            Self::SortedResult => then(
                run("select 2500"),
                vec![Grid(GridStep::Sort(SortDirection::Descending))],
            ),
            Self::HeaderMenu => then(
                table,
                vec![
                    Grid(GridStep::Sort(SortDirection::Ascending)),
                    Step::RightClick((520.0, 132.0)),
                ],
            ),
            Self::LoadAll => run("select 80000"),
            Self::LoadAllAsk => then(
                run("select 80000"),
                vec![
                    Step::Portion(PortionStep::CountResult),
                    Grid(GridStep::LoadAll),
                ],
            ),
            Self::JsonText => json,
            Self::JsonRead => then(json, vec![Grid(GridStep::ReadJson)]),
        }
    }
}

impl Workspace {
    pub(super) fn apply_grid_step(
        &mut self,
        step: GridStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match step {
            GridStep::Sort(direction) => self.sort_shown_grid(direction, cx),
            GridStep::LoadAll => {
                let shown = self.results.iter().find(|panel| panel.read(cx).is_shown());
                if let Some(panel) = shown.cloned() {
                    panel.update(cx, |panel, cx| panel.load_all(cx));
                }
            }
            GridStep::ShowValue => {
                self.select_browse_cell(0, LABEL, window, cx);
                self.state.update(cx, |state, cx| {
                    state.viewer.open = true;
                    cx.notify();
                });
            }
            GridStep::ReadJson => {
                let panel = self.active_browse(cx);
                let viewer = panel.and_then(|panel| panel.read(cx).value_panel().cloned());
                if let Some(viewer) = viewer {
                    viewer.update(cx, |viewer, cx| viewer.read_as_json(window, cx));
                }
            }
        }
    }

    fn sort_shown_grid(&mut self, direction: SortDirection, cx: &mut Context<Self>) {
        let browsed = self.active_browse(cx);
        let table = match browsed {
            Some(panel) => panel.read(cx).table().cloned(),
            None => {
                let shown = self.results.iter().find(|panel| panel.read(cx).is_shown());
                shown.and_then(|panel| panel.read(cx).table().cloned())
            }
        };
        let Some(table) = table else {
            return;
        };
        let sort = SortKey {
            column: LABEL as u32,
            direction,
        };
        table.update(cx, |table, cx| {
            table.update_delegate(cx, |delegate, cx| delegate.request_sort(Some(sort), cx));
        });
    }
}
