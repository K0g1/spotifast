//! The desktop renderer owns presentation and vsync. Only a lower limit
//! needs a second clock. There is no timer thread or perpetual repaint
//! request here: a window with nothing to draw continues to sleep.

use std::time::{Duration, Instant};

use crate::power::Budget;

#[cfg(target_os = "macos")]
mod one_shot;

/// Zero follows the current display. Do not accept an accidental one-second
/// pause per frame from a hand-edited settings file.
pub(crate) fn read_cap<'de, D: serde::Deserializer<'de>>(input: D) -> Result<u32, D::Error> {
    use serde::Deserialize;
    Ok(serde_json::Value::deserialize(input)?
        .as_u64()
        .filter(|value| (30..=360).contains(value))
        .map_or(0, |value| value as u32))
}

/// The effective ceiling, where zero on either input means no extra limit.
/// The original per-visualizer choices are never overwritten.
pub(crate) fn limit(rate: u32, ceiling: u32) -> u32 {
    match (rate, ceiling) {
        (0, other) | (other, 0) => other,
        _ => rate.min(ceiling),
    }
}

/// A single native window. The shell replaces this along with its surface
/// on a switch between the main window and the mini player.
#[derive(Default)]
pub struct FramePacer {
    next: Option<(u32, Instant)>,
    #[cfg(target_os = "macos")]
    clock: one_shot::Clock,
    geometry: Option<(Option<egui::Rect>, Option<bool>)>,
}

impl FramePacer {
    /// Called once per native frame, *before* egui computes stable_dt. A
    /// second egui layout pass never pays for another frame. Native events
    /// can trigger redraws independently of egui's repaint requests, so
    /// limiting only animation timers would miss wheel, hover and drag.
    pub fn prepare(
        &mut self,
        input: &mut egui::RawInput,
        screen_hz: u32,
        cap: u32,
        budget: Budget,
    ) {
        let view = input.viewport();
        if view.visible() == Some(false) || view.close_requested() || budget == Budget::Background {
            *self = Self::default();
            return;
        }
        let geometry = (input.screen_rect, view.focused);
        if self.geometry.replace(geometry) != Some(geometry) {
            // In particular, keep the OS's live-resize and refocus path
            // synchronous, rather than holding up the window manager.
            self.next = None;
        }

        let ceiling = if budget == Budget::Saver {
            limit(cap, 30)
        } else {
            cap
        };
        let target = limit(screen_hz, ceiling);
        if target > 0 {
            // egui assumes 60 Hz on the first step after idle. At 120 Hz
            // that's two frames' worth of scroll or animation in one step.
            input.predicted_dt = 1.0 / target as f32;
        }

        let now = Instant::now();
        let wait = self.delay(now, screen_hz, ceiling);
        if !wait.is_zero() {
            // Only for a cap *below* native refresh, never for the default
            // foreground path. eframe has already dequeued the input. Keep
            // every event and advance its common time by the actual wait.
            // No spinning, even at low rates.
            #[cfg(target_os = "macos")]
            self.clock.sleep_until(now + wait);
            #[cfg(not(target_os = "macos"))]
            std::thread::sleep(wait);
            let woke = Instant::now();
            #[cfg(target_os = "macos")]
            self.after_wait(now + wait, woke);
            if let Some(time) = &mut input.time {
                *time += woke.saturating_duration_since(now).as_secs_f64();
            }
        }
    }

    /// A late return must not count twice: the current frame only starts
    /// *after* the wait. Re-anchor a missed beat there, not at the old
    /// deadline. Keep the existing phase when the wake was close enough.
    #[cfg(any(test, target_os = "macos"))]
    fn after_wait(&mut self, due: Instant, woke: Instant) {
        if let Some((_, next)) = &mut self.next {
            let period = next.saturating_duration_since(due);
            if woke.saturating_duration_since(due) >= period / 4 {
                *next = woke + period;
            }
        }
    }

    /// Stay on the previous beat, not one interval after the previous
    /// frame finished. Restart on a rate change, a pause or a missed slot;
    /// never hurry through overdue frames.
    fn delay(&mut self, now: Instant, screen_hz: u32, ceiling: u32) -> Duration {
        if ceiling == 0 || (screen_hz != 0 && ceiling >= screen_hz) {
            self.next = None;
            #[cfg(target_os = "macos")]
            {
                self.clock = one_shot::Clock::default();
            }
            return Duration::ZERO;
        }
        let period = Duration::from_secs_f64(1.0 / f64::from(ceiling.clamp(30, 360)));
        let beat = match self.next {
            Some((previous, due))
                if previous == ceiling && now.saturating_duration_since(due) < period / 4 =>
            {
                due
            }
            _ => now,
        };
        self.next = Some((ceiling, beat + period));
        beat.saturating_duration_since(now)
    }
}

/// A variable-refresh display can have no fixed CoreGraphics mode rate.
/// Ask the screen for the *actual window*, not the main display, and
/// keep winit's monitor query as a fallback on older systems.
#[cfg(target_os = "macos")]
pub fn appkit_screen_hz(window: &impl raw_window_handle::HasWindowHandle) -> Option<u32> {
    if !objc2::available!(macos = 12.0) {
        return None;
    }
    objc2::MainThreadMarker::new()?;
    let handle = window.window_handle().ok()?;
    let raw_window_handle::RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return None;
    };
    // SAFETY: the borrowed AppKit window handle keeps the NSView alive for
    // this call; we checked the main thread and retain no raw pointer.
    let view = unsafe { appkit.ns_view.cast::<objc2_app_kit::NSView>().as_ref() };
    let hz = u32::try_from(view.window()?.screen()?.maximumFramesPerSecond()).ok()?;
    crate::milkdrop::is_screen_rate(hz).then_some(hz)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_visualizer_may_run_slower_but_never_faster_than_the_cap() {
        for (value, cap, expected) in [
            (0, 0, 0),
            (60, 0, 60),
            (0, 30, 30),
            (30, 120, 30),
            (144, 120, 120),
            (60, 30, 30),
            (1, 120, 1),
        ] {
            assert_eq!(limit(value, cap), expected);
        }
    }

    #[test]
    fn native_refresh_has_no_second_clock_or_extra_wait() {
        let start = Instant::now();
        let mut clock = FramePacer::default();
        for hz in [0, 60, 120, 144, 165, 240] {
            for cap in [0, hz, hz * 2] {
                for _ in 0..10 {
                    assert_eq!(clock.delay(start, hz, cap), Duration::ZERO);
                    assert!(clock.next.is_none());
                }
            }
        }
    }

    #[test]
    fn the_lower_cap_tracks_deadlines_not_the_cost_of_drawing() {
        let start = Instant::now();
        for (hz, cap) in [(120, 30), (120, 60), (144, 120), (0, 120)] {
            let period = Duration::from_secs_f64(1.0 / f64::from(cap));
            let mut clock = FramePacer::default();
            let mut now = start;
            for frame in 0..1_200 {
                let wait = clock.delay(now, hz, cap);
                let began = now + wait;
                assert_eq!(began, start + period * frame);
                assert!(wait <= period);
                now = began + period * ((frame % 5) + 1) / 7;
            }
        }
    }

    #[test]
    fn a_late_wake_does_not_allow_an_immediate_second_frame() {
        let start = Instant::now();
        let mut clock = FramePacer::default();
        let period = Duration::from_secs_f64(1.0 / 30.0);
        let work = Duration::from_millis(2);
        assert_eq!(clock.delay(start, 60, 30), Duration::ZERO);
        let mut began = start;
        for delay_ms in [0, 145, 133, 0, 107, 178, 0, 84] {
            let now = began + work;
            let wait = clock.delay(now, 60, 30);
            assert_eq!(wait, period - work);
            let due = now + wait;
            began = due + Duration::from_millis(delay_ms);
            clock.after_wait(due, began);
        }
    }

    #[test]
    fn a_nearby_wake_keeps_the_same_phase() {
        let start = Instant::now();
        let mut clock = FramePacer::default();
        let period = Duration::from_secs_f64(1.0 / 60.0);
        let early = Duration::from_micros(500);
        assert_eq!(clock.delay(start, 120, 60), Duration::ZERO);
        for index in 1..=120 {
            let due = start + period * index;
            assert_eq!(clock.delay(due - early, 120, 60), early);
            clock.after_wait(due, due + early);
        }
    }

    #[test]
    fn changing_rates_and_resuming_are_immediate_without_a_catch_up_burst() {
        let mut clock = FramePacer::default();
        let start = Instant::now();
        assert_eq!(clock.delay(start, 120, 30), Duration::ZERO);
        assert_eq!(clock.delay(start, 120, 60), Duration::ZERO);
        let later = start + Duration::from_secs(25);
        assert_eq!(clock.delay(later, 120, 60), Duration::ZERO);
        assert_eq!(
            clock.delay(later, 120, 60),
            Duration::from_secs_f64(1.0 / 60.0)
        );
        assert_eq!(clock.delay(later, 60, 60), Duration::ZERO);
        assert_eq!(clock.delay(later, 120, 60), Duration::ZERO);
    }

    #[test]
    fn predictions_follow_the_current_display_and_egui_keeps_its_inputs() {
        let mut clock = FramePacer::default();
        let mut raw = egui::RawInput {
            time: Some(7.0),
            events: vec![egui::Event::PointerMoved(egui::pos2(4.0, 5.0))],
            ..Default::default()
        };
        let events = raw.events.clone();
        for (hz, cap, expected) in [(120, 0, 120), (60, 120, 60), (120, 60, 60), (0, 30, 30)] {
            clock.prepare(&mut raw, hz, cap, Budget::Normal);
            assert_eq!(raw.predicted_dt, 1.0 / expected as f32);
            assert_eq!(raw.time, Some(7.0));
            assert_eq!(raw.events, events);
        }
        clock.prepare(&mut raw, 120, 30, Budget::Background);
        assert!(clock.next.is_none());
        clock.prepare(&mut raw, 120, 0, Budget::Saver);
        assert_eq!(raw.predicted_dt, 1.0 / 30.0);
        raw.viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .occluded = Some(true);
        clock.prepare(&mut raw, 120, 30, Budget::Normal);
        assert!(clock.next.is_none());
        assert_eq!(raw.time, Some(7.0));
    }
}
