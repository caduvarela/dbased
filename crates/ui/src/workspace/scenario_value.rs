//! The screenshots of the value viewer (docs/PROJECT.md 23), on the fake's samples table.

use dbased_commands::TableName;
use gpui::{Context, Focusable as _, Window, px, size};

use super::{Workspace, scenario::Step};

const PAYLOAD: usize = 3;
const MARKUP: usize = 4;
const DATA: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueShot {
    Json,
    Xml,
    Hex,
    Image,
    Cut,
    Narrow,
}

pub fn parse(name: &str) -> Option<ValueShot> {
    Some(match name {
        "value-json" => ValueShot::Json,
        "value-xml" => ValueShot::Xml,
        "value-hex" => ValueShot::Hex,
        "value-image" => ValueShot::Image,
        "value-cut" => ValueShot::Cut,
        "value-narrow" => ValueShot::Narrow,
        _ => return None,
    })
}

impl ValueShot {
    fn cell(self) -> (usize, usize) {
        match self {
            Self::Json | Self::Narrow => (0, PAYLOAD),
            Self::Xml => (0, MARKUP),
            Self::Hex => (13, DATA),
            Self::Image => (0, DATA),
            Self::Cut => (15, DATA),
        }
    }

    pub(super) fn steps(self) -> Vec<Step> {
        use Step::*;
        vec![Connect, ExpandPublic, OpenSamples, ShowValue(self)]
    }
}

pub fn samples_table() -> TableName {
    TableName {
        schema: "public".to_string(),
        name: "samples".to_string(),
    }
}

impl Workspace {
    pub(super) fn show_sample_value(
        &mut self,
        shot: ValueShot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if shot == ValueShot::Narrow {
            window.resize(size(px(760.0), px(860.0)));
        }
        let Some(panel) = self.browse_on_data(cx) else {
            return;
        };
        let Some(grid) = panel.read(cx).table().cloned() else {
            return;
        };
        let (row, column) = shot.cell();
        grid.update(cx, |grid, cx| {
            grid.focus_handle(cx).focus(window, cx);
            grid.set_selected_cell(row, column, cx);
        });
        self.state.update(cx, |state, cx| {
            state.viewer.open = true;
            cx.notify();
        });
    }
}
