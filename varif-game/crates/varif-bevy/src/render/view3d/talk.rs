//! Talking in first person (Casimir, 21 Dec 2026): the view stays in first
//! person, turns to whoever is speaking and narrows a little, and eases back
//! when the talk is over.
//!
//! - **The rig is never touched.** [`CameraRig`] keeps the heading, pitch
//!   and mode the player left, and [`super::rig::steer_rig`] leaves it alone
//!   while a talk holds a first-person view. [`TalkFrame`] lays the framing
//!   over it, so once it has eased away the view is exactly the one the talk
//!   began from.
//! - **Easing.** The view glides from wherever it is over [`EASE_SECONDS`]:
//!   when a talk begins, when the speaker walks to another cell, and when the
//!   talk ends. Mouse look works during the way back.
//! - **Where the speaker is** comes from their model ([`super::townsfolk`]),
//!   or from the bubble the party is dropped into when they have none. A companion walks with the party and has no place of their own
//!   there, so for them the view narrows and does not turn.
//! - **Third person is never framed.** Its two-shot is a later step.
//!
//! Everything here only reads the world.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use varif_core::{PersonId, WorldCell};

use super::ground::ViewFocus;
use super::params::{GroundView, ViewHolders};
use super::rig::{feet_height, CameraRig, RigMode, FIRST_PERSON_PITCH};
use super::stargaze::Stargaze;
use super::strategy::HeldMap;
use super::terrain::CELL_METRES;
use super::townsfolk::{Townsperson, Walker};
use crate::game::level::ActiveBubble;
use crate::game::GameWorld;
use crate::settings::Settings;

/// How much narrower the first-person view is while someone speaks, in
/// degrees. PLACEHOLDER.
pub const TALK_NARROWING: f32 = 10.0;

/// How long the view takes to reach the speaker, or to go back, in seconds:
/// as long as the fight camera's. PLACEHOLDER.
pub const EASE_SECONDS: f32 = super::tactical::EASE_SECONDS;

/// A speaker nearer than this across the ground, in metres, is standing on
/// the party, and the view does not turn to them. PLACEHOLDER.
pub const TOO_NEAR: f32 = 0.5;

/// A way of looking, in degrees: heading clockwise from north, pitch
/// downward, and the field of view across the shown canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sight {
    yaw: f32,
    pitch: f32,
    fov: f32,
}

impl Sight {
    /// Where the view goes with `goal`: the speaker, or the rig's own way of
    /// looking in first person at the player's width.
    fn of(goal: Option<Framing>, rig: &CameraRig, first_person_fov: f32) -> Sight {
        let own = (rig.yaw, rig.pitch);
        let (yaw, pitch) = goal.and_then(|framing| framing.toward).unwrap_or(own);
        let narrowing = goal.map_or(0.0, |_| TALK_NARROWING);
        Sight {
            yaw,
            pitch,
            fov: first_person_fov - narrowing,
        }
    }
}

/// What the talk under way wants of the view: the speaker's heading and
/// pitch from the party's eyes, or `None` to keep looking the same way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Framing {
    pub toward: Option<(f32, f32)>,
}

/// The framing laid over the first-person view, and how far it has eased.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct TalkFrame {
    /// What the view is going to: a speaker, or `None` for the rig's own.
    goal: Option<Framing>,
    /// How far from the goal the view set out.
    lag: Sight,
    /// The share of the way left, 1 to 0.
    left: f32,
}

impl TalkFrame {
    /// Goes to `goal` from wherever the view is now, and lets `seconds` pass.
    pub fn follow(
        &mut self,
        goal: Option<Framing>,
        rig: &CameraRig,
        first_person_fov: f32,
        seconds: f32,
    ) {
        if goal != self.goal {
            let now = self.sight(rig, first_person_fov);
            let next = Sight::of(goal, rig, first_person_fov);
            self.goal = goal;
            self.lag = Sight {
                // The short way round.
                yaw: (now.yaw - next.yaw + 180.0).rem_euclid(360.0) - 180.0,
                pitch: now.pitch - next.pitch,
                fov: now.fov - next.fov,
            };
            self.left = 1.0;
        }
        self.left = (self.left - seconds / EASE_SECONDS).max(0.0);
    }

    fn sight(&self, rig: &CameraRig, first_person_fov: f32) -> Sight {
        let to = Sight::of(self.goal, rig, first_person_fov);
        // Slow at both ends; nothing once there, so the view is exact.
        let share = self.left * self.left * (3.0 - 2.0 * self.left);
        Sight {
            yaw: (to.yaw + self.lag.yaw * share).rem_euclid(360.0),
            pitch: to.pitch + self.lag.pitch * share,
            fov: to.fov + self.lag.fov * share,
        }
    }

    /// The rig as the talk has it look, and the field of view across the
    /// shown canvas in degrees, when `first_person_fov` is the player's own.
    pub fn look(&self, rig: &CameraRig, first_person_fov: f32) -> (CameraRig, f32) {
        if rig.mode == RigMode::ThirdPerson {
            return (*rig, rig.fov_degrees(first_person_fov));
        }
        let Sight { yaw, pitch, fov } = self.sight(rig, first_person_fov);
        let framed = CameraRig { yaw, pitch, ..*rig };
        (framed, fov)
    }
}

/// The heading and pitch, in degrees, from the eyes of a party standing at
/// `offset` in `party` to the eyes of someone in the middle of `speaker`,
/// who stands `rise` metres higher. `None` when they stand on the party.
pub fn toward(party: WorldCell, offset: Vec2, speaker: WorldCell, rise: f32) -> Option<(f32, f32)> {
    let cells = Vec2::new((speaker.x - party.x) as f32, (speaker.y - party.y) as f32);
    let way = (cells - offset) * CELL_METRES;
    let distance = way.length();
    if distance < TOO_NEAR {
        return None;
    }
    // x east, y south, so north is -y.
    let yaw = way.x.atan2(-way.y).to_degrees().rem_euclid(360.0);
    let (up, down) = FIRST_PERSON_PITCH;
    let pitch = (-rise).atan2(distance).to_degrees().clamp(up, down);
    Some((yaw, pitch))
}

/// How the 3D view looks now: the rig, the talk over it, the map held up
/// over that ([`HeldMap`]), the look at the stars over them all and the
/// player's settings together.
#[derive(SystemParam)]
pub(crate) struct Looking<'w> {
    rig: Res<'w, CameraRig>,
    talk: Res<'w, TalkFrame>,
    gaze: Res<'w, Stargaze>,
    held: Res<'w, HeldMap>,
    settings: Res<'w, Settings>,
}

impl Looking<'_> {
    /// The rig as the view is drawn, and the field of view across the shown
    /// canvas in degrees.
    pub fn look(&self) -> (CameraRig, f32) {
        self.gaze.over(self.below())
    }

    /// The look at the stars ([`Stargaze`]).
    pub fn gaze(&self) -> &Stargaze {
        &self.gaze
    }

    /// The same without the look at the stars: see [`TalkFrame::look`].
    pub fn below(&self) -> (CameraRig, f32) {
        let own = self.settings.first_person_fov() as f32;
        self.held.over(self.talk.look(&self.rig, own), own)
    }
}

/// Who is speaking, and where people stand.
#[derive(SystemParam)]
pub(crate) struct Speakers<'w, 's> {
    game: Option<Res<'w, GameWorld>>,
    bubble: Option<Res<'w, ActiveBubble>>,
    models: Query<'w, 's, (&'static Townsperson, &'static Walker)>,
}

impl Speakers<'_, '_> {
    /// Where `id` stands: where their model does or is about to, or the
    /// middle of their cell when they have none.
    fn place_of(&self, id: PersonId) -> Option<ViewFocus> {
        let model = self.models.iter().find(|(who, _)| who.0 == id);
        model.map(|(_, walker)| walker.bound_for()).or_else(|| {
            let people = &self.bubble.as_deref()?.0.as_ref()?.people;
            let &(_, cell) = people.iter().find(|(who, _)| *who == id)?;
            Some(ViewFocus {
                cell,
                offset: Vec2::ZERO,
                walk: None,
            })
        })
    }
}

/// Frames whoever is speaking while the view is in first person.
pub(crate) fn frame_talk(
    time: Res<Time>,
    rig: Res<CameraRig>,
    settings: Res<Settings>,
    speakers: Speakers,
    ground: GroundView,
    holders: ViewHolders,
    mut talk: ResMut<TalkFrame>,
) {
    let on_map = holders.strategy.is_some_and(|s| s.active);
    if rig.mode == RigMode::ThirdPerson || on_map {
        talk.set_if_neq(TalkFrame::default());
        return;
    }
    let speaker = speakers.game.as_ref().and_then(|g| g.0.conversation);
    let goal = speaker.map(|id| {
        let height = |at: &ViewFocus| feet_height(ground.stream.as_deref()?, at);
        let toward =
            ground
                .focus
                .as_deref()
                .zip(speakers.place_of(id))
                .and_then(|(focus, there)| {
                    let rise = height(&there)
                        .zip(height(focus))
                        .map_or(0.0, |(a, b)| a - b);
                    toward(focus.cell, focus.offset - there.offset, there.cell, rise)
                });
        Framing { toward }
    });
    let mut next = *talk;
    let own = settings.first_person_fov() as f32;
    next.follow(goal, &rig, own, time.delta_secs());
    talk.set_if_neq(next);
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: f32 = 80.0;

    fn first_person(yaw: f32, pitch: f32) -> CameraRig {
        let mut rig = CameraRig {
            yaw,
            pitch,
            ..default()
        };
        rig.set_mode(RigMode::FirstPerson);
        rig
    }

    fn speaker(yaw: f32, pitch: f32) -> Option<Framing> {
        Some(Framing {
            toward: Some((yaw, pitch)),
        })
    }

    #[test]
    fn a_speaker_is_faced_and_the_view_narrows_by_ten_degrees() {
        let rig = first_person(350.0, 12.0);
        let mut talk = TalkFrame::default();
        let mut last = 350.0 - 360.0;
        for _ in 0..12 {
            talk.follow(speaker(40.0, -3.0), &rig, OWN, EASE_SECONDS / 12.0);
            // The short way round, through north, never back.
            let (look, _) = talk.look(&rig, OWN);
            let yaw = (look.yaw + 180.0).rem_euclid(360.0) - 180.0;
            assert!(yaw > last && yaw < 40.01, "{last} to {yaw}");
            last = yaw;
        }
        talk.follow(speaker(40.0, -3.0), &rig, OWN, 0.01);
        let (look, fov) = talk.look(&rig, OWN);
        assert_eq!((look.yaw, look.pitch, fov), (40.0, -3.0, 70.0));
        assert_eq!(look.mode, RigMode::FirstPerson);
        // Even the narrowest setting narrows.
        assert_eq!(talk.look(&rig, 70.0).1, 60.0);
    }

    #[test]
    fn leaving_a_talk_restores_the_view_exactly() {
        let rig = first_person(123.456, 7.89);
        let mut talk = TalkFrame::default();
        for goal in [speaker(300.0, 5.0), speaker(310.0, 5.0), None] {
            talk.follow(goal, &rig, OWN, EASE_SECONDS / 3.0);
            assert_ne!(talk.look(&rig, OWN), (rig, OWN), "on the way");
            talk.follow(goal, &rig, OWN, EASE_SECONDS);
        }
        assert_eq!(talk.look(&rig, OWN), (rig, OWN));
        // Left half way there, too, and with no jump at the turn.
        talk.follow(speaker(300.0, 5.0), &rig, OWN, EASE_SECONDS / 2.0);
        let before = talk.look(&rig, OWN);
        talk.follow(None, &rig, OWN, 0.0);
        let after = talk.look(&rig, OWN);
        assert!((before.0.yaw - after.0.yaw).abs() < 1e-3);
        assert!((before.1 - after.1).abs() < 1e-3);
        talk.follow(None, &rig, OWN, EASE_SECONDS);
        assert_eq!(talk.look(&rig, OWN), (rig, OWN));
    }

    #[test]
    fn a_companion_is_framed_without_turning() {
        let rig = first_person(200.0, 30.0);
        let mut talk = TalkFrame::default();
        talk.follow(Some(Framing::default()), &rig, OWN, EASE_SECONDS * 2.0);
        assert_eq!(talk.look(&rig, OWN), (rig, OWN - TALK_NARROWING));
    }

    #[test]
    fn third_person_is_60_degrees_whatever_the_setting() {
        let rig = CameraRig::default();
        for own in [70.0, 90.0] {
            assert_eq!(TalkFrame::default().look(&rig, own), (rig, 60.0));
        }
    }

    #[test]
    fn the_speaker_s_heading_and_pitch_are_measured_from_the_eyes() {
        let party = WorldCell::new(100, 200);
        let at = |x, y, offset, rise| toward(party, offset, WorldCell::new(x, y), rise);
        let near = |found: Option<(f32, f32)>, wanted: (f32, f32)| {
            let (yaw, pitch) = found.expect("someone to look at");
            assert!(
                (yaw - wanted.0).abs() < 1e-3 && (pitch - wanted.1).abs() < 1e-3,
                "{yaw}, {pitch} for {wanted:?}"
            );
        };
        // x east, y south.
        near(at(100, 198, Vec2::ZERO, 0.0), (0.0, 0.0));
        near(at(102, 200, Vec2::ZERO, 0.0), (90.0, 0.0));
        near(at(100, 201, Vec2::ZERO, 0.0), (180.0, 0.0));
        near(at(98, 200, Vec2::ZERO, 0.0), (270.0, 0.0));
        // From the party's own place in its cell.
        near(at(101, 200, Vec2::new(0.0, 0.5), 0.0), (63.435, 0.0));
        // Someone above is looked up to, someone below down to.
        near(at(100, 199, Vec2::ZERO, CELL_METRES), (0.0, -45.0));
        near(at(100, 199, Vec2::ZERO, -CELL_METRES), (0.0, 45.0));
        // Never past where first person can look.
        near(at(100, 199, Vec2::ZERO, 900.0), (0.0, FIRST_PERSON_PITCH.0));
        assert_eq!(at(100, 200, Vec2::ZERO, 0.0), None);
        assert_eq!(at(100, 200, Vec2::new(0.1, 0.1), 0.0), None);
    }
}
