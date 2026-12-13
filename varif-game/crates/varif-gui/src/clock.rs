//! The window's side of the world clock.
//!
//! The pump itself lives in [`varif_core::pump`], so every host runs the
//! clock the same way and records each frame that moves it in its
//! [`varif_core::Replay`]. The tests here check the window's play frame.

pub(crate) use varif_core::{apply_elapsed_frame, is_running, until_next_minute};

#[cfg(test)]
mod tests {
    use super::*;
    use varif_core::{load_world, Command, TimeMode, World};

    const FIRST_LEG: &str = varif_core::world_text!(
        include_str!("../../../data/world/start.ron"),
        include_str!("../../../data/world/regions.ron"),
        include_str!("../../../data/world/places.ron"),
        include_str!("../../../data/world/roads.ron"),
        include_str!("../../../data/world/cast.ron"),
        include_str!("../../../data/world/dialogue.ron"),
        include_str!("../../../data/world/towns.ron"),
    );

    fn loaded() -> World {
        load_world(FIRST_LEG).expect("the first leg data should load")
    }

    /// Draws one play frame at `time` seconds on egui's clock, with no window.
    fn show_play(app: &mut crate::App, ctx: &eframe::egui::Context, time: f64) {
        let raw = eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(1240.0, 800.0),
            )),
            time: Some(time),
            ..Default::default()
        };
        let mut frame = eframe::Frame::_new_kittest();
        ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, &mut frame))
            .drop_without_applying_deltas();
    }

    fn play_app(mode: TimeMode) -> crate::App {
        let mut app = crate::App::new(loaded(), crate::layout::MapLayout::default(), None);
        app.stage = crate::Stage::Play;
        if mode == TimeMode::RealTime {
            assert!(app.send(Command::SetTimeMode {
                mode: TimeMode::RealTime,
            }));
        }
        app
    }

    #[test]
    fn the_play_frame_passes_the_real_gap_and_asks_to_draw_again() {
        use std::sync::{Arc, Mutex};

        let mut app = play_app(TimeMode::RealTime);
        let ctx = eframe::egui::Context::default();
        let delays = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&delays);
        ctx.set_repaint_observer(move |info| {
            recorded.lock().expect("delay list").push(info.delay);
        });

        show_play(&mut app, &ctx, 0.0);
        assert_eq!((app.world.hour, app.world.minute), (0, 0));
        assert!(is_running(&app.world));
        let first = delays.lock().expect("delay list").clone();
        assert!(
            first.contains(&until_next_minute(&app.world, app.real_carry_ms)),
            "a real-time frame should ask to draw again, saw {first:?}"
        );

        delays.lock().expect("delay list").clear();
        // Ninety seconds of wall time, and no click. `stable_dt` stays near
        // 1/60 here, because the previous frame did not ask to repaint
        // immediately. The minute moves only if the frame passes `unstable_dt`.
        show_play(&mut app, &ctx, 90.0);
        assert_eq!((app.world.hour, app.world.minute), (0, 1),);
        assert!(
            crate::clock_text(&app.world).contains("00:01"),
            "the heading reads {}",
            crate::clock_text(&app.world)
        );
        let second = delays.lock().expect("delay list").clone();
        assert!(
            second.contains(&until_next_minute(&app.world, app.real_carry_ms)),
            "the frame should wake for the leftover seconds, saw {second:?}"
        );
    }

    #[test]
    fn the_play_frame_ignores_elapsed_time_when_turn_based() {
        let mut app = play_app(TimeMode::TurnBased);
        let ctx = eframe::egui::Context::default();
        show_play(&mut app, &ctx, 0.0);
        show_play(&mut app, &ctx, 90.0);
        assert_eq!((app.world.hour, app.world.minute), (0, 0));
        assert_eq!(app.real_carry_ms, 0);
        assert!(crate::clock_text(&app.world).contains("00:00"));
        assert!(crate::clock_text(&app.world).contains("turn-based"));
    }

    #[test]
    fn the_play_frame_runs_faster_when_the_time_scale_is_higher() {
        let mut app = play_app(TimeMode::RealTime);
        assert!(app.send(Command::SetTimeScale { scale: 60 }));
        let ctx = eframe::egui::Context::default();
        show_play(&mut app, &ctx, 0.0);
        show_play(&mut app, &ctx, 2.0);
        assert_eq!(app.world.hour, 0);
        assert!(
            (1..=2).contains(&app.world.minute),
            "two real seconds at 60× should be one or two game minutes, saw {}",
            app.world.minute
        );
        assert!(crate::clock_text(&app.world).contains("60×"));
    }

    #[test]
    fn changing_the_time_scale_drops_the_leftover_real_time() {
        let mut app = play_app(TimeMode::RealTime);
        app.real_carry_ms = 30_000;
        assert!(app.send(Command::SetTimeScale { scale: 10 }));
        assert_eq!(app.world.time_scale, 10);
        assert_eq!(app.real_carry_ms, 0);

        app.real_carry_ms = 30_000;
        assert!(!app.send(Command::SetTimeScale { scale: 0 }));
        assert_eq!(app.world.time_scale, 10);
        assert_eq!(app.real_carry_ms, 30_000);
    }

    #[test]
    fn the_window_records_its_commands_and_frames_for_replay() {
        let mut app = play_app(TimeMode::RealTime);
        let ctx = eframe::egui::Context::default();
        show_play(&mut app, &ctx, 0.0);
        assert!(app.send(Command::MoveTo { cell: (8, 7) }));
        show_play(&mut app, &ctx, 150.0);
        assert!(app.send(Command::Wait { hours: 2 }));
        assert!(
            !app.send(Command::Wait { hours: 0 }),
            "refused, not recorded"
        );
        assert_eq!(app.replay.entries.len(), 4);
        assert_eq!(app.replay.replay().unwrap(), app.world);
    }
}
