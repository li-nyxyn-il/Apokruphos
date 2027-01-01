//! Gathering for the camp in the 3D view ([`varif_core::gather`]): the
//! plants, springs and dead animals the party can walk up to, offered through
//! [`super::reach`], and the animals themselves where they fell.
//!
//! - **Plants and wood** are offered only while the party stands still, or
//!   the prompt would come and go at every bush walked past. Water and
//!   carcasses are offered walking too.
//! - **Rain** is no thing to walk up to, so catching it is offered only where
//!   nothing else is in reach, while there are flasks to fill. It is placed
//!   behind the party, so that anyone to talk to goes first.
//! - **Carcasses** are the creature's own model ([`super::mob_model`]) rolled
//!   on its side, until it spoils.

use std::collections::BTreeMap;

use bevy::prelude::*;
use varif_core::{
    mob, Bubble, Command, Find, Season, World as VarifWorld, WorldCell, WorldGen, GATHER_REACH,
};

use super::fauna::shapes::shape_of;
use super::ground::ViewFocus;
use super::mob_model::model_mesh;
use super::models::SURFACE_ID_SHOWN_MODEL;
use super::params::{GroundView, ViewHolders};
use super::plants::{look_of, Look};
use super::reach::{is_in_reach, ReachSet, Thing, Use, WithinReach, REACH};
use super::rig::{feet_height, feet_position};
use super::surface::SurfaceObjectId;
use super::talk::Looking;
use crate::game::level::{ActiveBubble, FreeWalk, LevelAction, WorldGround};
use crate::game::GameWorld;

/// Outline IDs, at the end of those of the dead ([`super::dead`]), below
/// the dev menu's shown model.
const OBJECT_ID_LAST: u16 = SURFACE_ID_SHOWN_MODEL - 1;
const OBJECT_IDS: u32 = 64;

/// How high the middle of a carcass lies, against half the creature's width.
/// PLACEHOLDER.
const SAG: f32 = 0.75;

/// Adds the offers to the 3D view.
pub(crate) fn build_foraging(app: &mut App) {
    app.add_systems(
        Update,
        (
            offer_what_grows.in_set(ReachSet::Offer),
            offer_the_rain.in_set(ReachSet::Otherwise),
        )
            .run_if(resource_exists::<GameWorld>),
    );
}

/// How wide and high a click on a prop may fall, in metres. PLACEHOLDER.
fn size_of(look: Option<Look>) -> (f32, f32) {
    match look {
        Some(Look::Conifer { .. } | Look::Broadleaf { .. }) => (0.6, 3.0),
        Some(Look::Mound { height, radius, .. }) => (radius, height),
        _ => (0.8, 0.8),
    }
}

/// What there is to gather round `party`: the carcasses, the water while there
/// are flasks to fill, and what grows there when the party stands `still`.
fn finds(
    world: &VarifWorld,
    gen: &WorldGen,
    bubble: &Bubble,
    party: WorldCell,
    still: bool,
) -> Vec<Thing> {
    if !world.in_the_wild() {
        return Vec::new();
    }
    let thing = |cell, (radius, height), words: String, does| Thing {
        cell,
        offset: Vec2::ZERO,
        radius,
        height,
        words,
        does: Use::Level(does),
    };
    let thirsty = world.empty_flasks() > 0;
    let around = -GATHER_REACH..=GATHER_REACH;
    let cells = around
        .clone()
        .flat_map(|y| around.clone().map(move |x| party.offset(x, y)));
    let near = |cell: WorldCell| {
        (cell.x - party.x).abs() <= GATHER_REACH && (cell.y - party.y).abs() <= GATHER_REACH
    };
    let carcasses = world.carcasses.iter().filter_map(|carcass| {
        let cell = carcass.cell.filter(|&cell| near(cell))?;
        if carcass.meat_left() == 0 {
            return None;
        }
        let words = format!("cut meat from the {}", carcass.mob.name().to_lowercase());
        let does = LevelAction::Harvest(carcass.id);
        Some(thing(cell, (1.0, 1.0), words, does))
    });
    let props = cells.filter_map(|cell| {
        let find = bubble.find_on(world, gen, cell)?;
        let (x, y) = cell.in_chunk();
        let prop = bubble.chunk(cell).and_then(|chunk| chunk.prop(x, y));
        let key = prop.and_then(|prop| Some(&gen.scatter.as_ref()?.props.get(prop)?.key));
        let size = size_of(key.and_then(|key| look_of(key)));
        let words = match find {
            Find::Water if thirsty => "fill the flasks".to_string(),
            Find::Source(source) if still => source.words.clone(),
            Find::Water | Find::Source(_) => return None,
        };
        Some(thing(cell, size, words, LevelAction::Gather(cell)))
    });
    carcasses.chain(props).collect()
}

/// Offers what the party stands by.
fn offer_what_grows(
    game: Res<GameWorld>,
    ground: Option<Res<WorldGround>>,
    bubble: Option<Res<ActiveBubble>>,
    focus: Option<Res<ViewFocus>>,
    walk: Option<Res<FreeWalk>>,
    mut offered: ResMut<WithinReach>,
) {
    let bubble = bubble.as_deref().and_then(|bubble| bubble.0.as_ref());
    let (Some(ground), Some(bubble), Some(focus)) = (ground, bubble, focus) else {
        return;
    };
    let still = walk.is_none_or(|walk| walk.way.is_none());
    let found = finds(&game.0, &ground.gen, bubble, focus.cell, still);
    offered.0.extend(found);
}

/// Offers the rain where there is nothing else to use.
fn offer_the_rain(
    game: Res<GameWorld>,
    bubble: Option<Res<ActiveBubble>>,
    focus: Option<Res<ViewFocus>>,
    walk: Option<Res<FreeWalk>>,
    looking: Looking,
    mut offered: ResMut<WithinReach>,
) {
    let dropped_in = bubble.is_some_and(|bubble| bubble.is_dropped_in());
    let still = walk.is_none_or(|walk| walk.way.is_none());
    let (Some(focus), true) = (focus, dropped_in && still) else {
        return;
    };
    if offered.0.iter().any(|thing| is_in_reach(thing, &focus))
        || game.0.empty_flasks() == 0
        || !game.0.rained_on()
    {
        return;
    }
    let (rig, _) = looking.look();
    let behind = Vec2::new(-rig.yaw.to_radians().sin(), rig.yaw.to_radians().cos());
    offered.0.push(Thing {
        cell: focus.cell,
        offset: focus.offset + behind * REACH * 0.99,
        // Nothing to click on.
        radius: 0.0,
        height: 0.0,
        words: "catch the rain in the flasks".to_string(),
        does: Use::Command(Command::CatchRain),
    });
}

/// The model of a carcass, the height of its middle and half its width.
type Laid = (Handle<Mesh>, f32, f32);

/// The model of a carcass, by its id.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CarcassModel(pub u32);

/// Lays every carcass on ground that is drawn, and takes away those that
/// have spoiled.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_carcasses(
    mut commands: Commands,
    view: GroundView,
    holders: ViewHolders,
    game: Option<Res<GameWorld>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut made: Local<BTreeMap<(String, Season), Laid>>,
    mut models: Query<(Entity, &CarcassModel, &mut Transform)>,
) {
    let (Some(game), Some(ground), Some(material), Some(origin), Some(stream)) =
        (game, view.ground, view.material, view.origin, view.stream)
    else {
        return;
    };
    let on_map = holders.strategy.is_some_and(|s| s.active);
    let season = Season::of_day(game.0.date.day_of_year);
    let mut lying = BTreeMap::new();
    for carcass in game.0.carcasses.iter().filter(|_| !on_map) {
        let (Some(cell), Some(def)) = (carcass.cell, mob(&carcass.mob)) else {
            continue;
        };
        let foot = ViewFocus {
            cell,
            offset: Vec2::ZERO,
            walk: None,
        };
        if let Some(height) = feet_height(&stream, &foot) {
            // On its side, turned about its own middle and sagging a little.
            let side = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
            let turned = Quat::from_rotation_y(carcass.id as f32 * 0.9) * side;
            let (mesh, middle, girth) = made
                .entry((def.id.as_str().to_string(), season))
                .or_insert_with(|| {
                    let shape = shape_of(def, &ground.palette, season).unwrap_or_default();
                    let mesh = meshes.add(model_mesh(def, &ground.palette, season));
                    (mesh, shape.middle, shape.girth)
                });
            let at = feet_position(&foot, height, *origin) + Vec3::Y * *girth * SAG
                - turned * (Vec3::Y * *middle);
            let at = Transform::from_translation(at).with_rotation(turned);
            lying.insert(carcass.id, (def, mesh.clone(), at));
        }
    }
    for (entity, model, mut transform) in &mut models {
        match lying.remove(&model.0) {
            Some((_, _, at)) => {
                transform.set_if_neq(at);
            }
            None => commands.entity(entity).despawn(),
        }
    }
    for (id, (def, mesh, at)) in lying {
        commands.spawn((
            Mesh3d(mesh),
            MeshMaterial3d(material.0.clone()),
            at,
            SurfaceObjectId(OBJECT_ID_LAST - (id % OBJECT_IDS) as u16),
            CarcassModel(id),
            Name::new(format!("Carcass: {}", def.name)),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::first_leg;
    use crate::render::view3d::ground::tests::slice_ground;
    use varif_core::mob::Carcass;
    use varif_core::{Distance, Journey, MobId, CHUNK_SIZE};

    /// Water is offered to a party with flasks to fill and a carcass while it
    /// has meat, walking or not; what grows is offered only standing still.
    /// A town offers nothing.
    #[test]
    fn what_the_party_stands_by_is_offered() {
        let mut world = first_leg();
        let gen = slice_ground();
        let town = Bubble::drop_in(&world, &gen).unwrap();
        assert!(finds(&world, &gen, &town, town.party, true).is_empty());

        let at = |key| world.find_place(key).unwrap();
        let (from, to) = (at("yhlgrym"), at("atzhaim"));
        let length = world.road_between(from, to).unwrap().length;
        (world.party_at, world.party_site, world.party_pos) = (from, None, None);
        for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
            sheet.inventory.clear();
        }
        // Springs are far apart, so this walks up the road until one is near.
        let side = CHUNK_SIZE as u32;
        let near = (10..200).step_by(10).find_map(|minutes| {
            world.journey = Some(Journey {
                from,
                to,
                length,
                walked: Distance::from_walk_minutes(minutes),
                encounter_chance: 0,
                last_encounter_roll: None,
            });
            let bubble = Bubble::drop_in(&world, &gen).unwrap();
            let cells = bubble
                .chunks
                .keys()
                .flat_map(|coord| (0..side * side).map(|i| coord.cell(i % side, i / side)));
            let (mut spring, mut plant) = (None, None);
            for cell in cells {
                match bubble.find_on(&world, &gen, cell) {
                    Some(Find::Water) => spring = Some(cell),
                    Some(Find::Source(_)) => plant = Some(cell),
                    None => {}
                }
            }
            Some((bubble, spring?, plant?))
        });
        let (bubble, spring, plant) = near.expect("a spring and a plant by the road");
        let offered = |world: &VarifWorld, cell, still| {
            let things = finds(world, &gen, &bubble, cell, still).into_iter();
            let here = things.filter(|thing| thing.cell == cell);
            here.map(|thing| thing.does).collect::<Vec<_>>()
        };
        let gather = |cell| vec![Use::Level(LevelAction::Gather(cell))];
        assert_eq!(offered(&world, spring, false), gather(spring));
        assert_eq!(offered(&world, plant, true), gather(plant));
        assert!(offered(&world, plant, false).is_empty());

        world.apply(varif_core::Command::FillFlasks).unwrap();
        assert!(offered(&world, spring, true).is_empty(), "flasks full");

        world.carcasses = vec![Carcass {
            id: 7,
            mob: MobId::new("deer"),
            place: from,
            spoils_at: u64::MAX,
            cell: Some(plant),
            taken: 0,
        }];
        let meat = vec![Use::Level(LevelAction::Harvest(7))];
        assert_eq!(offered(&world, plant, false), meat);
        world.carcasses[0].taken = u32::MAX;
        assert!(offered(&world, plant, false).is_empty(), "cut clean");
    }
}
