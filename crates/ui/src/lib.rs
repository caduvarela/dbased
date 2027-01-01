//! The only crate allowed to use GPUI. Talks to the core exclusively via `dbased-commands`.

rust_i18n::i18n!("locales", fallback = "en");

#[macro_use]
mod i18n;
mod actions;
mod browse_panel;
mod certificate_texts;
mod client;
mod colors;
mod confirm_write;
mod connection_dialog;
#[cfg(test)]
mod contrast;
mod discard_alert;
mod editor_panel;
mod environment;
mod explorer_panel;
mod export_dialog;
mod focus;
mod folder_dialog;
mod follow;
mod grid;
mod grid_copy;
mod grid_keys;
mod history_dialog;
mod host_key_dialog;
mod icons;
mod key_menu;
mod leave_dialog;
mod limits_page;
mod look;
mod menus;
mod modal;
mod moved_panel;
mod parameters_dialog;
mod password_dialog;
mod popup;
mod query_conflict_dialog;
mod query_folder;
mod question_dialog;
mod registry;
mod rename_query_dialog;
mod results_panel;
mod retry_alert;
mod routine_panel;
mod search_box;
mod settings;
mod settings_dialog;
mod share_dialog;
mod smooth_scroll;
mod sql_highlight;
mod ssh_texts;
mod startup;
mod state;
mod theme;
mod toolbar;
mod toolbar_actions;
mod transaction_dialogs;
mod transaction_texts;
mod value_panel;
mod value_view;
mod workspace;

#[cfg(test)]
mod tests;

pub use startup::StartupNotice;

use std::{cell::Cell, rc::Rc};

use dbased_commands::{RestoredSession, UiLink};
use gpui::{AppContext as _, TitlebarOptions, WindowOptions};
use gpui_component::Root;

#[cfg(all(feature = "perf", target_os = "linux"))]
pub use workspace::PerfRun;
#[cfg(feature = "scenarios")]
pub use workspace::Scenario;
use workspace::Workspace;

/// Registers what the UI needs at app level: components, key bindings.
fn init(cx: &mut gpui::App) {
    gpui_component::init(cx);
    sql_highlight::install();
    theme::install(cx);
    modal::install(cx);
    actions::bind_keys(cx);
    workspace::install_native_menus(cx);
}

/// Opens the main window on `link`, showing the `restored` session, and runs until it
/// closes. True when an update asks the app to be started again.
pub fn run(link: UiLink, notices: Vec<StartupNotice>, restored: RestoredSession) -> bool {
    let saved_window = restored.layout.window;
    let relaunch = Rc::new(Cell::new(false));
    let asked = Rc::clone(&relaunch);
    run_with(
        link,
        move |options, cx| {
            let displays: Vec<_> = cx
                .displays()
                .iter()
                .map(|display| display.bounds())
                .collect();
            if let Some(bounds) = startup::restored_window_bounds(saved_window, &displays) {
                options.window_bounds = Some(bounds);
            }
        },
        move |workspace, window, cx| {
            workspace.update(cx, |workspace, _| workspace.set_relaunch_flag(asked));
            let store = settings::SettingsStore::in_config_dir();
            fill_workspace(workspace, store.as_ref(), restored, &notices, window, cx);
        },
    );
    relaunch.get()
}

/// What a start puts in a new workspace.
// @NOTE: the window has no `Root` yet, so nothing here may ask it about dialogs.
fn fill_workspace(
    workspace: &gpui::Entity<Workspace>,
    store: Option<&settings::SettingsStore>,
    restored: RestoredSession,
    notices: &[StartupNotice],
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) {
    workspace.update(cx, |workspace, cx| {
        if let Some(store) = store {
            workspace.load_settings(store, window, cx);
        }
        workspace.restore_session(restored, window, cx);
        workspace.show_startup_notices(notices, window, cx);
    });
}

/// The window size `scripts/ui-shots.sh` asks for, as `1024x640`.
#[cfg(feature = "scenarios")]
fn shot_size() -> Option<gpui::Size<gpui::Pixels>> {
    let asked = std::env::var("DBASED_SHOT_SIZE").ok()?;
    let (width, height) = asked.split_once('x')?;
    let pixels = |side: &str| side.parse().ok().map(gpui::px);
    Some(gpui::size(pixels(width)?, pixels(height)?))
}

/// Runs a screenshot scenario at a fixed window size (docs: dev/README.md).
#[cfg(feature = "scenarios")]
pub fn run_scenario(link: UiLink, scenario: Scenario, dark: bool, portuguese: bool) {
    run_with(
        link,
        |options, _| {
            let origin = gpui::point(gpui::px(0.0), gpui::px(0.0));
            let size = shot_size().unwrap_or(gpui::size(gpui::px(1440.0), gpui::px(900.0)));
            options.window_bounds = Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(
                origin, size,
            )));
        },
        move |workspace, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.run_scenario(scenario, dark, portuguese, window, cx);
            });
        },
    );
}

/// Runs one benchmark at a fixed window size and quits (docs: dev/README.md).
#[cfg(all(feature = "perf", target_os = "linux"))]
pub fn run_perf(link: UiLink, run: PerfRun) {
    run_with(
        link,
        |options, _| {
            let origin = gpui::point(gpui::px(0.0), gpui::px(0.0));
            let size = gpui::size(gpui::px(1920.0), gpui::px(1080.0));
            options.window_bounds = Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(
                origin, size,
            )));
        },
        move |workspace, window, cx| {
            workspace.update(cx, |workspace, cx| workspace.run_perf(run, window, cx));
        },
    );
}

#[cfg(target_os = "linux")]
fn window_icon() -> Option<std::sync::Arc<image::RgbaImage>> {
    let bytes = include_bytes!("../../../assets/icon/png/dbased-128.png");
    let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    Some(std::sync::Arc::new(decoded.into_rgba8()))
}

fn run_with(
    link: UiLink,
    customize: impl FnOnce(&mut WindowOptions, &gpui::App) + 'static,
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
                    appears_transparent: true,
                    traffic_light_position: Some(gpui::point(gpui::px(9.0), gpui::px(9.0))),
                }),
                // @NOTE: Linux desktops match the window to dbased.desktop by this name.
                app_id: Some("dbased".into()),
                // @NOTE: we draw the title bar. Where the display cannot do that, it keeps
                // its own and the workspace shows a menu row instead.
                window_decorations: Some(gpui::WindowDecorations::Client),
                app_owns_titlebar_drag: true,
                ..Default::default()
            };
            // @NOTE: X11 takes the icon from the window; Wayland takes it from the desktop file
            // and Windows from the exe resources.
            #[cfg(target_os = "linux")]
            {
                options.icon = window_icon();
            }
            // @NOTE: GPUI's default size ignores the title bar on Windows, which leaves part of
            // the window off a 1080p or smaller screen.
            #[cfg(target_os = "windows")]
            {
                let restored =
                    gpui::Bounds::centered(None, gpui::size(gpui::px(1100.0), gpui::px(640.0)), cx);
                options.window_bounds = Some(gpui::WindowBounds::Maximized(restored));
            }
            customize(&mut options, cx);
            let opened = cx.open_window(options, move |window, cx| {
                let view = cx.new(|cx| Workspace::new(link, window, cx));
                after_open(&view, window, cx);
                cx.new(|cx| Root::new(view, window, cx))
            });
            cx.spawn(async move |cx| {
                if let Err(error) = opened.await {
                    eprintln!("failed to open window: {error}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
}
