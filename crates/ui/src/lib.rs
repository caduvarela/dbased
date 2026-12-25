//! The only crate allowed to use GPUI. Talks to the core exclusively via `dbased-commands`.

mod actions;
mod browse_panel;
mod client;
mod command_palette;
mod connection_dialog;
mod discard_alert;
mod editor_panel;
mod explorer_panel;
mod export_dialog;
mod grid;
mod icons;
mod password_dialog;
mod registry;
mod results_panel;
mod state;
mod theme;
mod toolbar;
mod unencrypted_alert;
mod workspace;

#[cfg(test)]
mod browse_edit_tests;
#[cfg(test)]
mod browse_tests;
#[cfg(test)]
mod connection_tests;
#[cfg(test)]
mod error_underline_tests;
#[cfg(test)]
mod export_tests;
#[cfg(test)]
mod metadata_tests;
#[cfg(test)]
mod palette_tests;
#[cfg(test)]
mod sqlite_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod transaction_tests;

use dbased_commands::UiLink;
use gpui::{AppContext as _, TitlebarOptions, WindowOptions};
use gpui_component::Root;

#[cfg(feature = "scenarios")]
pub use workspace::Scenario;
use workspace::Workspace;

/// Registers what the UI needs at app level: components, key bindings.
fn init(cx: &mut gpui::App) {
    gpui_component::init(cx);
    theme::install(cx);
    actions::bind_keys(cx);
}

/// Opens the main window on `link` and runs until it closes.
pub fn run(link: UiLink) {
    run_with(
        link,
        |_| {},
        |workspace, _, cx| {
            let Some(file) = theme::ThemeChoiceFile::in_config_dir() else {
                return;
            };
            workspace.update(cx, |workspace, cx| workspace.remember_theme(file, cx));
        },
    );
}

/// Runs a screenshot scenario at a fixed window size (docs: dev/README.md).
#[cfg(feature = "scenarios")]
pub fn run_scenario(link: UiLink, scenario: Scenario, dark: bool) {
    run_with(
        link,
        |options| {
            let origin = gpui::point(gpui::px(0.0), gpui::px(0.0));
            let size = gpui::size(gpui::px(1440.0), gpui::px(900.0));
            options.window_bounds = Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(
                origin, size,
            )));
        },
        move |workspace, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.run_scenario(scenario, dark, window, cx);
            });
        },
    );
}

fn run_with(
    link: UiLink,
    customize: impl FnOnce(&mut WindowOptions) + 'static,
    after_open: impl FnOnce(&gpui::Entity<Workspace>, &mut gpui::Window, &mut gpui::App) + 'static,
) {
    gpui_platform::application()
        .with_assets(icons::AppAssets)
        .run(move |cx| {
            init(cx);
            cx.on_window_closed(|cx, _window| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let mut options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("DBased".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            customize(&mut options);
            let opened = cx.open_window(options, |window, cx| {
                let view = cx.new(|cx| Workspace::new(link, window, cx));
                after_open(&view, window, cx);
                cx.new(|cx| Root::new(view, window, cx))
            });
            if let Err(error) = opened {
                eprintln!("failed to open window: {error}");
                cx.quit();
            }
        });
}
