//! The clock pump: the seconds a host's frame hands to the world clock.
//!
//! The core does not read the operating system clock. In real-time mode the
//! host passes elapsed minutes to [`World::advance`]. Those minutes are the
//! frame's real time multiplied by [`World::time_scale`]. Turn-based mode,
//! and a paused clock, ignore that call. Camp, sleep, travel, pack-up, and
//! wait keep using the same function with a different [`AdvanceKind`], and
//! the scale does not shorten them.
//!
//! Every host uses these functions, so the egui window and the Bevy game run
//! the clock the same way, and each frame that moves it goes into the
//! host's [`Replay`].

use std::time::Duration;

use crate::command::{game_minutes, real_ms_until_next_game_minute, AdvanceKind, ClockAdvance};
use crate::replay::Replay;
use crate::world::{TimeMode, World};

/// What one frame does with the seconds since the previous frame.
///
/// `carry_real_ms` is real time not yet a whole game minute. The world's
/// time scale turns it into game minutes before [`World::advance`], which
/// goes through `replay` so the frame is recorded. Zero minutes means the
/// frame did not move the clock. Turn-based mode and a paused clock pass
/// nothing and drop the remainder, so that time does not arrive later when
/// the clock starts.
pub fn apply_elapsed_frame(
    world: &mut World,
    replay: &mut Replay,
    carry_real_ms: &mut u128,
    frame_seconds: f32,
) -> ClockAdvance {
    if !is_running(world) {
        *carry_real_ms = 0;
        return idle();
    }
    if frame_seconds.is_finite() && frame_seconds > 0.0 {
        let added = (frame_seconds * 1000.0).round() as u128;
        *carry_real_ms = carry_real_ms.saturating_add(added);
    }
    let (minutes, rest) = game_minutes(*carry_real_ms, world.time_scale);
    *carry_real_ms = rest;
    if minutes == 0 {
        return idle();
    }
    replay.advance(world, minutes, AdvanceKind::Elapsed)
}

fn idle() -> ClockAdvance {
    ClockAdvance {
        minutes: 0,
        events: Vec::new(),
        stopped: false,
    }
}

/// Real time is running: passive minutes move the clock.
pub fn is_running(world: &World) -> bool {
    world.time_mode == TimeMode::RealTime && !world.clock_paused
}

/// How long to wait before drawing again, so the next game minute can show.
///
/// At 1× that is the real seconds still short of a minute. At a higher
/// scale the wait is shorter, down to about one real second at 60×. A late
/// wake still counts. The next frame passes the seconds that actually
/// passed, not this estimate.
pub fn until_next_minute(carry_real_ms: u128, scale: u32) -> Duration {
    let ms = real_ms_until_next_game_minute(carry_real_ms, scale);
    let secs = (ms as f32 / 1000.0).clamp(0.05, 60.0);
    Duration::try_from_secs_f32(secs).unwrap_or(Duration::from_secs(1))
}
