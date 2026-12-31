//! Things the player walks up to and uses with the talk key: a bush to pick,
//! a bedroll to lie down in, the bag of supplies the camp is packed into
//! (Casimir, 27 Dec 2026: camp and travel happen in the world, not on
//! buttons).
//!
//! - **Offering.** Any system in [`ReachSet::Offer`] pushes what it has near
//!   the party onto [`WithinReach`], which is emptied each frame: where it
//!   is, the words of the prompt and what comes of using it. This file keeps
//!   the one worth naming, shows `E: ...` at the foot of the view, and does it
//!   on [`TALK_KEY`] or on a click or tap on the thing.
//! - **One key.** [`TALK_KEY`] talks to people too
//!   ([`super::townsfolk`]). What is ahead goes before what is behind, then
//!   the nearer; and a person counts as [`PEOPLE_FIRST`] cells nearer than
//!   they are, so a thing is named beside someone only when the player has
//!   clearly walked up to it. Someone standing right at a thing means that
//!   thing, whoever is by it: a bedroll lies beside the seats of a fire.
//! - **Reach.** A thing is used from [`REACH`] cells away or nearer.
//!
//! Nothing is offered on the strategy map, in a fight or a talk, or while a
//! page is open.

use bevy::prelude::*;
use varif_core::{Command, WorldCell};

use super::ground::{GroundOrigin, ViewFocus};
use super::look::LookGate;
use super::params::GroundView;
use super::rig::{feet_height, feet_position};
use super::talk::Looking;
use super::townsfolk::{hits, prompt_at_the_foot, way, Tapped, TALK_KEY};
use crate::game::auto_walk::AutoWalk;
use crate::game::level::LevelAction;
use crate::game::playback::PlaybackQueue;
use crate::game::travel::HudAction;
use crate::game::{GameCommand, GameSet, GameWorld};

/// How far from the party's feet the middle of a thing may be and be used, in
/// cells. PLACEHOLDER.
pub const REACH: f32 = 1.6;

/// How much nearer than they are people count, in cells. PLACEHOLDER.
pub const PEOPLE_FIRST: f32 = 1.0;

/// How near the party is right at a thing, in cells: on it, or against its
/// edge where it can't be walked over. Which way they look says nothing then.
/// PLACEHOLDER.
pub const RIGHT_AT: f32 = 0.75;

/// What using a thing does.
#[derive(Clone, Debug, PartialEq)]
pub enum Use {
    Command(Command),
    Hud(HudAction),
    Level(LevelAction),
}

/// A thing near the party that can be used.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    /// The middle of its foot: a cell, and how far from the cell's middle, in
    /// cells.
    pub cell: WorldCell,
    pub offset: Vec2,
    /// The upright cylinder a click or tap must hit, in metres.
    pub radius: f32,
    pub height: f32,
    /// What the prompt says after `E: `, such as "pack up the camp".
    pub words: String,
    pub does: Use,
}

/// The things offered this frame. Fill it in [`ReachSet::Offer`]; what is out
/// of [`REACH`] is left out here.
#[derive(Resource, Clone, Debug, Default)]
pub struct WithinReach(pub Vec<Thing>);

/// The order of the systems here, all in [`GameSet::Input`].
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReachSet {
    /// Systems that push onto [`WithinReach`].
    Offer,
    /// Systems that push only where nothing in reach was offered
    /// ([`is_in_reach`]).
    Otherwise,
    /// The thing worth naming is picked.
    Pick,
    /// The talk prompt gives way to it or not.
    Talk,
    /// It is named and used.
    Use,
}

/// How something stands to be named: ahead before behind, then the nearer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Claim {
    pub behind: bool,
    pub cells: f32,
}

impl Claim {
    /// The claim of something `way` cells from a party looking along `yaw`,
    /// in degrees from north.
    pub fn of(way: Vec2, yaw: f32) -> Claim {
        let ahead = Vec2::new(yaw.to_radians().sin(), -yaw.to_radians().cos());
        Claim {
            behind: way.dot(ahead) < 0.0,
            cells: way.length(),
        }
    }

    /// [`Claim::of`] a thing: one the party is right at is never behind it.
    fn of_thing(way: Vec2, yaw: f32) -> Claim {
        let claim = Claim::of(way, yaw);
        Claim {
            behind: claim.behind && claim.cells > RIGHT_AT,
            ..claim
        }
    }

    pub fn order(&self, other: &Claim) -> std::cmp::Ordering {
        let behind = self.behind.cmp(&other.behind);
        behind.then(self.cells.total_cmp(&other.cells))
    }

    /// Whether a thing with this claim is named before `person`.
    pub fn beats(&self, person: &Claim) -> bool {
        if self.cells <= RIGHT_AT {
            return self.cells < person.cells;
        }
        let person = Claim {
            cells: person.cells - PEOPLE_FIRST,
            ..*person
        };
        self.order(&person).is_lt()
    }
}

/// The thing picked this frame, and what the talks made of it.
#[derive(Resource, Clone, Debug, Default)]
pub(super) struct Picked {
    pub thing: Option<(Claim, Thing)>,
    /// A person is named in its place.
    pub person: bool,
    /// Someone was talked to this frame, by the key or a tap on them.
    pub talked: bool,
    /// The thing in reach under this frame's taps.
    tapped: Option<Thing>,
}

/// The line at the foot of the view that says what [`TALK_KEY`] uses.
#[derive(Component)]
pub struct ReachPrompt;

/// Adds the prompt, the key and the taps to the 3D view.
pub(crate) fn build_reach(app: &mut App) {
    app.init_resource::<WithinReach>()
        .init_resource::<Picked>()
        .configure_sets(
            Update,
            (
                ReachSet::Offer,
                ReachSet::Otherwise,
                ReachSet::Pick,
                ReachSet::Talk,
                ReachSet::Use,
            )
                .chain()
                .in_set(GameSet::Input)
                .after(crate::input::read_pointer)
                // A click on a thing is read before it starts mouse look.
                .before(super::look::switch_pointer_mode),
        )
        .add_systems(Startup, |mut commands: Commands| {
            prompt_at_the_foot(&mut commands, "Reach prompt", ReachPrompt);
        })
        .add_systems(
            Update,
            (
                pick_a_thing.in_set(ReachSet::Pick),
                use_the_thing
                    .in_set(ReachSet::Use)
                    .run_if(resource_exists::<Messages<GameCommand>>)
                    .run_if(resource_exists::<Messages<HudAction>>)
                    .run_if(resource_exists::<Messages<LevelAction>>),
            ),
        );
}

/// Whether the party at `focus` is near enough to use `thing`.
pub fn is_in_reach(thing: &Thing, focus: &ViewFocus) -> bool {
    way(focus.cell, focus.offset, thing.cell, thing.offset).length() <= REACH
}

/// The things of `offered` in reach of `focus`, each with its way there in
/// cells.
fn in_reach(offered: Vec<Thing>, focus: &ViewFocus) -> Vec<(Vec2, Thing)> {
    let near = offered
        .into_iter()
        .filter(|thing| is_in_reach(thing, focus));
    near.map(|thing| {
        let way = way(focus.cell, focus.offset, thing.cell, thing.offset);
        (way, thing)
    })
    .collect()
}

/// What can keep the prompts away.
type GoingsOn<'w> = (
    Option<Res<'w, GameWorld>>,
    Option<Res<'w, PlaybackQueue>>,
    Option<Res<'w, AutoWalk>>,
);

/// Picks the thing in reach with the best claim, and what a tap fell on, and
/// empties [`WithinReach`] for the next frame.
fn pick_a_thing(
    gate: LookGate,
    (game, queue, auto): GoingsOn,
    looking: Looking,
    ground: GroundView,
    mut tapped: Tapped,
    mut offered: ResMut<WithinReach>,
    mut picked: ResMut<Picked>,
) {
    let (rig, fov) = looking.look();
    let rays = tapped.rays(fov);
    let offered = std::mem::take(&mut offered.0);
    *picked = Picked::default();
    let busy = queue.is_some_and(|queue| queue.0.busy());
    // Prompts would only flash by.
    let passing = auto.is_some_and(|auto| auto.is_moving());
    let free = !passing && game.is_some() && gate.may_reach() && !busy && !looking.gaze().is_open();
    let (Some(focus), true) = (ground.focus.as_deref(), free) else {
        return;
    };
    let near = in_reach(offered, focus);
    if let (Some(origin), Some(stream), false) = (
        ground.origin.as_deref(),
        ground.stream.as_deref(),
        rays.is_empty(),
    ) {
        let origin: GroundOrigin = *origin;
        let hit = |ray: Ray3d, thing: &Thing| {
            let foot = ViewFocus {
                cell: thing.cell,
                offset: thing.offset,
                walk: None,
            };
            let feet = feet_position(&foot, feet_height(stream, &foot)?, origin);
            hits(ray, feet, thing.radius, thing.height)
        };
        picked.tapped = rays
            .iter()
            .flat_map(|&ray| {
                near.iter()
                    .filter_map(move |(_, t)| Some((hit(ray, t)?, t)))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, thing)| thing.clone());
    }
    picked.thing = near
        .into_iter()
        .map(|(way, thing)| (Claim::of_thing(way, rig.yaw), thing))
        .min_by(|a, b| a.0.order(&b.0));
}

/// Names the thing picked, unless a person was, and uses it on [`TALK_KEY`]
/// or a tap on it.
fn use_the_thing(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut picked: ResMut<Picked>,
    mut prompts: Query<(&mut Text, &mut Node), With<ReachPrompt>>,
    mut commands: MessageWriter<GameCommand>,
    mut hud: MessageWriter<HudAction>,
    mut level: MessageWriter<LevelAction>,
) {
    let Picked {
        thing,
        person,
        talked,
        tapped,
    } = std::mem::take(&mut *picked);
    let named = thing.map(|(_, thing)| thing).filter(|_| !person);
    let key = keys.is_some_and(|keys| keys.just_pressed(TALK_KEY));
    let used = tapped
        .or_else(|| named.clone().filter(|_| key))
        .filter(|_| !talked);
    let named = if used.is_some() { None } else { named };
    match used.map(|thing| thing.does) {
        Some(Use::Command(command)) => {
            commands.write(GameCommand(command));
        }
        Some(Use::Hud(action)) => {
            hud.write(action);
        }
        Some(Use::Level(action)) => {
            level.write(action);
        }
        None => {}
    }
    for (mut text, mut node) in &mut prompts {
        let display = match named {
            Some(_) => Display::Flex,
            None => Display::None,
        };
        if node.display != display {
            node.display = display;
        }
        if let Some(thing) = &named {
            let line = format!("E: {}", thing.words);
            if text.0 != line {
                text.0 = line;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thing(x: i32, y: i32) -> Thing {
        Thing {
            cell: WorldCell::new(x, y),
            offset: Vec2::ZERO,
            radius: 0.5,
            height: 1.0,
            words: String::new(),
            does: Use::Hud(HudAction::Rest),
        }
    }

    #[test]
    fn only_what_is_near_can_be_used() {
        let focus = ViewFocus {
            cell: WorldCell::new(10, 10),
            offset: Vec2::new(0.4, 0.0),
            walk: None,
        };
        let near = in_reach(vec![thing(12, 10), thing(8, 10), thing(10, 11)], &focus);
        let cells: Vec<_> = near.iter().map(|(_, thing)| thing.cell).collect();
        // Two cells off, but the party leans the way of the first.
        assert_eq!(cells, [WorldCell::new(12, 10), WorldCell::new(10, 11)]);
    }

    #[test]
    fn a_person_is_named_first_unless_the_thing_is_clearly_nearer() {
        let north = |cells: f32| Claim::of(Vec2::new(0.0, -cells), 0.0);
        let behind = |cells: f32| Claim::of(Vec2::new(0.0, cells), 0.0);
        let rows = [
            ("side by side", north(1.0), north(1.0), false),
            ("a little nearer", north(1.0), north(1.9), false),
            ("clearly nearer", north(0.5), north(2.0), true),
            ("the person is behind", north(1.5), behind(0.5), true),
            ("the thing is behind", behind(1.0), north(3.0), false),
            ("standing on it", behind(0.2), north(1.0), true),
            ("against its edge", north(0.7), north(1.0), true),
            ("the person is nearer still", north(0.7), north(0.6), false),
        ];
        for (case, thing, person, wins) in rows {
            assert_eq!(thing.beats(&person), wins, "{case}");
        }
    }
}
