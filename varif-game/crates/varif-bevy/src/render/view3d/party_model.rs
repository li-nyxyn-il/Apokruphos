//! A stand-in for the party in the 3D view, as Casimir asked (18 Dec): a
//! capsule standing on the party's feet, so the third-person camera has
//! someone to look past.
//!
//! - **Shape.** A capsule [`BODY_HEIGHT`] tall in "Cloak Bright", the
//!   colour the party's fighters stand in ([`super::tactical`]), with a
//!   small block of "Skin Light" at head height on its front so its facing
//!   reads. Both carry [`SURFACE_ID_PARTY`], so the outline pass draws one
//!   silhouette round the pair.
//! - **Place.** It stands where the camera's orbit is centred: the focus
//!   cell and the party's place inside it, on the blended ground height
//!   ([`super::rig::feet_height`]).
//! - **Facing.** It faces the way the player walks it
//!   ([`FreeWalk::way`]), or, moved some other way, the way it last moved,
//!   and keeps that heading when it stops. Jumps of more than [`TURN_REACH`] cells (a new
//!   world, a road switched to) do not turn it.
//! - **Hidden** in first person, looking up at the stars, on the strategy map, and while the fight
//!   camera has the view, where the fighters' capsules take over.
//!
//! PLACEHOLDER: the CC0 humanoid (step 49) replaces it. Everything here
//! only reads the world.

use bevy::prelude::*;
use varif_core::{Material, WorldCell, HORSE};

use super::company::Travellers;
use super::mounts::{saddle_of, Mounts, SADDLE};
use super::params::{GroundView, ViewHolders};
use super::rig::{feet_height, feet_position, CameraRig, RigMode};
use super::surface::SurfaceObjectId;
use super::tactical::painted_as;
use super::talk::Looking;
use crate::game::level::FreeWalk;

/// The capsule's radius and full height, in metres. PLACEHOLDER until the
/// humanoid (step 49); the same as a fighter's capsule.
pub const BODY_RADIUS: f32 = super::tactical::CAPSULE_RADIUS;
pub const BODY_HEIGHT: f32 = super::tactical::CAPSULE_HEIGHT;

/// The facing block's size (across, high, deep) and the height of its
/// middle above the feet, in metres. PLACEHOLDER.
pub const FACE_SIZE: Vec3 = Vec3::new(0.3, 0.18, 0.16);
pub const FACE_HEIGHT: f32 = 1.5;

/// The party's silhouette ID in the ID target, under the strategy party
/// token's 511 (spec §3.4).
pub const SURFACE_ID_PARTY: u16 = 510;

/// Moves shorter than this, in cells, do not turn the party: standing
/// still, or rounding noise.
pub const TURN_SLACK: f32 = 0.01;

/// Moves longer than this, in cells, in one frame are jumps, not walking,
/// and do not turn the party.
pub const TURN_REACH: f32 = 2.0;

/// Marks the party's stand-in: the parent of its body and facing block.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartyModel;

/// The horse under it, seen when the party rides.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartyHorse;

/// Where the party was last frame and which way it faces.
#[derive(Default)]
pub(crate) struct Facing {
    last: Option<(WorldCell, Vec2)>,
    /// Clockwise from north, in radians.
    heading: f32,
    /// Whether the player was walking it last frame.
    walking: bool,
    height: Option<f32>,
}

impl Facing {
    /// Turns to `way`, the way the player walks the party, if it does, or
    /// else to the way it got `here`. The frame after a walk ends only
    /// settles the party in its cell, so it does not turn it.
    fn turn(&mut self, way: Option<Vec2>, here: (WorldCell, Vec2)) {
        let moved = self.last.filter(|_| !self.walking);
        let heading = match way {
            Some(way) => Some(heading_of(way)),
            None => moved.and_then(|last| walked_heading(last, here)),
        };
        self.heading = heading.unwrap_or(self.heading);
        self.walking = way.is_some();
        self.last = Some(here);
    }
}

/// The heading of `way` (x east, y south), clockwise from north in radians.
fn heading_of(way: Vec2) -> f32 {
    // North is -y, so the heading is atan2(east, north).
    way.x.atan2(-way.y)
}

/// The heading, clockwise from north in radians, of a move from
/// `(from_cell, from_offset)` to `(to_cell, to_offset)`, or `None` when it
/// is too short or too long to count as walking.
pub fn walked_heading(from: (WorldCell, Vec2), to: (WorldCell, Vec2)) -> Option<f32> {
    let cells = Vec2::new((to.0.x - from.0.x) as f32, (to.0.y - from.0.y) as f32);
    let step = cells + to.1 - from.1;
    let length = step.length();
    if !(TURN_SLACK..=TURN_REACH).contains(&length) {
        return None;
    }
    Some(heading_of(step))
}

/// The rotation that faces a model built looking north (−Z) along
/// `heading`, clockwise from north.
pub fn facing_rotation(heading: f32) -> Quat {
    Quat::from_rotation_y(-heading)
}

/// Whether the party's stand-in shows.
pub fn shown(rig: &CameraRig, strategy: bool, fighting: bool) -> bool {
    rig.mode == RigMode::ThirdPerson && !strategy && !fighting
}

/// Spawns the party's stand-in once the ground is ready, and keeps it on
/// the party's feet, facing the way it walks.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn place_party_model(
    mut commands: Commands,
    view: GroundView,
    holders: ViewHolders,
    // How the camera sees the party, and how the player moves it.
    (looking, walk, lapse, company, game): (
        Looking,
        Option<Res<FreeWalk>>,
        Option<Res<super::time_lapse::TimeLapse>>,
        Res<Travellers>,
        Option<Res<crate::game::GameWorld>>,
    ),
    mut meshes: ResMut<Assets<Mesh>>,
    mut models: Query<(&mut Transform, &mut Visibility), With<PartyModel>>,
    mut horses: Query<
        (&mut Visibility, &mut Transform, &mut Mesh3d),
        (With<PartyHorse>, Without<PartyModel>),
    >,
    (mut facing, mut mounts): (Local<Facing>, Local<Mounts>),
) {
    let GroundView {
        ground,
        material,
        origin,
        stream,
        focus,
    } = view;
    let ViewHolders {
        strategy, tactical, ..
    } = holders;
    let (Some(ground), Some(material)) = (ground, material) else {
        return;
    };
    if models.is_empty() {
        let palette = &ground.palette;
        let body = Capsule3d::new(BODY_RADIUS, BODY_HEIGHT - 2.0 * BODY_RADIUS).mesh();
        let body = meshes.add(painted_as(
            body.build(),
            palette,
            palette.swatch("Cloak Bright"),
            Material::Cloth,
        ));
        let face = Cuboid::from_size(FACE_SIZE).mesh();
        let face = meshes.add(painted_as(
            face.build(),
            palette,
            palette.swatch("Skin Light"),
            Material::Skin,
        ));
        let horse = mounts.mesh(HORSE, palette, &mut meshes);
        commands
            .spawn((
                Transform::default(),
                Visibility::Hidden,
                PartyModel,
                Name::new("Party stand-in"),
            ))
            .with_children(|parent| {
                parent.spawn((
                    Mesh3d(body),
                    MeshMaterial3d(material.0.clone()),
                    Transform::from_translation(Vec3::Y * BODY_HEIGHT / 2.0),
                    SurfaceObjectId(SURFACE_ID_PARTY),
                ));
                parent.spawn((
                    Mesh3d(face),
                    MeshMaterial3d(material.0.clone()),
                    // On the front (−Z, north before turning), half sunk in.
                    Transform::from_translation(Vec3::new(
                        0.0,
                        FACE_HEIGHT,
                        -(BODY_RADIUS + FACE_SIZE.z / 2.0 - 0.06),
                    )),
                    SurfaceObjectId(SURFACE_ID_PARTY),
                ));
                parent.spawn((
                    Mesh3d(horse),
                    MeshMaterial3d(material.0.clone()),
                    Transform::from_translation(Vec3::NEG_Y * SADDLE),
                    Visibility::Hidden,
                    SurfaceObjectId(SURFACE_ID_PARTY),
                    PartyHorse,
                ));
            });
        return;
    }
    let kind = company.mount.unwrap_or(HORSE);
    let fighting = tactical.is_some_and(|view| view.engaged())
        || game.is_some_and(|game| game.0.fights_live());
    // On the way the party is somewhere below, too small to see.
    let on_map = strategy.is_some_and(|s| s.active) || lapse.is_some_and(|lapse| lapse.is_moving());
    let wanted = match (focus, origin) {
        (Some(focus), Some(origin)) if shown(&looking.look().0, on_map, fighting) => {
            let way = walk.as_deref().and_then(|walk| walk.way);
            facing.turn(way, (focus.cell, focus.offset));
            let height = stream
                .as_deref()
                .and_then(|stream| feet_height(stream, &focus))
                .or(facing.height);
            facing.height = height;
            let raised = if company.player_rides {
                saddle_of(kind)
            } else {
                0.0
            };
            let feet = feet_position(&focus, height.unwrap_or(0.0) + raised, *origin);
            Some(Transform::from_translation(feet).with_rotation(facing_rotation(facing.heading)))
        }
        _ => None,
    };
    for (mut visibility, mut under, mut shape) in &mut horses {
        let mesh = mounts.mesh(kind, &ground.palette, &mut meshes);
        if shape.0 != mesh {
            shape.0 = mesh;
            under.translation = Vec3::NEG_Y * saddle_of(kind);
        }
        visibility.set_if_neq(if company.player_rides {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
    for (mut transform, mut visibility) in &mut models {
        let seen = if wanted.is_some() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        visibility.set_if_neq(seen);
        if let Some(wanted) = wanted {
            transform.set_if_neq(wanted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn walking_turns_the_party_to_the_way_it_went() {
        let at = |x, y| (WorldCell::new(x, y), Vec2::ZERO);
        let north = walked_heading(at(5, 5), at(5, 4)).unwrap();
        let east = walked_heading(at(5, 5), at(6, 5)).unwrap();
        let south = walked_heading(at(5, 5), at(5, 6)).unwrap();
        assert!(near(north, 0.0), "{north}");
        assert!(near(east, std::f32::consts::FRAC_PI_2), "{east}");
        assert!(near(south.abs(), std::f32::consts::PI), "{south}");
        // A step inside the cell counts too, and across a cell edge the
        // offset is measured from the new cell.
        let inside = walked_heading(
            (WorldCell::new(0, 0), Vec2::new(0.4, 0.0)),
            (WorldCell::new(1, 0), Vec2::new(-0.5, 0.0)),
        )
        .unwrap();
        assert!(near(inside, std::f32::consts::FRAC_PI_2), "{inside}");
    }

    #[test]
    fn standing_still_or_jumping_does_not_turn_the_party() {
        let at = |x, y| (WorldCell::new(x, y), Vec2::ZERO);
        assert_eq!(walked_heading(at(5, 5), at(5, 5)), None);
        assert_eq!(walked_heading(at(5, 5), at(50, 5)), None);
    }

    #[test]
    fn settling_after_a_walk_does_not_turn_the_party() {
        let at = |x| (WorldCell::new(5, 5), Vec2::new(x, 0.0));
        let mut facing = Facing::default();
        let east = std::f32::consts::FRAC_PI_2;
        facing.turn(Some(Vec2::X), at(0.5));
        assert!(near(facing.heading, east), "{}", facing.heading);
        // Put back from an edge it could not cross, it still looks east.
        facing.turn(None, at(0.45));
        assert!(near(facing.heading, east), "{}", facing.heading);
        // Moved west later by something else, it turns.
        facing.turn(None, at(0.2));
        assert!(near(facing.heading, -east), "{}", facing.heading);
    }

    #[test]
    fn the_model_faces_its_heading() {
        // Built looking north (−Z); turned east it looks along +X.
        let east = facing_rotation(std::f32::consts::FRAC_PI_2) * Vec3::NEG_Z;
        assert!((east - Vec3::X).length() < 1e-5, "{east}");
        let north = facing_rotation(0.0) * Vec3::NEG_Z;
        assert!((north - Vec3::NEG_Z).length() < 1e-5, "{north}");
    }

    #[test]
    fn it_shows_only_in_third_person_off_the_map_and_out_of_a_fight() {
        let mut rig = CameraRig::default();
        assert!(shown(&rig, false, false));
        assert!(!shown(&rig, true, false));
        assert!(!shown(&rig, false, true));
        rig.set_mode(RigMode::FirstPerson);
        assert!(!shown(&rig, false, false));
    }
}
