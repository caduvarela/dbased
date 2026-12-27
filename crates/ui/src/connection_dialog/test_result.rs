//! What "Test connection" answered, and the weaker ways it may offer (docs/PROJECT.md 28.1).

use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Window, div,
};
use gpui_component::{ActiveTheme as _, Sizable as _, button::Button, h_flex, v_flex};

use super::ConnectionDialog;
use crate::{
    retry_alert,
    state::{Retry, TestStatus},
};

impl ConnectionDialog {
    /// Puts the accepted mode in the form (and so in this connection only) and tests again.
    // @NOTE: checked again, so an offer never lowers a mode it was not made for.
    fn allow_retry(&mut self, retry: Retry, window: &mut Window, cx: &mut Context<Self>) {
        if !self.still_offers(retry, cx) {
            return;
        }
        self.set_tls(retry.accepted_as(), cx);
        self.test(window, cx);
    }

    fn still_offers(&self, retry: Retry, cx: &App) -> bool {
        let form = self.collect(cx);
        retry.fits_target(form.tls, &form.host, form.ssh.enabled)
    }

    pub fn confirm_retry(&self, retry: Retry, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().to_string();
        let dialog = cx.entity();
        retry_alert::open(
            retry,
            &name,
            move |window, cx| {
                dialog.update(cx, |dialog, cx| dialog.allow_retry(retry, window, cx));
            },
            window,
            cx,
        );
    }

    pub(super) fn render_test_result(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (text, color) = match &self.state.read(cx).flow.test {
            TestStatus::Idle => return div().into_any_element(),
            TestStatus::Testing => (tr!("form.testing"), theme.muted_foreground),
            TestStatus::Success => (tr!("form.test_success"), theme.success),
            TestStatus::Failed(message) => (message.clone(), theme.danger),
            TestStatus::Refused {
                message,
                retry,
                choose_file,
            } => {
                let (message, retry, choose_file) = (message.clone(), *retry, *choose_file);
                return self.render_refusal(message, retry, choose_file, cx);
            }
        };
        div()
            .text_sm()
            .text_color(color)
            .child(SharedString::from(text))
            .into_any_element()
    }

    fn render_refusal(
        &self,
        message: String,
        retry: Option<Retry>,
        choose_file: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // @NOTE: a test that was in flight may answer for a mode the form no longer has.
        let retry = retry.filter(|retry| self.still_offers(*retry, cx));
        let choose_file = choose_file && retry.is_some();
        let choose = choose_file.then(|| {
            div()
                .debug_selector(|| "choose-certificate".to_string())
                .child(
                    Button::new("choose-certificate")
                        .label(crate::i18n::text("tls.choose_file"))
                        .outline()
                        .small()
                        .on_click(cx.listener(|dialog, _, window, cx| {
                            dialog.choose_ca_file(window, cx);
                        })),
                )
        });
        let offer = retry.map(|retry| {
            div().debug_selector(|| "retry-offer".to_string()).child(
                Button::new("retry-offer")
                    .label(retry_alert::action_label(retry))
                    .outline()
                    .small()
                    .on_click(cx.listener(move |dialog, _, window, cx| {
                        dialog.confirm_retry(retry, window, cx);
                    })),
            )
        });
        v_flex()
            .gap_2()
            .child(
                div()
                    .debug_selector(|| "test-refusal".to_string())
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(SharedString::from(message)),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .children(choose)
                    .children(offer),
            )
            .into_any_element()
    }
}
