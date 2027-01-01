//! The benchmark driver behind `scripts/perf.sh` (dev/README.md). Compiled only with the
//! `perf` feature, which release builds for users do not enable.

use std::{fmt::Write as _, time::Duration, time::Instant};

use dbased_commands::ConnectionId;
use gpui::{
    Action as _, AsyncWindowContext, Context, Modifiers, MouseMoveEvent, PlatformInput, Point,
    ScrollDelta, ScrollEvent, Window, point, px,
};
use gpui_component::WindowExt as _;
use rustix::time::{ClockId, clock_gettime};

use super::{Workspace, scenario};
use crate::{
    actions::{NewConnection, OpenSearch},
    editor_panel::RunMode,
    state::NodeKey,
};

mod grid_cases;
mod value_cases;

const POSTGRES: ConnectionId = ConnectionId(1);
const SETTLE: Duration = Duration::from_millis(1500);
// @NOTE: every yield lets the platform present a frame, which software rendering takes tens of
// milliseconds for, so the run yields only often enough for the fake Core's rows to arrive.
const FRAMES_PER_YIELD: usize = 8;
const YIELD: Duration = Duration::from_millis(4);
// @NOTE: longer than any entrance, so two builds are sampled over the same time.
const DIALOG_ENTRANCE: Duration = Duration::from_millis(140);
const IDLE: Duration = Duration::from_secs(10);
// @NOTE: half of them follow a present, which leaves the p95 of those the sixth worst.
const SCROLL_FRAMES: usize = 200;
const SCRIPT_LINES: usize = 5_000;

// @NOTE: positions in the 1920x1080 benchmark window; update them with the layout.
const GRID: (f32, f32) = (900.0, 900.0);
const EDITOR: (f32, f32) = (900.0, 300.0);
const EXPLORER: (f32, f32) = (140.0, 500.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerfRun {
    /// Time of each frame while scrolling, typing and opening things.
    Frames,
    /// Only the grid cases of those, to compare builds in less time.
    Grid,
    /// Draws and CPU time while nothing happens, with a query tab open.
    Idle,
    /// The same on an app with no connections.
    IdleEmpty,
    /// Process start to the first frame on screen.
    Startup,
}

impl PerfRun {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "frames" => Some(Self::Frames),
            "grid" => Some(Self::Grid),
            "idle" => Some(Self::Idle),
            "idle-empty" => Some(Self::IdleEmpty),
            "startup" => Some(Self::Startup),
            _ => None,
        }
    }
}

/// Times of one kind of frame, in milliseconds.
#[derive(Default)]
struct Samples {
    /// CPU time of the main thread for the input and the frame it causes.
    cpu: Vec<f64>,
    wall: Vec<f64>,
}

impl Samples {
    fn report(&mut self, name: &str) {
        self.cpu.sort_by(f64::total_cmp);
        self.wall.sort_by(f64::total_cmp);
        let mut line = format!("perf frame\t{name}\t{}", self.cpu.len());
        for values in [&self.cpu, &self.wall] {
            for quantile in [0.5, 0.95, 1.0] {
                let rank = ((values.len() as f64 * quantile).ceil() as usize).max(1) - 1;
                // @NOTE: writing to a String cannot fail.
                let _ = match values.get(rank) {
                    Some(value) => write!(line, "\t{value:.2}"),
                    None => write!(line, "\t-"),
                };
            }
        }
        eprintln!("{line}");
    }
}

impl Workspace {
    pub fn run_perf(&mut self, run: PerfRun, window: &mut Window, cx: &mut Context<Self>) {
        if run == PerfRun::Startup {
            // @NOTE: the first callback runs before the first present, the second after it.
            window.on_next_frame(|window, _| {
                window.on_next_frame(|_, cx| {
                    report_first_frame();
                    cx.quit();
                });
            });
            return;
        }
        let workspace = cx.entity();
        cx.spawn_in(window, async move |_, cx| {
            pause(cx, SETTLE).await;
            let driven = match run {
                PerfRun::Frames => measure_frames(&workspace, cx).await,
                PerfRun::Grid => measure_grid(&workspace, cx).await,
                PerfRun::Idle => measure_idle(&workspace, true, cx).await,
                PerfRun::IdleEmpty => measure_idle(&workspace, false, cx).await,
                PerfRun::Startup => Some(()),
            };
            if driven.is_none() {
                eprintln!("perf error\tthe window closed during the run");
            }
            cx.update(|_, cx| cx.quit()).ok();
        })
        .detach();
    }
}

fn report_first_frame() {
    let since_epoch = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    eprintln!("perf first-frame\t{}", since_epoch.as_millis());
}

async fn pause(cx: &mut AsyncWindowContext, duration: Duration) {
    cx.background_executor().timer(duration).await;
}

async fn breathe(frame: usize, cx: &mut AsyncWindowContext) {
    if frame.is_multiple_of(FRAMES_PER_YIELD) {
        pause(cx, YIELD).await;
    }
}

fn thread_cpu() -> f64 {
    let time = clock_gettime(ClockId::ThreadCPUTime);
    time.tv_sec as f64 * 1000.0 + time.tv_nsec as f64 / 1_000_000.0
}

/// Applies `input` and draws the frame it asks for, timing both together: what the main
/// thread does between an event and the scene going to the GPU. Presenting is not counted.
fn frame(
    samples: &mut Samples,
    cx: &mut AsyncWindowContext,
    input: impl FnOnce(&mut Window, &mut gpui::App),
) -> Option<()> {
    let (cpu, wall) = (thread_cpu(), Instant::now());
    // @NOTE: two updates, so the notifications of the input are applied before the draw.
    cx.update(input).ok()?;
    cx.update(|window, cx| window.draw(cx).clear(cx)).ok()?;
    samples.cpu.push(thread_cpu() - cpu);
    samples.wall.push(wall.elapsed().as_secs_f64() * 1000.0);
    Some(())
}

fn at((x, y): (f32, f32)) -> Point<gpui::Pixels> {
    point(px(x), px(y))
}

fn hover(target: (f32, f32), window: &mut Window, cx: &mut gpui::App) {
    let moved = MouseMoveEvent {
        position: at(target),
        ..Default::default()
    };
    window.dispatch_event(PlatformInput::MouseMove(moved), cx);
}

/// A touchpad-like scroll, which the toolkit applies at once and in full.
fn wheel(target: (f32, f32), x: f32, y: f32, window: &mut Window, cx: &mut gpui::App) {
    let scrolled = ScrollEvent {
        position: at(target),
        delta: ScrollDelta::Pixels(point(px(x), px(y))),
        modifiers: Modifiers::default(),
        ..Default::default()
    };
    window.dispatch_event(PlatformInput::Scroll(scrolled), cx);
}

/// Waits until the platform has put a frame on the screen.
async fn present(cx: &mut AsyncWindowContext) -> Option<()> {
    let (presented, on_screen) = async_channel::bounded(1);
    cx.update(|window, _| {
        // @NOTE: the callback runs before the present of its frame, and this task goes on
        // only once that frame is done.
        window.on_next_frame(move |_, _| {
            presented.try_send(()).ok();
        });
    })
    .ok()?;
    on_screen.recv().await.ok()
}

/// Scrolls `SCROLL_FRAMES` frames by (`x`, `y`) pixels each, turning back every `run` frames.
/// Every other frame follows a present, as each frame does in real use; those are reported
/// under `name` and are the figure of the goal, the ones drawn back to back below them.
async fn scroll(
    name: &str,
    target: (f32, f32),
    (x, y): (f32, f32),
    run: usize,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    cx.update(|window, cx| hover(target, window, cx)).ok()?;
    pause(cx, SETTLE).await;
    let mut after_present = Samples::default();
    let mut back_to_back = Samples::default();
    for index in 0..SCROLL_FRAMES {
        let samples = if index.is_multiple_of(2) {
            present(cx).await?;
            &mut after_present
        } else {
            &mut back_to_back
        };
        let direction = if (index / run).is_multiple_of(2) {
            1.0
        } else {
            -1.0
        };
        frame(samples, cx, |window, cx| {
            wheel(target, x * direction, y * direction, window, cx);
        })?;
    }
    after_present.report(name);
    back_to_back.report(&format!("  {name}, no present"));
    Some(())
}

async fn typing(name: &str, text: &str, times: usize, cx: &mut AsyncWindowContext) -> Option<()> {
    let mut samples = Samples::default();
    for _ in 0..times {
        for (index, character) in text.chars().enumerate() {
            frame(&mut samples, cx, |window, cx| {
                scenario::type_text(&character.to_string(), window, cx);
            })?;
            breathe(index, cx).await;
        }
    }
    samples.report(name);
    Some(())
}

/// An input, then the frame the Core's answer leaves to draw, as one sample, so work done while
/// applying the answer shows. The wait for it is in the way of a wall time, so only CPU time is
/// taken.
async fn answered(
    samples: &mut Samples,
    cx: &mut AsyncWindowContext,
    input: impl FnOnce(&mut Window, &mut gpui::App),
) -> Option<()> {
    let cpu = thread_cpu();
    cx.update(input).ok()?;
    cx.update(|window, cx| window.draw(cx).clear(cx)).ok()?;
    pause(cx, Duration::from_millis(500)).await;
    cx.update(|window, cx| window.draw(cx).clear(cx)).ok()?;
    samples.cpu.push(thread_cpu() - cpu);
    Some(())
}

fn set_script(
    workspace: &gpui::Entity<Workspace>,
    script: &str,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    cx.update(|window, cx| {
        let Some(editor) = workspace.read(cx).active_editor(cx) else {
            return;
        };
        editor.update(cx, |editor, cx| {
            editor.set_text(script, window, cx);
            editor.focus(window, cx);
        });
    })
    .ok()
}

fn long_script() -> String {
    let mut script = String::new();
    for line in 0..SCRIPT_LINES {
        // @NOTE: writing to a String cannot fail.
        let _ = writeln!(
            script,
            "select id, email, 'row {line}' as label from users where id = {line};"
        );
    }
    script
}

async fn connect_and_select(
    workspace: &gpui::Entity<Workspace>,
    select: &str,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    cx.update(|_, cx| workspace.update(cx, |workspace, cx| workspace.connect(POSTGRES, cx)))
        .ok()?;
    pause(cx, SETTLE).await;
    set_script(workspace, select, cx)?;
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.run(RunMode::All, window, cx));
    })
    .ok()?;
    pause(cx, SETTLE).await;
    Some(())
}

async fn measure_grid(
    workspace: &gpui::Entity<Workspace>,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    connect_and_select(workspace, "select 100000 40", cx).await?;
    grid_cases::small_and_tall(workspace, cx).await?;
    grid_cases::wide(workspace, cx).await?;
    grid_cases::table_tab(workspace, cx).await?;
    value_cases::measure(workspace, cx).await
}

async fn measure_frames(
    workspace: &gpui::Entity<Workspace>,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    connect_and_select(workspace, "select 100000 40", cx).await?;
    report_memory("after a 100k x 40 result");
    grid_cases::small_and_tall(workspace, cx).await?;
    report_memory("after scrolling it");
    grid_cases::wide(workspace, cx).await?;

    let script = long_script();
    set_script(workspace, &script, cx)?;
    pause(cx, SETTLE).await;
    scroll("editor scroll 5k lines", EDITOR, (0.0, -60.0), 100, cx).await?;

    set_script(workspace, "", cx)?;
    pause(cx, SETTLE).await;
    typing(
        "typing, small script",
        "select * from users u where u.em;\n",
        6,
        cx,
    )
    .await?;
    set_script(workspace, &script, cx)?;
    cx.update(|window, cx| scenario::press("ctrl-end", window, cx))
        .ok()?;
    pause(cx, SETTLE).await;
    typing(
        "typing, 5k-line script",
        "select * from users u where u.em;\n",
        4,
        cx,
    )
    .await?;

    let mut opening = Samples::default();
    let mut searching = Samples::default();
    for _ in 0..8 {
        frame(&mut opening, cx, |window, cx| {
            window.dispatch_action(OpenSearch.boxed_clone(), cx);
        })?;
        pause(cx, Duration::from_millis(100)).await;
        for character in "ord".chars() {
            frame(&mut searching, cx, |window, cx| {
                scenario::type_text(&character.to_string(), window, cx);
            })?;
            pause(cx, YIELD).await;
        }
        cx.update(|window, cx| scenario::press("escape", window, cx))
            .ok()?;
        pause(cx, Duration::from_millis(200)).await;
    }
    opening.report("search box: open");
    searching.report("search box: type");

    measure_dialog(cx).await?;

    measure_explorer(workspace, cx).await?;
    grid_cases::table_tab(workspace, cx).await?;
    value_cases::measure(workspace, cx).await?;
    report_memory("at the end");
    Some(())
}

/// Opens the connection dialog over the workspace and draws every frame of its entrance.
async fn measure_dialog(cx: &mut AsyncWindowContext) -> Option<()> {
    let mut first = Samples::default();
    let mut entering = Samples::default();
    for _ in 0..8 {
        frame(&mut first, cx, |window, cx| {
            window.dispatch_action(NewConnection.boxed_clone(), cx);
        })?;
        let opened = Instant::now();
        // @NOTE: no yield, or presenting takes so long that one frame fills the whole time.
        while opened.elapsed() < DIALOG_ENTRANCE {
            frame(&mut entering, cx, |_, _| {})?;
        }
        cx.update(|window, cx| window.close_dialog(cx)).ok()?;
        pause(cx, SETTLE).await;
    }
    first.report("dialog: first frame");
    entering.report("dialog: entrance frames");
    Some(())
}

async fn measure_explorer(
    workspace: &gpui::Entity<Workspace>,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.expand_first_row(window, cx));
    })
    .ok()?;
    // @NOTE: the connection, then its third schema, which holds the 10k generated tables.
    for key in ["right", "down", "down", "down"] {
        cx.update(|window, cx| scenario::press(key, window, cx))
            .ok()?;
        pause(cx, Duration::from_millis(500)).await;
    }
    let mut expanding = Samples::default();
    for _ in 0..5 {
        answered(&mut expanding, cx, |window, cx| {
            scenario::press("right", window, cx);
        })
        .await?;
        cx.update(|window, cx| scenario::press("left", window, cx))
            .ok()?;
        pause(cx, Duration::from_millis(500)).await;
    }
    expanding.report("explorer: expand 10k tables");
    cx.update(|window, cx| scenario::press("right", window, cx))
        .ok()?;
    pause(cx, SETTLE).await;
    let mut running = Samples::default();
    set_script(workspace, "select 40", cx)?;
    for _ in 0..5 {
        answered(&mut running, cx, |window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.run(RunMode::All, window, cx);
            });
        })
        .await?;
    }
    running.report("run a query, 10k tables open");
    scroll(
        "explorer scroll, 10k tables",
        EXPLORER,
        (0.0, -72.0),
        100,
        cx,
    )
    .await?;
    scroll(
        "grid scroll vertical, 10k tree open",
        GRID,
        (0.0, -78.0),
        SCROLL_FRAMES,
        cx,
    )
    .await?;
    measure_group(workspace, cx).await
}

/// Scrolls a group of 10,000 objects, below the 10k tables of its schema.
async fn measure_group(
    workspace: &gpui::Entity<Workspace>,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    let key = NodeKey::Triggers {
        connection: POSTGRES,
        schema: "generated".to_string(),
    };
    cx.update(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            let commands = workspace.state.update(cx, |state, cx| {
                cx.notify();
                state.open_node(&key)
            });
            workspace.dispatch(commands, cx);
        });
    })
    .ok()?;
    pause(cx, SETTLE).await;
    cx.update(|_, cx| {
        let explorer = workspace.read(cx).explorer.clone();
        explorer.update(cx, |explorer, cx| explorer.scroll_to_row(&key, cx));
    })
    .ok()?;
    pause(cx, SETTLE).await;
    scroll(
        "explorer scroll, 10k triggers",
        EXPLORER,
        (0.0, -72.0),
        100,
        cx,
    )
    .await
}

async fn measure_idle(
    workspace: &gpui::Entity<Workspace>,
    connected: bool,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    if connected {
        connect_and_select(workspace, "select 40", cx).await?;
    }
    pause(cx, Duration::from_secs(3)).await;
    report_memory("when idle");
    idle_window(workspace, "just after input", cx).await?;
    pause(cx, Duration::from_secs(2)).await;
    idle_window(workspace, "left alone", cx).await
}

async fn idle_window(
    workspace: &gpui::Entity<Workspace>,
    moment: &str,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    let draws = cx.update(|_, cx| workspace.read(cx).draws).ok()?;
    let (app, rasterizer) = thread_ticks();
    pause(cx, IDLE).await;
    let drawn = cx.update(|_, cx| workspace.read(cx).draws).ok()? - draws;
    let (app_now, rasterizer_now) = thread_ticks();
    let percent = |before: u64, after: u64| {
        after.saturating_sub(before) as f64 / TICKS_PER_SECOND / IDLE.as_secs_f64() * 100.0
    };
    eprintln!(
        "perf idle\t{moment}\t{drawn}\t{:.2}\t{:.2}",
        percent(app, app_now),
        percent(rasterizer, rasterizer_now)
    );
    Some(())
}

/// The unit of the times in `/proc/self/stat`, fixed by the Linux ABI.
const TICKS_PER_SECOND: f64 = 100.0;

/// User plus system time of the app's threads and, apart, of the software rasterizer's, which
/// stand in for the GPU on a virtual display.
fn thread_ticks() -> (u64, u64) {
    let mut ticks = (0, 0);
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else {
        return ticks;
    };
    for task in tasks.flatten() {
        let stat = std::fs::read_to_string(task.path().join("stat")).unwrap_or_default();
        // @NOTE: the thread name may hold spaces, so fields are counted after its parenthesis.
        let Some((name, fields)) = stat.rsplit_once(')') else {
            continue;
        };
        let used: u64 = fields
            .split_whitespace()
            .skip(11)
            .take(2)
            .filter_map(|field| field.parse::<u64>().ok())
            .sum();
        if name.contains("llvmpipe") {
            ticks.1 += used;
        } else {
            ticks.0 += used;
        }
    }
    ticks
}

fn report_memory(moment: &str) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let resident = |key: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|kibibytes| kibibytes.parse::<u64>().ok())
            .map_or(0, |kibibytes| kibibytes / 1024)
    };
    eprintln!(
        "perf memory\t{moment}\t{}\t{}",
        resident("VmRSS:"),
        resident("RssAnon:")
    );
}
