// Compile only in the isolated demo. Replay the focus and visibility
// transitions on a separate pacer, not an OS window or a user's power mode.
fn check_transitions() {
    use spotifast::pacing::FramePacer;
    use spotifast::power::{Conditions, budget};
    let mut clock = FramePacer::default();
    let mut input = egui::RawInput {
        time: Some(1.),
        events: vec![egui::Event::PointerMoved(egui::pos2(4., 5.))],
        ..Default::default()
    };
    let events = input.events.clone();
    for (focused, visible, saving, cap, expected_hz) in [
        (true, true, false, 30, 30),
        (false, true, false, 30, 30),
        (true, true, false, 30, 30),
        (true, false, false, 30, 0),
        (true, true, false, 30, 30),
        (true, true, false, 0, 120),
        (true, true, true, 0, 30),
        (true, true, false, 0, 120),
        (true, true, false, 120, 120),
        (true, true, false, 60, 60),
        (false, true, false, 60, 30),
        (true, true, false, 60, 60),
    ] {
        input.focused = focused;
        let view = input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
        view.focused = Some(focused);
        view.occluded = Some(!visible);
        let mode = budget(
            Conditions {
                saver: saving,
                ..Default::default()
            },
            visible,
            focused,
        );
        let (wait, _, _) = clock.prepare(&mut input, 120, cap, mode);
        assert_eq!(wait, 0., "a transition requested a redundant delay");
        assert_eq!(input.time, Some(1.));
        assert_eq!(input.events, events);
        if visible {
            assert_eq!(input.predicted_dt, 1. / expected_hz as f32);
        } else {
            assert_eq!(mode, Budget::Background);
        }
    }
}

pub fn note_wait(sample: (f64, f64, bool), raw: &egui::RawInput, app: &App) {
    static CHECK: OnceLock<()> = OnceLock::new();
    CHECK.get_or_init(check_transitions);
    TRIAL.with_borrow_mut(|trial| {
        if !trial.finished {
            assert!(trial.waits.len() < MAX_FRAMES);
            trial.waits.push([
                trial.start.elapsed().as_secs_f64(),
                sample.0,
                sample.1,
                f64::from(u8::from(sample.2)),
                f64::from(u8::from(raw.focused)),
                f64::from(app.screen_hz),
                f64::from(app.settings.global_fps),
                f64::from(u8::from(app.budget == Budget::Saver)),
            ]);
        }
    });
}
