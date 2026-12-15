//! Demo-only instrumentation copied to untracked scratch builds.
//! A continuous input workload is intentional only during active phases.
//! A UI callback, a drawable submission and a presentation are different events.
use spotifast::{app::App, model::Action, power::Budget};
use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const IDLE: f64 = 3.0;
const SCROLL: f64 = 5.0;
const DRAWER: f64 = 17.0;
const LIBRARY: f64 = 26.6;
const FINISH: f64 = 31.4;
const END: f64 = 32.3;
const LIBRARY_TOGGLES: usize = 16;
const TOGGLES: usize = 32;
const MAX_FRAMES: usize = 40_000;

static RENDERER: OnceLock<(String, String)> = OnceLock::new();

pub fn graphics(renderer: &str, adapter: &str) {
    RENDERER
        .set((renderer.to_owned(), adapter.to_owned()))
        .expect("a single benchmark window");
}

#[cfg(target_os = "macos")]
fn media_time() -> f64 {
    #[link(name = "QuartzCore", kind = "framework")]
    unsafe extern "C" {
        fn CACurrentMediaTime() -> f64;
    }
    // SAFETY: no arguments or ownership, same monotonic host seconds as Metal.
    unsafe { CACurrentMediaTime() }
}

struct Trial {
    start: Instant,
    start_host_s: f64,
    offset: f32,
    toggles: Vec<[f64; 3]>,
    library_toggles: Vec<[f64; 3]>,
    frames: Vec<[f64; 14]>,
    finished: bool,
    active_hooks: u32,
    hidden_hooks: u32,
}

impl Trial {
    fn new() -> Self {
        let start = Instant::now();
        #[cfg(target_os = "macos")]
        let start_host_s = media_time();
        #[cfg(not(target_os = "macos"))]
        let start_host_s = 0.0;
        Self {
            start,
            start_host_s,
            offset: 0.,
            toggles: Vec::with_capacity(TOGGLES),
            library_toggles: Vec::with_capacity(LIBRARY_TOGGLES),
            frames: Vec::with_capacity(MAX_FRAMES),
            finished: false,
            active_hooks: 0,
            hidden_hooks: 0,
        }
    }

    fn write(&self) {
        let path = std::env::var_os("MOTION_UI_TRACE").expect("missing trace path");
        let (renderer, adapter) = RENDERER.get().expect("renderer was not identified");
        let record = serde_json::json!({
            "schema_version": 1,
            "renderer": renderer,
            "adapter": adapter,
            "timebase": if cfg!(target_os="macos") { "CACurrentMediaTime" } else { "relative" },
            "start_host_s": self.start_host_s,
            "phases": [
                {"name":"idle","start_s":IDLE+0.35,"end_s":SCROLL-0.1},
                {"name":"scroll","start_s":SCROLL,"end_s":DRAWER},
                {"name":"drawer","start_s":DRAWER,"end_s":LIBRARY},
                {"name":"library","start_s":LIBRARY,"end_s":FINISH}
            ],
            "toggle_columns":["scheduled_s","dispatched_s","action"],
            "toggles":self.toggles,
            "library_toggle_columns":["scheduled_s","dispatched_s","target_visible"],
            "library_toggles":self.library_toggles,
            "active_hooks": self.active_hooks,
            "hidden_hooks": self.hidden_hooks,
            "columns":["frame","t_s","ui_ms","offset_pt","panel","passes","width_pt","height_pt",
                       "pixels_per_point","screen_hz","focused","visible","power_budget","library_visible"],
            "frames":self.frames
        });
        let file = std::fs::File::create_new(path).expect("new trace");
        let mut stream = std::io::BufWriter::new(file);
        serde_json::to_writer(&mut stream, &record).expect("write UI trace");
        std::io::Write::flush(&mut stream).expect("flush UI trace");
    }
}

thread_local! {
    static TRIAL: RefCell<Trial> = RefCell::new(Trial::new());
}

pub fn drive(app: &mut App, ctx: &egui::Context, input: &mut egui::RawInput) {
    TRIAL.with_borrow_mut(|run| {
        if run.finished {
            return;
        }
        input.events.clear();
        let t = run.start.elapsed().as_secs_f64();
        if t < IDLE {
            ctx.request_repaint();
        } else if t < SCROLL {
            ctx.request_repaint_after(Duration::from_secs_f64(SCROLL - t));
        } else if t < FINISH {
            run.active_hooks += 1;
            if input.viewport().visible() == Some(false) || !input.focused {
                run.hidden_hooks += 1;
            }
            input
                .events
                .push(egui::Event::PointerMoved(egui::pos2(490., 330.)));
            if t < DRAWER {
                // Three smooth round trips over the same 1,000-point span.
                // Real elapsed time, not frames, drives the requested distance.
                let target =
                    500. * ((((t - SCROLL) * std::f64::consts::FRAC_PI_2).cos() as f32) - 1.);
                input.events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0., target - run.offset),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Trackpad,
                    modifiers: egui::Modifiers::default(),
                });
                run.offset = target;
            } else if t < LIBRARY {
                let step = run.toggles.len();
                let due = DRAWER + 0.3 * step as f64;
                if step < TOGGLES && t >= due {
                    let (action, code) = match step % 8 {
                        3 => (Action::ToggleQueuePanel, 2.),
                        4 => (Action::ToggleLyricsPanel, 3.),
                        _ => (Action::ToggleFriendsPanel, 1.),
                    };
                    run.toggles.push([due, t, code]);
                    app.actions.push(action);
                }
            } else {
                let step = run.library_toggles.len();
                let due = LIBRARY + 0.3 * step as f64;
                if step < LIBRARY_TOGGLES && t >= due {
                    run.library_toggles.push([due, t, (step % 2) as f64]);
                    app.actions.push(Action::ToggleSidebar);
                }
            }
            ctx.request_repaint();
        } else if t < END {
            // Let outstanding drawable callbacks finish without a spin loop.
            ctx.request_repaint_after(Duration::from_secs_f64(END - t));
        } else {
            run.finished = true;
            run.write();
            app.actions.push(Action::Quit);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            ctx.request_repaint();
        }
    });
}

pub fn record(app: &App, ctx: &egui::Context, begin: Instant) {
    let elapsed_ms = begin.elapsed().as_secs_f64() * 1_000.;
    TRIAL.with_borrow_mut(|run| {
        if run.finished {
            return;
        }
        let frame = ctx.cumulative_frame_nr() as f64;
        let library = f64::from(u8::from(app.settings.sidebar_visible));
        let offset = app.page_scroll.as_ref().map_or(-1., |(_, v)| f64::from(*v));
        let panel = if app.show_friends_panel {
            1.
        } else if app.show_queue_panel {
            2.
        } else if app.show_lyrics_panel {
            3.
        } else {
            0.
        };
        if let Some(last) = run.frames.last_mut()
            && last[0] == frame
        {
            last[2] += elapsed_ms;
            last[3] = offset;
            last[4] = panel;
            last[5] += 1.;
            last[13] = library;
            return;
        }
        let (rect, focused, visible) =
            ctx.input(|i| (i.viewport_rect(), i.focused, i.viewport().visible()));
        let power = match app.budget {
            Budget::Normal => 0.,
            Budget::Saver => 1.,
            Budget::Background => 2.,
        };
        assert!(run.frames.len() < MAX_FRAMES, "benchmark trace full");
        run.frames.push([
            frame,
            begin.saturating_duration_since(run.start).as_secs_f64(),
            elapsed_ms,
            offset,
            panel,
            1.,
            f64::from(rect.width()),
            f64::from(rect.height()),
            f64::from(ctx.pixels_per_point()),
            f64::from(app.screen_hz),
            f64::from(u8::from(focused)),
            visible.map_or(-1., |v| f64::from(u8::from(v))),
            power,
            library,
        ]);
    });
}
