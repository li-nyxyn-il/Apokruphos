//! Stand-ins for the creatures around the party ([`varif_core::roam`]):
//! one capsule for each creature in the bubble the party is dropped into.
//!
//! - **Shape.** An animal is a capsule lying along the way it faces, with a
//!   ball for a head; a spirit stands upright. Both grow with the species'
//!   [`MobDef::size`], and small game, small hunters and birds are half as
//!   big. The colour is the family's ([`family_swatch`]).
//! - **Outline.** Each carries an ID of its own, from
//!   [`SURFACE_ID_OBJECT_BASE`] up, as a fight's capsules do: the two are
//!   never drawn at once.
//! - **Movement.** The core moves a creature a whole cell at a time. Its
//!   model slides to the new cell over [`EASE_SECONDS`] and turns the way
//!   it goes ([`Glide`]). A jump of more than [`JUMP_CELLS`] is not slid.
//! - **Not drawn** on the strategy map and in a fight.
//!
//! PLACEHOLDER: animal models replace the capsules. Everything here only
//! reads the world.

use std::collections::BTreeMap;

use bevy::prelude::*;
use varif_core::mob::Family;
use varif_core::{mob, MobDef, MobUid, WorldCell};

use super::ground::{TerrainStream, ViewFocus};
use super::params::{GroundView, ViewHolders};
use super::party_model::facing_rotation;
use super::rig::{feet_height, feet_position};
use super::surface::{SurfaceObjectId, SURFACE_ID_OBJECT_BASE};
use super::tactical::painted;
use super::townsfolk::{CREATURE_IDS, PERSON_ID_BASE};
use crate::game::level::ActiveBubble;
use crate::game::GameWorld;
use crate::render::palette::Palette;

/// The girth and whole length of an animal of size 1, in metres.
/// PLACEHOLDER.
pub const ANIMAL_RADIUS: f32 = 0.35;
pub const ANIMAL_LENGTH: f32 = 1.5;
/// The girth and height of a spirit of size 1, in metres. PLACEHOLDER.
pub const SPIRIT_RADIUS: f32 = 0.4;
pub const SPIRIT_HEIGHT: f32 = 2.2;
/// How big the small families are against the others. PLACEHOLDER.
pub const SMALL: f32 = 0.5;
/// How long a model takes to reach the cell its creature has moved to, in
/// seconds. PLACEHOLDER.
pub const EASE_SECONDS: f32 = 0.6;
/// A creature found farther than this from its model, in cells, has not
/// walked there.
pub const JUMP_CELLS: f32 = 8.0;

/// Marks the model of a creature.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MobModel(pub MobUid);

/// A model on its way to its creature's cell.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    cell: WorldCell,
    /// How far from the cell's middle it set out, in cells.
    lag: Vec2,
    /// The share of the way left, 1 to 0.
    left: f32,
    /// Clockwise from north, in radians.
    heading: f32,
    height: f32,
}

impl Glide {
    /// Standing on `cell`, on ground `height` high.
    pub fn at(cell: WorldCell, heading: f32, height: f32) -> Glide {
        Glide {
            cell,
            lag: Vec2::ZERO,
            left: 0.0,
            heading,
            height,
        }
    }

    /// How far it still is from the middle of its cell, in cells.
    pub fn offset(&self) -> Vec2 {
        self.lag * self.left
    }

    /// Lets `seconds` pass while the creature stands on `cell`.
    pub fn follow(&mut self, cell: WorldCell, seconds: f32) {
        if cell != self.cell {
            let moved = Vec2::new((self.cell.x - cell.x) as f32, (self.cell.y - cell.y) as f32);
            self.lag = self.offset() + moved;
            self.left = 1.0;
            if self.lag.length() > JUMP_CELLS {
                (self.lag, self.left) = (Vec2::ZERO, 0.0);
            } else if self.lag != Vec2::ZERO {
                // x east, y south: it goes the way its lag points back.
                self.heading = (-self.lag.x).atan2(self.lag.y);
            }
            self.cell = cell;
        }
        self.left = (self.left - seconds / EASE_SECONDS).max(0.0);
    }

    /// The cell it is over and its place in it, as the ground's functions
    /// take them.
    fn place(&self) -> ViewFocus {
        let offset = self.offset();
        let over = (offset + 0.5).floor();
        ViewFocus {
            cell: self.cell.offset(over.x as i32, over.y as i32),
            offset: offset - over,
            walk: None,
        }
    }
}

/// The palette colour of a family. PLACEHOLDER.
pub fn family_swatch(family: Family) -> &'static str {
    match family {
        Family::Grazer => "Sandstone",
        Family::Predator => "Silver Mid",
        Family::SmallGame => "Warm Silver",
        Family::SmallPredator => "Flame Mid",
        Family::Bird => "Cloak Mid",
        Family::WorkingAnimal => "Antique Bronze",
        Family::Spirit => "Void Ink",
    }
}

/// How many times the size-1 shape a species is.
pub fn scale_of(def: &MobDef) -> f32 {
    let small = matches!(
        def.family,
        Family::SmallGame | Family::SmallPredator | Family::Bird
    );
    f32::from(def.size) * if small { SMALL } else { 1.0 }
}

/// The model of a species, standing on its origin and facing north (−Z).
pub(super) fn model_mesh(def: &MobDef, palette: &Palette) -> Mesh {
    let scale = scale_of(def);
    let mesh = if def.spirit.is_some() {
        let (radius, height) = (SPIRIT_RADIUS * scale, SPIRIT_HEIGHT * scale);
        Capsule3d::new(radius, height - 2.0 * radius)
            .mesh()
            .build()
            .translated_by(Vec3::Y * height / 2.0)
    } else {
        let (radius, length) = (ANIMAL_RADIUS * scale, ANIMAL_LENGTH * scale);
        let mut body = Capsule3d::new(radius, length - 2.0 * radius)
            .mesh()
            .build()
            .rotated_by(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2))
            .translated_by(Vec3::Y * radius);
        let head = Sphere::new(radius * 0.6)
            .mesh()
            .uv(12, 8)
            .translated_by(Vec3::new(0.0, radius * 2.0, -(length / 2.0 - radius * 0.4)));
        body.merge(&head)
            .expect("both have positions, normals and UVs");
        body
    };
    painted(mesh, palette, palette.swatch(family_swatch(def.family)))
}

/// The height of the ground under a gliding model, when it is built.
fn ground_under(glide: &Glide, stream: Option<&TerrainStream>) -> Option<f32> {
    feet_height(stream?, &glide.place())
}

/// Gives every creature in the bubble a model and slides it after its
/// creature, and takes away those of creatures that are gone.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_mobs(
    mut commands: Commands,
    time: Res<Time>,
    view: GroundView,
    holders: ViewHolders,
    game: Option<Res<GameWorld>>,
    bubble: Option<Res<ActiveBubble>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut made: Local<BTreeMap<String, Handle<Mesh>>>,
    mut models: Query<(
        Entity,
        &MobModel,
        &SurfaceObjectId,
        &mut Glide,
        &mut Transform,
    )>,
) {
    let on_map = holders.strategy.is_some_and(|s| s.active);
    let fighting = game.is_none_or(|game| game.0.fight.is_some());
    let mobs = match bubble.as_deref().and_then(|b| b.0.as_ref()) {
        Some(bubble) if !on_map && !fighting => bubble.mobs.as_slice(),
        _ => &[],
    };
    let (Some(ground), Some(material), Some(origin)) = (view.ground, view.material, view.origin)
    else {
        return;
    };
    let stream = view.stream.as_deref();
    let mut drawn = Vec::new();
    for (entity, model, id, mut glide, mut transform) in &mut models {
        let Some(creature) = mobs.iter().find(|m| m.uid == model.0) else {
            commands.entity(entity).despawn();
            continue;
        };
        drawn.push((model.0, id.0));
        let mut now = *glide;
        now.follow(creature.cell, time.delta_secs());
        now.height = ground_under(&now, stream).unwrap_or(now.height);
        glide.set_if_neq(now);
        transform.set_if_neq(standing(&now, *origin));
    }
    for creature in mobs {
        if drawn.iter().any(|&(uid, _)| uid == creature.uid) {
            continue;
        }
        let Some(def) = mob(&creature.def) else {
            continue;
        };
        // Nothing stands on ground that is not drawn yet.
        let heading = (creature.uid.0 % 8) as f32 * std::f32::consts::FRAC_PI_4;
        let mut glide = Glide::at(creature.cell, heading, 0.0);
        let Some(height) = ground_under(&glide, stream) else {
            continue;
        };
        glide.height = height;
        // Creatures keep below the townsfolk's IDs; past that many they share.
        let id = (SURFACE_ID_OBJECT_BASE..PERSON_ID_BASE)
            .find(|id| drawn.iter().all(|&(_, taken)| taken != *id))
            .unwrap_or(SURFACE_ID_OBJECT_BASE + (drawn.len() as u16 % CREATURE_IDS));
        drawn.push((creature.uid, id));
        let mesh = made
            .entry(creature.def.as_str().to_string())
            .or_insert_with(|| meshes.add(model_mesh(def, &ground.palette)));
        commands.spawn((
            Mesh3d(mesh.clone()),
            MeshMaterial3d(material.0.clone()),
            standing(&glide, *origin),
            SurfaceObjectId(id),
            glide,
            MobModel(creature.uid),
            Name::new(format!("Creature: {}", def.name)),
        ));
    }
}

/// Where a gliding model stands and which way it faces.
fn standing(glide: &Glide, origin: super::ground::GroundOrigin) -> Transform {
    Transform::from_translation(feet_position(&glide.place(), glide.height, origin))
        .with_rotation(facing_rotation(glide.heading))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::camera::primitives::MeshAabb;
    use varif_core::mob::mobs;

    #[test]
    fn a_model_slides_to_its_creatures_cell_and_turns_that_way() {
        let mut glide = Glide::at(WorldCell::new(5, 5), 0.0, 0.0);
        let east = WorldCell::new(6, 5);
        glide.follow(east, EASE_SECONDS / 4.0);
        assert!((glide.offset() - Vec2::new(-0.75, 0.0)).length() < 1e-5);
        assert!((glide.heading - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        // Three quarters of a cell west of the new cell is over the old one.
        let over = glide.place();
        assert_eq!(over.cell, WorldCell::new(5, 5));
        assert!((over.offset.x - 0.25).abs() < 1e-5);

        // On to the next cell before it has arrived: no jump.
        glide.follow(WorldCell::new(6, 6), 0.0);
        assert!((glide.offset() - Vec2::new(-0.75, -1.0)).length() < 1e-5);
        glide.follow(WorldCell::new(6, 6), EASE_SECONDS);
        assert_eq!(glide.offset(), Vec2::ZERO);
        let there = glide;
        glide.follow(WorldCell::new(6, 6), 1.0);
        assert_eq!(glide, there, "standing still changes nothing");

        glide.follow(WorldCell::new(60, 6), 0.0);
        assert_eq!(glide.offset(), Vec2::ZERO, "a jump is not slid");
    }

    /// Every species has a model that stands on the ground, bigger with its
    /// size.
    #[test]
    fn every_species_has_a_model_on_its_feet() {
        let palette = Palette::bundled();
        let length = |id: &str| {
            let def = mob(&varif_core::MobId::new(id)).unwrap();
            let size = model_mesh(def, &palette).get_aabb().unwrap();
            size.half_extents.z * 2.0
        };
        for def in mobs().values() {
            let size = model_mesh(def, &palette).get_aabb().unwrap();
            let feet = size.center.y - size.half_extents.y;
            assert!(feet.abs() < 1e-3, "{}: {feet}", def.name);
        }
        assert!(length("bison") > length("deer"));
        assert!(length("deer") > length("fox"));
    }
}
