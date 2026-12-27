//! The "Encryption" choice and the certificate file (docs/PROJECT.md 28.1, 28.7).

use dbased_commands::TlsMode;
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Styled as _, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{ActiveTheme as _, button::Button, h_flex, input::Input, v_flex};

use super::{ConnectionDialog, LABEL_WIDTH, PromptRow};
use crate::state::{FormErrors, may_be_unencrypted, tls_explanation, tls_label};

impl ConnectionDialog {
    pub(super) fn render_encryption(
        &self,
        errors: &FormErrors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let modes = [
            TlsMode::VerifyFull,
            TlsMode::Require,
            TlsMode::Prefer,
            TlsMode::Disable,
        ]
        .map(|mode| (mode, tls_label(mode)));
        let choice = self.choice(
            "tls",
            &modes,
            self.form.tls,
            |dialog, mode, _, cx| dialog.set_tls(mode, cx),
            cx,
        );
        v_flex()
            .gap_2()
            .child(self.field(crate::i18n::text("form.encryption"), choice, None, cx))
            .child(self.render_below_encryption(errors, cx))
            .into_any_element()
    }

    /// The explanation and, with `VerifyFull`, the certificate file. The file row keeps its
    /// place while hidden, so that picking another mode does not move the buttons.
    fn render_below_encryption(&self, errors: &FormErrors, cx: &mut Context<Self>) -> AnyElement {
        let verified = self.form.tls == TlsMode::VerifyFull;
        let with_file = v_flex()
            .col_start(1)
            .row_start(1)
            .min_w_0()
            .gap_2()
            .child(self.explanation(TlsMode::VerifyFull, cx))
            .child(self.render_ca_file(errors, cx))
            .when(!verified, |group| group.invisible());
        let other = (!verified).then(|| {
            div()
                .col_start(1)
                .row_start(1)
                .min_w_0()
                .child(self.explanation(self.form.tls, cx))
        });
        div()
            .grid()
            .grid_cols(1)
            .child(with_file)
            .children(other)
            .into_any_element()
    }

    fn explanation(&self, mode: TlsMode, cx: &mut Context<Self>) -> AnyElement {
        let color = if may_be_unencrypted(mode) {
            cx.theme().warning
        } else {
            cx.theme().muted_foreground
        };
        div()
            .pl(px(LABEL_WIDTH + 8.0))
            .text_xs()
            .text_color(color)
            .child(tls_explanation(mode))
            .into_any_element()
    }

    fn render_ca_file(&self, errors: &FormErrors, cx: &mut Context<Self>) -> AnyElement {
        let browse = div()
            .debug_selector(|| "browse-certificate".to_string())
            .child(
                Button::new("browse-certificate")
                    .label(crate::i18n::text("form.browse"))
                    .outline()
                    .on_click(
                        cx.listener(|dialog, _, window, cx| dialog.choose_ca_file(window, cx)),
                    ),
            );
        let input = h_flex()
            .gap_1()
            .child(div().flex_1().child(Input::new(&self.ca_file)))
            .child(browse)
            .into_any_element();
        let prompt_error = self.prompt_error_of(PromptRow::Certificate).map(|message| {
            div()
                .pl(px(LABEL_WIDTH + 8.0))
                .text_xs()
                .text_color(cx.theme().danger)
                .child(message)
        });
        v_flex()
            .child(self.field(crate::i18n::text("form.ca_file"), input, errors.ca_file, cx))
            .children(prompt_error)
            .into_any_element()
    }

    pub fn choose_ca_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = crate::i18n::text("form.open_prompt");
        self.pick_file(
            PromptRow::Certificate,
            prompt,
            Self::use_ca_file,
            window,
            cx,
        );
    }
}
