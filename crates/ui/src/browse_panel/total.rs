//! The total rows of a table, in the strip of its tab (docs/PROJECT.md 26.2): the server's
//! estimate, the count on request, and the count once taken.

use dbased_commands::{BrowseEnd, Command};
use gpui::{
    Context, Div, InteractiveElement as _, ParentElement as _, SharedString, Styled as _, div,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _, button::ButtonVariants as _, h_flex,
    spinner::Spinner,
};
use gpui_kit_assets::IconName;

use super::BrowsePanel;
use crate::{
    client,
    state::{Total, UiState, counted_tooltip, estimate_text, format_count},
    toolbar,
};

/// What the strip offers about the total, if there is anything to add.
struct Offer {
    text: String,
    tooltip: String,
}

impl BrowsePanel {
    pub(super) fn render_total(&self, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.state.read(cx);
        let model = state.browse(self.browse)?;
        let loaded = model.loaded?;
        let info = model.info.as_ref()?;
        if model.total.counting().is_some() {
            return Some(self.render_counting(cx));
        }
        let connected = state.browse_answers_clicks(self.browse);
        let complete = loaded.end == BrowseEnd::EndOfTable;
        let offer = match &model.total {
            Total::Counted(count) => Offer {
                text: tr!("totals.total", number = format_count(count.rows)),
                tooltip: counted_tooltip(*count),
            },
            // @NOTE: a table read to its end already says how many rows it has.
            _ if complete => return None,
            _ => {
                let estimate = info
                    .row_estimate
                    .and_then(|estimate| estimate_text(estimate, loaded.count));
                match estimate {
                    Some(estimate) => Offer {
                        text: tr!("totals.total", number = estimate),
                        tooltip: tr!("totals.estimate_tooltip"),
                    },
                    None => Offer {
                        text: tr!("totals.count"),
                        tooltip: tr!("totals.count_tooltip"),
                    },
                }
            }
        };
        let shown = SharedString::from(offer.text.clone());
        let button = crate::focus::button("count-table", cx)
            .icon(IconName::Sigma)
            .label(shown)
            .tooltip(offer.tooltip)
            .ghost()
            .xsmall()
            .disabled(!connected)
            .text_color(cx.theme().muted_foreground)
            .on_click(cx.listener(|panel, _, _, cx| panel.count_table(cx)));
        let text = offer.text;
        let tagged = toolbar::tagged("count-table", button);
        Some(
            div()
                .debug_selector(move || format!("browse-total:{text}"))
                .child(tagged),
        )
    }

    pub fn count_table(&mut self, cx: &mut Context<Self>) {
        let browse = self.browse;
        self.send(cx, |state| state.count_table(browse));
    }

    fn render_counting(&self, cx: &mut Context<Self>) -> Div {
        let cancel = crate::focus::button("cancel-count-table", cx)
            .label(tr!("totals.counting"))
            .tooltip(tr!("totals.cancel_count_tooltip"))
            .ghost()
            .xsmall()
            .on_click(cx.listener(|panel, _, _, cx| {
                let browse = panel.browse;
                panel.send(cx, |state| state.drop_table_count(browse));
            }));
        h_flex()
            .gap_1()
            .child(Spinner::new().xsmall())
            .child(toolbar::tagged("cancel-count-table", cancel))
    }

    fn send(&mut self, cx: &mut Context<Self>, intent: impl FnOnce(&mut UiState) -> Vec<Command>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            intent(state)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    /// A line of the strip that says the count failed.
    pub(super) fn count_failure(&self, cx: &Context<Self>) -> Option<Div> {
        let model = self.state.read(cx).browse(self.browse)?;
        let Total::Failed(failure) = &model.total else {
            return None;
        };
        let text = tr!("totals.count_failed", message = failure);
        Some(
            div()
                .debug_selector(|| "count-notice".to_string())
                .text_color(cx.theme().danger)
                .child(SharedString::from(text)),
        )
    }
}
