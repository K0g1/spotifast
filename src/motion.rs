//! Whether the desktop asks for less motion: Windows' "Animation effects",
//! macOS's "Reduce motion" and GNOME's "Animations". When it does, the
//! interface shows where each animation ends at once: egui's own easing and
//! scrolling to a place, the reveal of a new theme, the fades that follow
//! the song, the lyrics, and rows making room for a drag.

use std::time::{Duration, Instant};

/// How long an answer is trusted before the system is asked again.
const RECHECK: Duration = Duration::from_secs(1);

/// egui's easing time for hover, expansion and similar state changes.
pub const ANIMATION_TIME: f32 = 0.12;

/// The system's preference, asked at most once a second.
#[derive(Default)]
pub struct Motion {
    reduced: bool,
    checked: Option<Instant>,
    /// What the Linux desktop portal said at the last check.
    desktop: Option<bool>,
    /// A test's own answer, whatever the machine it runs on asks for.
    #[cfg(test)]
    pinned: Option<bool>,
}

impl Motion {
    /// Whether less motion is asked for, as of the last check.
    pub fn reduced(&self) -> bool {
        self.reduced
    }

    /// Asks the system again when the last answer is a second old, and
    /// answers whether the preference changed. `desktop_animations` is what
    /// the Linux desktop portal last said about animations, if anything.
    /// The portal wakes the app when that changes, and nothing asks again
    /// a second later, so a new answer from it applies at once.
    pub fn refresh(&mut self, now: Instant, desktop_animations: Option<bool>) -> bool {
        if desktop_animations == self.desktop
            && self
                .checked
                .is_some_and(|checked| now.duration_since(checked) < RECHECK)
        {
            return false;
        }
        self.checked = Some(now);
        self.desktop = desktop_animations;
        #[cfg(test)]
        if let Some(pinned) = self.pinned {
            return self.set(pinned);
        }
        self.set(system_reduced(desktop_animations))
    }

    /// Answers `reduced` from the next check on, for a test that needs one
    /// preference: CI's Windows and macOS machines ask for less motion.
    #[cfg(test)]
    pub fn pin(&mut self, reduced: bool) {
        self.pinned = Some(reduced);
        self.checked = None;
    }

    /// Takes `reduced` as the preference, and answers whether it changed.
    pub fn set(&mut self, reduced: bool) -> bool {
        let changed = self.reduced != reduced;
        self.reduced = reduced;
        changed
    }
}

/// Sets egui's easing and scrolling for `reduced`, none when less motion is
/// asked for, and keeps it for the views' own animations to read.
pub fn apply(ctx: &egui::Context, reduced: bool) {
    let time = if reduced { 0.0 } else { ANIMATION_TIME };
    let scroll = if reduced {
        egui::style::ScrollAnimation::none()
    } else {
        egui::style::ScrollAnimation::default()
    };
    ctx.all_styles_mut(|style| {
        style.animation_time = time;
        style.scroll_animation = scroll;
    });
    ctx.data_mut(|data| data.insert_temp(reduced_id(), reduced));
}

fn reduced_id() -> egui::Id {
    egui::Id::unique("spotifast-reduced-motion")
}

/// Whether less motion is asked for, as last applied to `ctx`.
pub fn reduced(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp(reduced_id()))
        .unwrap_or(false)
}

/// How long an animation of `seconds` takes: none when less motion is asked
/// for, so it shows where it ends at once.
pub fn seconds(ctx: &egui::Context, seconds: f32) -> f32 {
    if reduced(ctx) { 0.0 } else { seconds }
}

/// A scroll to a place over `seconds`, or at once when less motion is asked
/// for.
pub fn scroll(ctx: &egui::Context, seconds: f32) -> egui::style::ScrollAnimation {
    if reduced(ctx) {
        egui::style::ScrollAnimation::none()
    } else {
        egui::style::ScrollAnimation::duration(seconds)
    }
}

/// An immediate-mode reveal must not leave an animation behind every row or
/// card that scrolled past. A channel keeps only four recently affected
/// widgets in this viewport, enough for an outgoing and incoming hover.
#[derive(Clone, Copy, Default)]
struct HoverFades([Option<HoverFade>; 4]);

#[derive(Clone, Copy)]
struct HoverFade {
    id: egui::Id,
    from: f32,
    open: bool,
    began: f64,
    frame: u64,
}

impl HoverFade {
    fn to(self) -> f32 {
        f32::from(u8::from(self.open))
    }

    fn sample(self, now: f64) -> f32 {
        // Faster entrance, unhurried exit. Use elapsed time, never frame
        // count, so the same interaction feels the same on a 60/120 Hz screen.
        let seconds = if self.open { 0.105 } else { 0.13 };
        let t = ((now - self.began) / seconds).clamp(0.0, 1.0) as f32;
        if t >= 1.0 {
            return self.to();
        }
        let eased = t * t * (3.0 - 2.0 * t);
        self.from + (self.to() - self.from) * eased
    }
}

impl HoverFades {
    fn at(&self, id: egui::Id) -> Option<usize> {
        self.0
            .iter()
            .position(|fade| fade.is_some_and(|fade| fade.id == id))
    }

    fn advance(
        &mut self,
        id: egui::Id,
        open: bool,
        instant: bool,
        now: f64,
        frame: u64,
    ) -> (f32, bool) {
        let slot = self.at(id);
        let old = slot
            .and_then(|slot| self.0[slot])
            .filter(|fade| frame.saturating_sub(fade.frame) <= 1);
        if !open && (old.is_none() || instant) {
            if let Some(slot) = slot {
                self.0[slot] = None;
            }
            return (0.0, false);
        }
        let mut fade = if let Some(old) = old.filter(|old| old.open == open && !instant) {
            old
        } else {
            HoverFade {
                id,
                from: if instant {
                    f32::from(u8::from(open))
                } else {
                    old.map_or(0.0, |old| old.sample(now))
                },
                open,
                began: now,
                frame,
            }
        };
        fade.frame = frame;
        let amount = fade.sample(now);
        let moving = amount != fade.to();
        if !open && !moving {
            if let Some(slot) = slot {
                self.0[slot] = None;
            }
        } else {
            let slot = slot.unwrap_or_else(|| {
                self.0
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, entry)| entry.map(|entry| entry.frame))
                    .map_or(0, |(index, _)| index)
            });
            self.0[slot] = Some(fade);
        }
        (amount, moving)
    }
}

/// A subtle, bounded fade for controls revealed by hover. Interaction uses
/// the actual hover predicate, not the animated opacity. Passing `instant`
/// keeps press/drag or keyboard focus visible on their first frame.
pub(crate) fn hover_fade(
    ui: &egui::Ui,
    channel: &'static str,
    id: egui::Id,
    open: bool,
    instant: bool,
) -> f32 {
    let ctx = ui.ctx();
    let key = egui::Id::unique(("spotifast-hover-fades", ctx.viewport_id(), channel));
    let mut states = ctx
        .data(|data| data.get_temp::<HoverFades>(key))
        .unwrap_or_default();
    // Do not allocate or touch the clock for an untouched control.
    if !open && states.at(id).is_none() {
        return 0.0;
    }
    let (now, hidden) = ui.input(|input| (input.time, input.viewport().visible() == Some(false)));
    let frame = ctx.cumulative_frame_nr();
    let instant = instant || hidden || reduced(ctx);
    let (amount, moving) = states.advance(id, open && !hidden, instant, now, frame);
    if states.0.iter().all(Option::is_none) {
        ctx.data_mut(|data| data.remove::<HoverFades>(key));
    } else {
        ctx.data_mut(|data| data.insert_temp(key, states));
    }
    if moving {
        ctx.request_repaint();
    }
    amount
}

#[cfg(windows)]
fn system_reduced(_desktop_animations: Option<bool>) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut enabled: windows_sys::core::BOOL = 1;
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut windows_sys::core::BOOL).cast(),
            0,
        )
    };
    read != 0 && enabled == 0
}

#[cfg(target_os = "macos")]
fn system_reduced(_desktop_animations: Option<bool>) -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system_reduced(desktop_animations: Option<bool>) -> bool {
    desktop_animations == Some(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_fades_are_time_based_reversible_and_sleep_at_the_ends() {
        let id = egui::Id::unique("control");
        let mut state = HoverFades::default();
        assert_eq!(state.advance(id, false, false, 0.0, 0), (0.0, false));
        assert_eq!(state.advance(id, true, false, 0.0, 1), (0.0, true));
        let (middle, moving) = state.advance(id, true, false, 0.0525, 2);
        assert!((middle - 0.5).abs() < 0.001 && moving);
        assert_eq!(state.advance(id, false, false, 0.0525, 2), (middle, true));
        let (exiting, moving) = state.advance(id, false, false, 0.0925, 3);
        assert!((0.0..middle).contains(&exiting) && moving);
        assert_eq!(state.advance(id, true, false, 0.0925, 3), (exiting, true));
        assert_eq!(state.advance(id, true, false, 0.2, 4), (1.0, false));
        assert_eq!(state.advance(id, false, false, 0.201, 5), (1.0, true));
        assert_eq!(state.advance(id, false, false, 0.335, 6), (0.0, false));
        assert!(state.0.iter().all(Option::is_none));
    }

    #[test]
    fn many_pointer_crossings_use_constant_state_and_an_unseen_widget_does_not_flash() {
        let mut state = HoverFades::default();
        for n in 0..10_000 {
            let id = egui::Id::unique(n);
            if n > 0 {
                state.advance(egui::Id::unique(n - 1), false, false, n as f64 * 0.01, n);
            }
            state.advance(id, true, false, n as f64 * 0.01, n);
        }
        assert_eq!(state.0.iter().flatten().count(), 4);
        let id = egui::Id::unique(9_999_u64);
        assert_eq!(state.advance(id, false, false, 105.0, 10_002), (0.0, false));
        assert!(state.at(id).is_none());
        assert_eq!(state.advance(id, true, true, 106.0, 10_003), (1.0, false));
        assert_eq!(state.advance(id, false, true, 106.0, 10_003), (0.0, false));
    }

    #[test]
    fn visible_hover_ticks_only_during_fade_and_reduced_motion_is_instant() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("visible");
        let frame = |t, show| {
            let mut amount = -1.0;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(t),
                    ..Default::default()
                },
                |ui| {
                    amount = hover_fade(ui, "test", id, show, false);
                },
            );
            output.textures_delta.clear();
            (
                amount,
                output.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            )
        };
        for t in [0.0, 0.016, 0.032] {
            assert_eq!(frame(t, false).0, 0.0);
        }
        let (alpha, delay) = frame(1.0, true);
        assert_eq!(alpha, 0.0);
        assert_eq!(delay, Duration::ZERO);
        assert!((0.0..1.0).contains(&frame(1.05, true).0));
        assert_eq!(frame(1.15, true).0, 1.0);
        for t in [1.16, 1.17, 1.18] {
            let (alpha, delay) = frame(t, true);
            assert_eq!(alpha, 1.0);
            if t > 1.16 {
                assert_ne!(delay, Duration::ZERO);
            }
        }
        apply(&ctx, true);
        assert_eq!(frame(1.19, false).0, 0.0);
        assert_eq!(frame(1.20, true).0, 1.0);
    }

    #[test]
    fn the_system_is_asked_at_most_once_a_second() {
        let mut motion = Motion::default();
        let start = Instant::now();
        motion.refresh(start, None);
        motion.set(true);
        assert!(!motion.refresh(start + Duration::from_millis(500), None));
        assert!(motion.reduced(), "a fresh answer is kept");
    }

    #[test]
    fn a_change_is_reported_once() {
        let mut motion = Motion::default();
        assert!(motion.set(true));
        assert!(!motion.set(true));
        assert!(motion.set(false));
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    #[test]
    fn linux_follows_the_desktops_animations_setting() {
        assert!(system_reduced(Some(false)));
        assert!(!system_reduced(Some(true)));
        assert!(!system_reduced(None));
    }

    /// The portal wakes the app once when its switch changes; that answer
    /// applies then, even within a second of the last check.
    #[cfg(not(any(windows, target_os = "macos")))]
    #[test]
    fn a_portal_change_applies_within_the_second() {
        let mut motion = Motion::default();
        let start = Instant::now();
        assert!(!motion.refresh(start, Some(true)));
        assert!(motion.refresh(start + Duration::from_millis(100), Some(false)));
        assert!(motion.reduced());
        assert!(
            !motion.refresh(start + Duration::from_millis(200), Some(false)),
            "an unchanged answer waits out the second"
        );
        assert!(motion.refresh(start + Duration::from_millis(300), Some(true)));
        assert!(!motion.reduced());
    }

    #[test]
    fn reduced_motion_turns_egui_easing_off() {
        let ctx = egui::Context::default();
        apply(&ctx, true);
        assert_eq!(ctx.global_style().animation_time, 0.0);
        assert_eq!(
            ctx.global_style().scroll_animation,
            egui::style::ScrollAnimation::none()
        );
        apply(&ctx, false);
        assert_eq!(ctx.global_style().animation_time, ANIMATION_TIME);
        assert_eq!(
            ctx.global_style().scroll_animation,
            egui::style::ScrollAnimation::default()
        );
    }

    /// The views' own animations read the same preference: none with less
    /// motion, their own length otherwise.
    #[test]
    fn the_views_own_animations_follow_the_preference() {
        let ctx = egui::Context::default();
        assert_eq!(seconds(&ctx, 0.3), 0.3, "motion until told otherwise");
        apply(&ctx, true);
        assert_eq!(seconds(&ctx, 0.3), 0.0);
        assert_eq!(scroll(&ctx, 0.45), egui::style::ScrollAnimation::none());
        apply(&ctx, false);
        assert_eq!(seconds(&ctx, 0.3), 0.3);
        assert_eq!(
            scroll(&ctx, 0.45),
            egui::style::ScrollAnimation::duration(0.45)
        );
    }
}
