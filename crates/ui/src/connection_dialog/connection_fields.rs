//! The Connection tab: the name, the driver and where the database is.

use dbased_commands::{DatabaseKind, TlsMode};
use gpui::{AnyElement, Context, IntoElement as _, ParentElement as _, Styled as _, div, px};
use gpui_component::{ActiveTheme as _, checkbox::Checkbox, h_flex, input::Input, v_flex};

use super::{ConnectionDialog, LABEL_WIDTH};
use crate::state::{FormErrors, kind_label, may_be_unencrypted, tls_explanation, tls_label};

impl ConnectionDialog {
    pub(super) fn render_connection_panel(
        &self,
        errors: &FormErrors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kinds = [
            (DatabaseKind::Postgres, kind_label(DatabaseKind::Postgres)),
            (DatabaseKind::MySql, kind_label(DatabaseKind::MySql)),
            (DatabaseKind::Sqlite, kind_label(DatabaseKind::Sqlite)),
        ];
        let driver = self.choice(
            "driver",
            &kinds,
            self.form.kind,
            |dialog, kind, window, cx| dialog.set_kind(kind, window, cx),
            cx,
        );
        let endpoint_fields = match self.form.kind {
            DatabaseKind::Sqlite => self.render_file_fields(errors, cx),
            DatabaseKind::Postgres | DatabaseKind::MySql => self.render_server_fields(errors, cx),
        };
        v_flex()
            .gap_2()
            .child(self.field(
                crate::i18n::text("form.name"),
                Input::new(&self.name).into_any_element(),
                errors.name,
                cx,
            ))
            .child(self.field(crate::i18n::text("form.driver"), driver, None, cx))
            .child(endpoint_fields)
            .into_any_element()
    }

    fn render_server_fields(&self, errors: &FormErrors, cx: &mut Context<Self>) -> AnyElement {
        let tls_modes = [TlsMode::Require, TlsMode::Prefer, TlsMode::Disable]
            .map(|mode| (mode, tls_label(mode)));
        let tls = self.choice(
            "tls",
            &tls_modes,
            self.form.tls,
            |dialog, mode, _, cx| dialog.set_tls(mode, cx),
            cx,
        );
        let explanation = tls_explanation(self.form.tls);
        let explanation_color = if may_be_unencrypted(self.form.tls) {
            cx.theme().warning
        } else {
            cx.theme().muted_foreground
        };
        let save_password = Checkbox::new("save-password")
            .label(crate::i18n::text("common.save_password"))
            .checked(self.form.save_password)
            .on_click(cx.listener(|dialog, checked: &bool, _, cx| {
                dialog.set_save_password(*checked, cx);
            }));
        v_flex()
            .gap_2()
            .child(self.field(
                crate::i18n::text("form.host"),
                Input::new(&self.host).into_any_element(),
                errors.host,
                cx,
            ))
            .child(self.field(
                crate::i18n::text("form.port"),
                Input::new(&self.port).into_any_element(),
                errors.port,
                cx,
            ))
            .child(self.field(
                crate::i18n::text("form.database"),
                Input::new(&self.database).into_any_element(),
                None,
                cx,
            ))
            .child(self.field(
                crate::i18n::text("form.user"),
                Input::new(&self.user).into_any_element(),
                errors.user,
                cx,
            ))
            .child(self.field(
                crate::i18n::text("form.password"),
                Input::new(&self.password).mask_toggle().into_any_element(),
                None,
                cx,
            ))
            .child(h_flex().pl(px(LABEL_WIDTH + 8.0)).child(save_password))
            .child(self.field("TLS", tls, None, cx))
            .child(
                div()
                    .pl(px(LABEL_WIDTH + 8.0))
                    .text_xs()
                    .text_color(explanation_color)
                    .child(explanation),
            )
            .into_any_element()
    }
}
