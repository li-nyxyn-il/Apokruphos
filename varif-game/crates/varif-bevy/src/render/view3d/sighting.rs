//! Marking a place by sight (Casimir, 29 Dec 2026): in the world, the player
//! asks to mark a place (X, or the button) and clicks a point in the
//! distance, such as a mountain, and it is on their map, picked and ready to
//! travel to.
//!
//! The mouse has its cursor while the player looks for the point
//! ([`Sighting`]); right-drag still turns the view. The click is followed out
//! along its line of sight to the first ground it meets, as the ground is
//! drawn: the near chunks where they are built, the coarse levels past them
//! with the planet's curve ([`super::far`]). A click on the sky marks nothing,
//! and one on a place that is on the map already picks that place.

use bevy::prelude::*;
use varif_core::{PlaceId, WorldCell};

use super::far::{level_reach, FarTerrain};
use super::ground::GroundOrigin;
use super::look::switch_pointer_mode;
use super::params::GroundView;
use super::rig::ground_height;
use super::strategy::{point_name, world_cell_to_map, StrategySpots};
use super::talk::Looking;
use super::terrain::CELL_METRES;
use super::time_lapse::drawn_height;
use super::townsfolk::{prompt_at_the_foot, Tapped};
use crate::game::marks::{keep, Pin, SelectedPin};
use crate::game::travel::{HudNote, MapOpen, SelectedPlace, Sighting};
use crate::game::{GameCommand, GameSet, GameWorld};
use crate::settings::Settings;

/// How near a click must come to a place that is on the map already to mean
/// that place, in map pixels. PLACEHOLDER.
pub const SAME_PLACE: f32 = 0.6;

/// What the prompt and the notes say. PLACEHOLDER words.
pub const SIGHT_PROMPT: &str =
    "Click the place to mark. Right-drag to look round. Esc to leave it.";
pub const NOTHING_THERE: &str = "There is nothing there to mark.";

/// How long the steps along the line of sight are, as a share of how far they
/// are, and the shortest, in metres.
const STEP_SHARE: f32 = 0.004;
const SHORTEST_STEP: f32 = 0.5;

/// The line at the foot of the view while the player looks for a point.
#[derive(Component)]
pub struct SightPrompt;

/// Adds marking by sight to the 3D view.
pub(crate) fn build_sighting(app: &mut App) {
    app.init_resource::<Sighting>()
        .add_systems(Startup, |mut commands: Commands| {
            prompt_at_the_foot(&mut commands, "Sight prompt", SightPrompt);
        })
        .add_systems(
            Update,
            (
                mark_what_is_seen
                    .run_if(resource_exists::<Messages<GameCommand>>)
                    .run_if(resource_exists::<GameWorld>),
                show_the_prompt,
            )
                .chain()
                .in_set(GameSet::Input)
                .after(crate::input::read_pointer)
                .before(switch_pointer_mode),
        );
}

/// How far along `ray` it first goes under the ground, in metres, looking no
/// further than `furthest`. `ground_at` is the ground's height at a point.
pub fn first_ground(ray: Ray3d, furthest: f32, ground_at: impl Fn(Vec3) -> f32) -> Option<f32> {
    let under = |t: f32| {
        let at = ray.get_point(t);
        at.y <= ground_at(at)
    };
    let mut clear = None;
    let mut t = 0.0;
    while t < furthest {
        if let (true, Some(mut clear)) = (under(t), clear) {
            // Between the last step and this one.
            for _ in 0..16 {
                let middle = (clear + t) / 2.0;
                if under(middle) {
                    t = middle;
                } else {
                    clear = middle;
                }
            }
            return Some(t);
        }
        // A camera hard by a wall or a bank may begin inside it.
        if !under(t) {
            clear = Some(t);
        }
        t += SHORTEST_STEP.max(t * STEP_SHARE);
    }
    None
}

/// The cell at a point measured from `origin`.
fn cell_of(at: Vec3, origin: GroundOrigin) -> WorldCell {
    let corner = origin.0.origin();
    WorldCell::new(
        corner.x.saturating_add((at.x / CELL_METRES).floor() as i32),
        corner.y.saturating_add((at.z / CELL_METRES).floor() as i32),
    )
}

/// The place on the map already that a point of it means, if any.
fn place_at(spots: &StrategySpots, at: Vec2) -> Option<PlaceId> {
    let far = spots.0.iter().map(|spot| spot.distance(at)).enumerate();
    far.filter(|(_, far)| *far <= SAME_PLACE)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| PlaceId(index as u32))
}

/// Marks the ground under a click.
#[allow(clippy::too_many_arguments)]
fn mark_what_is_seen(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    game: Res<GameWorld>,
    (looking, settings, view): (Looking, Res<Settings>, GroundView),
    (far, spots): (Option<Res<FarTerrain>>, Option<Res<StrategySpots>>),
    mut tapped: Tapped,
    mut sighting: ResMut<Sighting>,
    (mut pin, mut selected): (ResMut<SelectedPin>, ResMut<SelectedPlace>),
    mut note: Option<ResMut<HudNote>>,
    map_open: Option<Res<MapOpen>>,
    mut commands: MessageWriter<GameCommand>,
) {
    let rays = tapped.rays(looking.look().1);
    if !sighting.0 {
        return;
    }
    let left = keys.is_some_and(|keys| keys.just_pressed(KeyCode::Escape));
    let taken = game.0.conversation.is_some() || game.0.fight.is_some();
    if left || taken || map_open.is_some_and(|open| open.0) {
        sighting.0 = false;
        return;
    }
    let (Some(ground), Some(origin), Some(far), Some(&ray)) =
        (&view.ground, &view.origin, far, rays.first())
    else {
        return;
    };
    let ground_at = |at: Vec3| {
        let near = view.stream.as_deref();
        near.and_then(|stream| ground_height(stream, **origin, at))
            .unwrap_or_else(|| drawn_height(&ground.gen, &far, cell_of(at, **origin)))
    };
    let furthest = level_reach(settings.graphics().far_levels);
    sighting.0 = false;
    let Some(distance) = first_ground(ray, furthest, ground_at) else {
        if let Some(note) = note.as_mut() {
            note.0 = Some(NOTHING_THERE.to_string());
        }
        return;
    };
    let cell = cell_of(ray.get_point(distance), **origin);
    let none = StrategySpots(Vec::new());
    let spots = spots.as_deref().unwrap_or(&none);
    if let Some(place) = place_at(spots, world_cell_to_map(cell)) {
        selected.set_if_neq(SelectedPlace(Some(place)));
        pin.set_if_neq(SelectedPin(None));
        return;
    }
    let name = point_name(&game.0, spots, Some(&ground.gen), cell);
    let (command, mark): (_, Pin) = keep(&game.0, cell, name);
    commands.write(GameCommand(command));
    selected.set_if_neq(SelectedPlace(None));
    pin.0 = Some(mark);
}

/// Shows the prompt while the player looks for a point.
fn show_the_prompt(
    sighting: Res<Sighting>,
    mut prompts: Query<(&mut Text, &mut Node), With<SightPrompt>>,
) {
    for (mut text, mut node) in &mut prompts {
        let display = if sighting.0 {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
            text.0 = SIGHT_PROMPT.to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_sight_ends_on_the_first_ground_it_meets() {
        // A ridge 50 m high from 1000 m north, over a flat plain.
        let ridge = |at: Vec3| if at.z < -1_000.0 { 50.0 } else { 0.0 };
        let eye = Vec3::new(0.0, 2.0, 0.0);
        let to = |target: Vec3| Ray3d::new(eye, Dir3::new(target - eye).unwrap());
        let hit = |target| {
            let ray = to(target);
            first_ground(ray, 10_000.0, ridge).map(|t| ray.get_point(t))
        };
        let at = hit(Vec3::new(0.0, 30.0, -1_000.0)).unwrap();
        assert!((at.z + 1_000.0).abs() < 1.0, "{at}");
        let at = hit(Vec3::new(20.0, 0.0, -300.0)).unwrap();
        assert!(at.distance(Vec3::new(20.0, 0.0, -300.0)) < 1.0, "{at}");
        assert_eq!(hit(Vec3::new(0.0, 60.0, -1_000.0)), None, "over it, sky");
    }
}
