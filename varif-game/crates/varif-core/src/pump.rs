//! The clock pump: the seconds a host's frame hands to the world clock.
//!
//! The core does not read the operating system clock. In real-time mode the
//! host passes elapsed time to [`World::advance_seconds`] in whole game
//! seconds: the frame's real time multiplied by [`World::time_scale`].
//! Counting seconds lets a walk across a town move while a minute runs, so
//! the party stands where the clock has walked it. Turn-based mode, and a
//! paused clock, ignore that call. Camp, sleep, travel, pack-up, and wait
//! keep using [`World::advance`] in minutes, and the scale does not shorten
//! them.
//!
//! Every host uses these functions, so the egui window, the Bevy game and
//! the rules tester run the clock the same way. The game and the egui
//! window also put each frame that moves it into their [`Replay`].

use std::time::Duration;

use crate::command::{game_seconds, real_ms_until_next_minute_from, ClockAdvance};
use crate::replay::Replay;
use crate::world::{TimeMode, World};

/// What one frame does with the seconds since the previous frame.
///
/// `carry_real_ms` is real time not yet a whole game second. The world's
/// time scale turns it into game seconds before
/// [`World::advance_seconds`], which goes through `replay` so the frame is
/// recorded. Zero minutes in the result means no minute ended in the
/// frame; seconds may still have moved. Turn-based mode and a paused clock
/// pass nothing and drop the remainder, so that time does not arrive later
/// when the clock starts.
pub fn apply_elapsed_frame(
    world: &mut World,
    replay: &mut Replay,
    carry_real_ms: &mut u128,
    frame_seconds: f32,
) -> ClockAdvance {
    let seconds = elapsed_game_seconds(world, carry_real_ms, frame_seconds);
    if seconds == 0 {
        return idle();
    }
    replay.advance_seconds(world, seconds)
}

/// The whole game seconds a frame of `frame_seconds` real time is worth,
/// with the part short of a second kept in `carry_real_ms`.
///
/// This is the arithmetic of [`apply_elapsed_frame`] without the advance,
/// for a host that keeps no [`Replay`], such as the rules tester. It
/// returns 0 and drops the carry in turn-based mode and while the clock is
/// paused.
pub fn elapsed_game_seconds(world: &World, carry_real_ms: &mut u128, frame_seconds: f32) -> u32 {
    if !is_running(world) {
        *carry_real_ms = 0;
        return 0;
    }
    if frame_seconds.is_finite() && frame_seconds > 0.0 {
        let added = (frame_seconds * 1000.0).round() as u128;
        *carry_real_ms = carry_real_ms.saturating_add(added);
    }
    let (seconds, rest) = game_seconds(*carry_real_ms, world.time_scale);
    *carry_real_ms = rest;
    seconds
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
/// At 1× that is the real seconds still short of the minute, counting the
/// seconds the clock is already into it. At a higher scale the wait is
/// shorter, down to about one real second at 60×. A late wake still counts:
/// the next frame passes the seconds that actually passed, not this
/// estimate.
pub fn until_next_minute(world: &World, carry_real_ms: u128) -> Duration {
    let ms = real_ms_until_next_minute_from(world.second, carry_real_ms, world.time_scale);
    let secs = (ms as f32 / 1000.0).clamp(0.05, 60.0);
    Duration::try_from_secs_f32(secs).unwrap_or(Duration::from_secs(1))
}
