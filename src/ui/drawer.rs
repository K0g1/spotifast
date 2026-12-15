//! Listening activity, Queue and Lyrics share one moving edge. Only one
//! panel is laid out at a time, at its normal reading width, even halfway
//! through a slide. A switch fades through the panel colour instead of
//! stacking two (potentially very long) lists or saving a screenshot.

use egui::{Frame, Id, Panel, Ui, UiBuilder, Vec2};

use crate::{app::App, model::Action, motion, theme::SIDE_PANEL_MIN_WIDTH};

/// The two edges use one input clock and the same motion settings. Context
/// state is per-window and is reset instead of replayed after a different view.
#[derive(Clone, Copy)]
pub(super) struct FrameTime {
    pub now: f64,
    pub frame: u64,
    snap: bool,
}

impl FrameTime {
    fn read(ctx: &egui::Context, window_hidden: bool) -> Self {
        let (now, hidden) = ctx.input(|i| (i.time, i.viewport().visible() == Some(false)));
        Self {
            now,
            frame: ctx.cumulative_frame_nr(),
            snap: hidden || window_hidden || motion::reduced(ctx),
        }
    }

    pub fn should_snap(self, last: f64, frame: u64) -> bool {
        self.snap || self.frame.saturating_sub(frame) > 1 || self.now < last
    }

    pub fn start(self, last: f64) -> f64 {
        // The action took effect just after the previous UI pass. Count
        // its time, but not a long idle gap before a menu action.
        last.max(self.now - 1.0 / 60.0)
    }
}

/// A quick takeoff with a soft landing, independent of the display rate.
pub(super) fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3) * (1.0 + 1.7 * t)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum View {
    Queue,
    Activity,
    Lyrics,
}

impl View {
    fn id(self) -> &'static str {
        match self {
            Self::Queue => "queue-panel",
            Self::Activity => "friends-panel",
            Self::Lyrics => "lyrics-panel",
        }
    }

    fn limit(self) -> f32 {
        match self {
            Self::Queue | Self::Activity => 560.0,
            Self::Lyrics => 640.0,
        }
    }

    fn chosen(self, app: &App) -> f32 {
        match self {
            Self::Queue | Self::Activity => app.settings.queue_width,
            Self::Lyrics => app.settings.lyrics_width,
        }
    }

    fn fitted(self, app: &App, room: f32) -> f32 {
        self.chosen(app).clamp(
            SIDE_PANEL_MIN_WIDTH,
            room.clamp(SIDE_PANEL_MIN_WIDTH, self.limit()),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    view: Option<View>,
    // Fractions of the shared Queue/Activity width and of the Lyrics
    // width. Resolving them *after* the library yields room also makes
    // a window resize during a switch safe.
    widths: Vec2,
    opacity: f32,
}

impl Pose {
    fn settled(view: Option<View>) -> Self {
        let widths = match view {
            Some(View::Queue | View::Activity) => Vec2::X,
            Some(View::Lyrics) => Vec2::Y,
            None => Vec2::ZERO,
        };
        Self {
            view,
            widths,
            opacity: if view.is_some() { 1.0 } else { 0.0 },
        }
    }

    fn open(self) -> f32 {
        self.widths.x + self.widths.y
    }

    fn interpolate(self, to: Self, t: f32) -> Self {
        // A quick takeoff with a soft landing. Use the same curve at every
        // refresh rate, and the last painted pose as the start on reversal.
        let eased = ease(t);
        let widths = self.widths + (to.widths - self.widths) * eased;
        let switching = self.view.is_some() && to.view.is_some() && self.view != to.view;
        let (view, opacity) = if switching {
            // A brief wash out, followed by a longer reveal.
            let cut = 0.25;
            if t < cut {
                (self.view, self.opacity * (1.0 - t / cut))
            } else {
                (to.view, 1.0 - ((1.0 - t) / (1.0 - cut)).powi(2))
            }
        } else {
            (
                to.view.or(self.view),
                self.opacity + (to.opacity - self.opacity) * eased,
            )
        };
        Self {
            view,
            widths,
            opacity,
        }
    }
}

#[derive(Clone, Copy)]
struct Slide {
    from: Pose,
    to: Pose,
    current: Pose,
    start: f64,
    duration: f32,
    last: f64,
    frame: u64,
}

impl Slide {
    fn new(target: Pose, now: f64, frame: u64) -> Self {
        Self {
            from: target,
            to: target,
            current: target,
            start: now,
            duration: 0.0,
            last: now,
            frame,
        }
    }

    fn advance(&mut self, target: Pose, now: f64, frame: u64, reduced: bool) {
        // Restore an already-open panel as-is on startup, returning from
        // full screen, or after signing back in. Never replay stale content.
        let timing = FrameTime {
            now,
            frame,
            snap: reduced,
        };
        if timing.should_snap(self.last, self.frame) {
            *self = Self::new(target, now, frame);
            return;
        }
        if self.to != target {
            self.from = self.current;
            self.to = target;
            self.start = timing.start(self.last);
            let distance = (self.from.open() - target.open()).abs().sqrt();
            self.duration = if target.view.is_none() {
                0.150 * distance
            } else if self.from.view.is_some() && self.from.view != target.view {
                0.132
            } else {
                0.185 * distance.max(0.3)
            };
        }
        if self.duration > 0.0 {
            let t = (now - self.start) as f32 / self.duration;
            if t >= 1.0 {
                self.current = self.to;
                self.duration = 0.0;
            } else {
                self.current = self.from.interpolate(self.to, t);
            }
        } else {
            self.current = target;
        }
        self.last = now;
        self.frame = frame;
    }
}

fn animate(ctx: &egui::Context, target: Pose, timing: FrameTime) -> Slide {
    let FrameTime { now, frame, snap } = timing;
    let slide = ctx.data_mut(|data| {
        let state = data.get_temp_mut_or_insert_with(Id::unique("right-drawer"), || {
            Slide::new(target, now, frame)
        });
        state.advance(target, now, frame, snap);
        *state
    });
    if slide.duration > 0.0 {
        ctx.request_repaint();
    }
    slide
}

pub(super) fn show(app: &mut App, ui: &mut Ui) {
    let selected = [
        app.show_queue_panel.then_some(View::Queue),
        app.show_lyrics_panel.then_some(View::Lyrics),
        app.show_friends_panel.then_some(View::Activity),
    ];
    let timing = FrameTime::read(ui.ctx(), app.window_hidden);
    let library = super::sidebar::animate(ui.ctx(), app.settings.sidebar_visible, timing);
    let page_room = super::topbar::least_width_for_library(ui.ctx(), Some(library.fraction));
    let mut views = selected.into_iter().flatten();
    let target = Pose::settled(views.next());
    // Regular actions are mutually exclusive. A demo layout can explicitly
    // request several panels at once, in their original right-to-left order.
    if views.next().is_some() {
        super::sidebar::show_beside(app, ui, SIDE_PANEL_MIN_WIDTH, page_room, library);
        for view in selected.into_iter().flatten() {
            panel(
                app,
                ui,
                Pose::settled(Some(view)),
                Some(view),
                false,
                page_room,
            );
        }
        return;
    }
    let slide = animate(ui.ctx(), target, timing);
    super::sidebar::show_beside(
        app,
        ui,
        SIDE_PANEL_MIN_WIDTH * slide.current.open(),
        page_room,
        library,
    );
    panel(
        app,
        ui,
        slide.current,
        target.view,
        slide.duration > 0.0,
        page_room,
    );
}

/// Standalone entry points used outside the main window layout.
pub(super) fn standalone(app: &mut App, ui: &mut Ui, view: View) {
    let view = Some(view);
    let page_room = super::topbar::least_width(ui.ctx());
    panel(app, ui, Pose::settled(view), view, false, page_room);
}

fn panel(
    app: &mut App,
    ui: &mut Ui,
    pose: Pose,
    target: Option<View>,
    moving: bool,
    page_room: f32,
) {
    let Some(view) = pose.view.filter(|_| pose.open() > 0.0) else {
        // The page keeps the same widget ids whether the drawer is open or not.
        ui.skip_ahead_auto_ids(1);
        return;
    };
    let id = view.id();
    let available = ui.available_width();
    let room = available - page_room;
    let chosen = view.chosen(app);
    let shell = Panel::right(id)
        .show_separator_line(false)
        .frame(Frame::new().fill(app.palette.panel));
    let shell = if moving {
        let visible = pose.widths.x * View::Queue.fitted(app, room)
            + pose.widths.y * View::Lyrics.fitted(app, room);
        shell.exact_size(visible).resizable(false)
    } else {
        let fit = super::yielding_panel(ui, id, SIDE_PANEL_MIN_WIDTH..=view.limit(), chosen, room);
        shell.default_size(chosen).size_range(fit.range)
    };
    let response = shell.show(ui, |ui| {
        ui.take_available_space();
        let mut rect = ui.max_rect();
        if moving {
            // Stable wrapping and scroll positions. The panel itself clips
            // the off-window tail and reserves just the visible portion.
            rect.set_width(view.fitted(app, room));
        }
        let mut body = ui.new_child(UiBuilder::new().max_rect(rect.shrink(12.0)));
        let opacity = body.opacity() * pose.opacity;
        if pose.view != target {
            body.disable();
        }
        body.set_opacity(opacity);
        let lyrics = view == View::Lyrics;
        let controls =
            super::window_controls_reservation(body.ctx(), !lyrics, lyrics, body.available_width());
        body.add_space(if lyrics {
            controls.lyrics_top
        } else {
            controls.queue_top
        });
        match view {
            View::Queue => super::queue::drawer(app, &mut body),
            View::Lyrics => super::lyrics::drawer(app, &mut body),
            View::Activity => super::friends::drawer(app, &mut body),
        }
    });
    // Only pointer and accessibility resize commands can change the width
    // from the one we supplied. Never save an animated or yielded width,
    // or overwrite a narrower width chosen in full-screen lyrics.
    let width = response.response.rect.width();
    let fitted = view.fitted(app, room).min(available);
    if !moving
        && (width - chosen).abs() > 1.0
        && (super::panel_dragged(ui, id) || (width - fitted).abs() > 1.0)
    {
        match view {
            View::Queue | View::Activity => app.settings.queue_width = width,
            View::Lyrics => app.settings.lyrics_width = width,
        }
        app.actions.push(Action::SettingsChanged);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slide_runs_by_the_clock_not_by_the_frame_count() {
        let closed = Pose::settled(None);
        let open = Pose::settled(Some(View::Activity));
        for hz in [30, 60, 90, 120, 144] {
            let mut slide = Slide::new(closed, 0.0, 0);
            let mut frame = 0;
            let mut time = 0.0;
            for (goal, duration) in [(open, 0.185), (closed, 0.150)] {
                let start = time;
                slide.advance(goal, time, frame, false);
                while slide.duration > 0.0 {
                    let before = slide.current.open();
                    frame += 1;
                    time += 1.0 / f64::from(hz);
                    slide.advance(goal, time, frame, false);
                    let after = slide.current.open();
                    assert!((0.0..=1.0).contains(&after));
                    assert!(if goal == open {
                        after >= before
                    } else {
                        after <= before
                    });
                    assert!(time - start < duration + 1.1 / f64::from(hz));
                }
                assert!(time - start >= duration - 1e-6);
                assert_eq!(slide.current, goal);
            }
        }
    }

    #[test]
    fn slide_reverses_from_the_last_pose_and_swaps_only_one_body() {
        let closed = Pose::settled(None);
        let open = Pose::settled(Some(View::Activity));
        let mut slide = Slide::new(closed, 0.0, 0);
        slide.advance(open, 0.0, 0, false);
        slide.advance(open, 0.06, 1, false);
        let partial = slide.current;
        assert!(partial.open() > 0.0 && partial.open() < 1.0);
        slide.advance(closed, 0.06, 1, false);
        assert_eq!(slide.current, partial);
        slide.advance(closed, 0.09, 2, false);
        assert!(slide.current.open() < partial.open());
        let partial = slide.current;
        slide.advance(open, 0.09, 2, false);
        assert_eq!(slide.current, partial);
        slide.advance(open, 0.30, 3, false);
        assert_eq!(slide.current, open);
        let queue = Pose::settled(Some(View::Queue));
        for step in 0..=16 {
            let now = 0.30 + step as f64 / 120.0;
            slide.advance(queue, now, 3 + step, false);
            assert_eq!(slide.current.widths, Vec2::X, "no change to the page");
            assert_eq!(
                slide.current.view,
                if step < 4 { open.view } else { queue.view }
            );
        }
        assert_eq!(slide.duration, 0.0);
        let lyrics = Pose::settled(Some(View::Lyrics));
        slide.advance(lyrics, 0.45, 20, false);
        assert!((slide.current.open() - 1.0).abs() < 0.0001);
        assert!(slide.current.widths.x > 0.0 && slide.current.widths.y > 0.0);
    }

    #[test]
    fn drawer_snaps_on_reduce_motion_or_returning_from_another_view() {
        let closed = Pose::settled(None);
        let open = Pose::settled(Some(View::Queue));
        let mut slide = Slide::new(open, 1.0, 0);
        assert_eq!(slide.duration, 0.0, "no animation on window restore");
        slide.advance(closed, 300.0, 1, false);
        assert!(
            slide.current.open() > 0.5,
            "ignore idle time before a click"
        );
        slide.advance(closed, 300.005, 2, true);
        assert_eq!(slide.current, closed);
        assert_eq!(slide.duration, 0.0);
        slide.advance(open, 300.010, 3, false);
        assert!(slide.current.open() < 0.5);
        slide.advance(open, 300.015, 5, false);
        assert_eq!(slide.current, open);
        assert_eq!(slide.duration, 0.0);
    }

    #[test]
    fn only_a_visible_unfinished_slide_asks_for_frames() {
        let ctx = egui::Context::default();
        let frame = |time, view, hidden| {
            let mut input = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .occluded = Some(hidden);
            let mut sample = None;
            let mut out = ctx.run_ui(input, |ui| {
                sample = Some(animate(
                    ui.ctx(),
                    Pose::settled(view),
                    FrameTime::read(ui.ctx(), false),
                ));
            });
            let delay = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            out.textures_delta.clear();
            (sample.unwrap().current, delay)
        };
        let active = Some(View::Activity);
        frame(0.0, None, false);
        frame(0.01, None, false);
        let (opening, delay) = frame(0.02, active, false);
        assert!(opening.open() > 0.0 && opening.open() < 1.0);
        assert!(delay.is_zero());
        for step in 1..=3 {
            frame(step as f64, active, false);
        }
        assert_eq!(frame(4.0, active, false).1, std::time::Duration::MAX);
        assert_eq!(
            frame(4.01, None, true),
            (Pose::settled(None), std::time::Duration::MAX)
        );
        assert_eq!(frame(4.02, None, false).1, std::time::Duration::MAX);
    }
}
