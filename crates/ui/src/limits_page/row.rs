//! One number: name, default, reset when changed, field and unit, and the line under it that
//! says what the user should know.

use dbased_commands::{LimitGroup, LimitKey, LimitSpec};
use gpui::{
    App, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    v_flex,
};
use gpui_kit_assets::IconName;

use super::{Field, LimitsPage, texts};
use crate::state::format_count;

/// Above this X11 may not paste a copy (docs/PROJECT.md 22.6).
const X11_COPY_MB: u64 = 15;

pub fn group_title(group: LimitGroup, cx: &App) -> Div {
    div()
        .pt_3()
        .pb_1()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .border_b_1()
        .border_color(cx.theme().border)
        .child(texts::group(group))
}

impl LimitsPage {
    pub(super) fn row(&self, field: &Field, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let spec = field.spec;
        let workspace = self.workspace.read(cx);
        let value = workspace.limits(cx).get(spec.key);
        let note = self.note(spec, value, workspace.limit_correction(spec.key));
        let reset = (value != spec.default).then(|| self.reset_button(spec, cx));
        let muted = cx.theme().muted_foreground;
        let line = h_flex()
            .gap_2()
            .items_center()
            .child(div().flex_1().min_w_0().child(texts::name(spec.key)))
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(SharedString::from(tr!(
                        "limits.default",
                        value = format_count(spec.default)
                    ))),
            )
            .child(div().w(px(24.0)).children(reset))
            .child(
                div()
                    .w(px(96.0))
                    .debug_selector(move || format!("limit-{}", spec.name))
                    .child(Input::new(&field.input).small()),
            )
            .child(
                div()
                    .w(px(84.0))
                    .text_xs()
                    .text_color(muted)
                    .child(texts::unit(spec.unit)),
            );
        let warning = cx.theme().warning;
        v_flex().py_0p5().child(line).children(note.map(|note| {
            div()
                .debug_selector(move || format!("limit-note-{}", spec.name))
                .text_xs()
                .text_color(warning)
                .child(SharedString::from(note))
        }))
    }

    fn note(&self, spec: &LimitSpec, value: u64, correction: Option<u64>) -> Option<String> {
        if self.adjusted == Some(spec.key) {
            let (min, max) = (format_count(spec.min), format_count(spec.max));
            return Some(tr!("limits.adjusted", min = min, max = max));
        }
        if let Some(in_force) = correction {
            return Some(tr!("limits.corrected", value = format_count(in_force)));
        }
        (spec.key == LimitKey::CopyMb && value > X11_COPY_MB)
            .then(|| crate::i18n::text("limits.x11").to_string())
    }

    fn reset_button(
        &self,
        spec: &'static LimitSpec,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let button = Button::new(("limit-reset", spec.key as usize))
            .icon(IconName::Undo2)
            .ghost()
            .xsmall()
            .tooltip(crate::i18n::text("limits.reset"))
            .on_click(cx.listener(move |page, _, _, cx| {
                page.adjusted = None;
                page.change(vec![(spec.key, spec.default)], cx);
            }));
        let selector: SharedString = format!("limit-reset-{}", spec.name).into();
        div()
            .debug_selector(move || selector.to_string())
            .child(button)
    }
}
