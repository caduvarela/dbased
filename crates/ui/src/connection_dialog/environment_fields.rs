//! The environment of a connection and whether its writes are confirmed (docs/PROJECT.md 16.1).

use dbased_commands::{DatabaseKind, Environment, EnvironmentColor};
use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Selectable as _, Sizable as _,
    button::ButtonVariants as _,
    checkbox::Checkbox,
    h_flex,
    input::Input,
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};

use super::ConnectionDialog;
use crate::{
    environment,
    icons::with_hint,
    state::{EnvironmentChoice, FormErrors},
    toolbar,
};

const BUILT_IN: [(EnvironmentChoice, Environment); 3] = [
    (EnvironmentChoice::Development, Environment::Development),
    (EnvironmentChoice::Staging, Environment::Staging),
    (EnvironmentChoice::Production, Environment::Production),
];

/// What an entry of the environment list does to the form.
#[derive(Clone)]
pub enum EnvironmentPick {
    Choice(EnvironmentChoice),
    Existing {
        name: String,
        color: EnvironmentColor,
    },
}

impl ConnectionDialog {
    pub fn pick_environment(
        &mut self,
        pick: EnvironmentPick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form.custom_name = self.custom_name.read(cx).value().to_string();
        match pick {
            EnvironmentPick::Choice(choice) => self.form.set_environment(choice),
            EnvironmentPick::Existing { name, color } => {
                self.form.use_custom(&name, color);
                self.custom_name
                    .update(cx, |input, cx| input.set_value(name, window, cx));
            }
        }
        if self.form.environment == EnvironmentChoice::Custom && self.form.custom_name.is_empty() {
            self.custom_name
                .update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
    }

    pub fn set_color(&mut self, color: EnvironmentColor, cx: &mut Context<Self>) {
        self.form.custom_color = color;
        cx.notify();
    }

    pub fn set_confirm_writes(&mut self, confirm: bool, cx: &mut Context<Self>) {
        self.form.confirm_writes = confirm;
        cx.notify();
    }

    /// The custom environments of the other connections, each once, so they are typed once.
    fn known_custom_environments(&self, cx: &App) -> Vec<Environment> {
        let mut known: Vec<Environment> = Vec::new();
        for connection in self.state.read(cx).connections.items() {
            let Some(environment @ Environment::Custom { name, .. }) =
                &connection.settings.environment
            else {
                continue;
            };
            let listed = known.iter().any(
                |other| matches!(other, Environment::Custom { name: listed, .. } if listed == name),
            );
            if !listed {
                known.push(environment.clone());
            }
        }
        known
    }

    fn environment_picker(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut form = self.form.clone();
        form.custom_name = self.custom_name.read(cx).value().to_string();
        let chosen = form.chosen_environment();
        let current = self.form.environment;
        let known = self.known_custom_environments(cx);
        let dialog = cx.weak_entity();
        let button = crate::focus::button("environment-picker", cx)
            .small()
            .outline()
            .dropdown_caret(true);
        let button = match &chosen {
            None => button.label(crate::i18n::text("environment.none")),
            Some(Environment::Custom { name, .. }) if name.is_empty() => {
                button.label(crate::i18n::text("environment.custom"))
            }
            Some(environment) => button.child(environment::environment_choice(environment, cx)),
        };
        let picker = button.dropdown_menu(move |menu, _window, _cx| {
            let entry = |pick: EnvironmentPick, item: PopupMenuItem| {
                let dialog = dialog.clone();
                item.on_click(move |_, window, cx| {
                    let pick = pick.clone();
                    dialog
                        .update(cx, |dialog, cx| dialog.pick_environment(pick, window, cx))
                        .ok();
                })
            };
            let badge = |environment: Environment| {
                PopupMenuItem::element(move |_, cx| {
                    environment::environment_choice(&environment, cx)
                })
            };
            let none = PopupMenuItem::new(crate::i18n::text("environment.none"))
                .checked(current == EnvironmentChoice::None);
            let mut menu = menu
                .item(entry(
                    EnvironmentPick::Choice(EnvironmentChoice::None),
                    none,
                ))
                .separator();
            for (choice, environment) in BUILT_IN {
                let item = badge(environment).checked(current == choice);
                menu = menu.item(entry(EnvironmentPick::Choice(choice), item));
            }
            if !known.is_empty() {
                menu = menu.separator();
            }
            for environment in &known {
                let Environment::Custom { name, color } = environment else {
                    continue;
                };
                let pick = EnvironmentPick::Existing {
                    name: name.clone(),
                    color: *color,
                };
                menu = menu.item(entry(pick, badge(environment.clone())));
            }
            let custom = PopupMenuItem::new(crate::i18n::text("environment.custom"));
            menu.separator().item(entry(
                EnvironmentPick::Choice(EnvironmentChoice::Custom),
                custom,
            ))
        });
        toolbar::tagged("environment-picker", h_flex().child(picker))
    }

    fn color_swatches(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut row = h_flex().gap_1().items_center();
        for (index, color) in environment::COLORS.into_iter().enumerate() {
            let selected = color == self.form.custom_color;
            let button = crate::focus::button(("environment-color", index), cx)
                .small()
                .ghost()
                .selected(selected)
                .child(environment::square(environment::color(color, cx)).size(px(14.0)))
                .on_click(cx.listener(move |dialog, _, _, cx| dialog.set_color(color, cx)));
            let framed = div()
                .debug_selector(move || format!("environment-color-{index}"))
                .border_1()
                .rounded(cx.theme().radius)
                .border_color(if selected {
                    cx.theme().foreground
                } else {
                    gpui::transparent_black()
                })
                .child(button);
            row = row.child(with_hint(
                ("environment-color-hint", index),
                SharedString::from(environment::color_name(color)),
                framed,
            ));
        }
        row.into_any_element()
    }

    pub(super) fn render_environment_fields(
        &self,
        errors: &FormErrors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let custom = self.form.environment == EnvironmentChoice::Custom;
        let picker = self.environment_picker(cx).into_any_element();
        let mut fields = v_flex().gap_2().child(self.field(
            crate::i18n::text("environment.field"),
            picker,
            None,
            cx,
        ));
        if custom {
            let swatches = self.color_swatches(cx);
            fields = fields
                .child(self.field(
                    crate::i18n::text("environment.custom_name"),
                    Input::new(&self.custom_name).into_any_element(),
                    errors.environment,
                    cx,
                ))
                .child(self.field(
                    crate::i18n::text("environment.color_field"),
                    swatches,
                    None,
                    cx,
                ));
        }
        let confirm = Checkbox::new("confirm-writes")
            .label(crate::i18n::text("environment.confirm_writes"))
            .checked(self.form.confirm_writes)
            .on_click(cx.listener(|dialog, checked: &bool, _, cx| {
                dialog.set_confirm_writes(*checked, cx);
            }));
        let read_only = Checkbox::new("read-only")
            .label(crate::i18n::text("environment.read_only"))
            .checked(self.form.read_only)
            .on_click(cx.listener(|dialog, checked: &bool, _, cx| {
                dialog.set_read_only(*checked, cx);
            }));
        // @NOTE: SQL can undo it on a server, not on a file opened read only.
        let read_only_help = match self.form.kind {
            DatabaseKind::Sqlite => "environment.read_only_help_file",
            DatabaseKind::Postgres | DatabaseKind::MySql => "environment.read_only_help",
        };
        let modes = self.render_mode_fields(cx);
        fields
            .child(
                div()
                    .debug_selector(|| "confirm-writes".to_string())
                    .child(confirm),
            )
            .child(
                div()
                    .pl(px(24.0))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(crate::i18n::text("environment.confirm_writes_help")),
            )
            .child(
                div()
                    .debug_selector(|| "read-only".to_string())
                    .child(read_only),
            )
            .child(
                div()
                    .pl(px(24.0))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(crate::i18n::text(read_only_help)),
            )
            .child(modes)
            .into_any_element()
    }
}
