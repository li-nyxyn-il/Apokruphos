//! The party's camp, standing in the world where it was pitched (Casimir,
//! 23 Dec 2026; plan track T2): its tents, bedrolls, bags, wagons and animals, a
//! ring of stones and embers for each fire, and a log for everyone to sit on.
//!
//! Before it is pitched the same camp shows as an outline
//! ([`CampPlan`]): a glowing line round the ground each thing will take.
//!
//! The flames and the light are [`super::local_lights`]', for the nearest
//! fires. The embers are here and burn at every one, so that a far fire can
//! still be seen. The people are [`super::townsfolk`]'s, but for those in a
//! band ([`varif_core::bands`]).
//!
//! PLACEHOLDER: shapes and colours, until there are models. Everything here
//! only reads the world.

use std::collections::BTreeMap;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use varif_core::{CampLayout, Pair, World as VarifWorld, WorldCell};

use super::ground::{GroundOrigin, TerrainStream, ViewFocus};
use super::local_lights::{Glow, SURFACE_ID_LIGHT};
use super::params::{GroundView, ViewHolders};
use super::party_model::facing_rotation;
use super::reach::{Thing, Use, WithinReach};
use super::rig::{feet_height, feet_position};
use super::surface::SurfaceObjectId;
use super::tactical::painted;
use super::terrain::CELL_METRES;
use crate::game::camp_plan::CampPlan;
use crate::game::travel::HudAction;
use crate::game::GameWorld;
use crate::render::palette::Palette;

/// Outline IDs, shared with the dead: two things with one ID only lose the
/// line between them, and nobody lies in a camp.
const OBJECT_ID_BASE: u16 = 768;
const OBJECT_IDS: usize = 256;

/// What stands in a camp.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CampThing {
    Fire,
    /// A fire's burning heart, which glows by itself.
    Embers,
    Log,
    /// One of a band, on a log. They are nobody in particular, so they are
    /// drawn with the camp and not as people.
    Sitter,
    Tent,
    Bedroll,
    Wagon,
    Beast,
    /// The bags the camp is packed up into.
    Supplies,
}

/// One thing of the camp drawn, or its outline.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CampProp {
    pub thing: CampThing,
    pub at: WorldCell,
    pub outline: bool,
}

/// Where a prop stands: from its own cell to `end`, which is the same one for
/// a small thing, facing `heading`, clockwise from north.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Standing {
    prop: CampProp,
    end: WorldCell,
    heading: f32,
}

/// The heading from `a` to `b`.
fn toward(a: WorldCell, b: WorldCell) -> f32 {
    ((b.x - a.x) as f32).atan2((a.y - b.y) as f32)
}

/// Everything in `layout`, or everything the outline of it shows.
fn things(layout: &CampLayout, outline: bool) -> Vec<Standing> {
    let one = |thing, at, heading| Standing {
        prop: CampProp { thing, at, outline },
        end: at,
        heading,
    };
    let pair = |thing, pair: &Pair| Standing {
        end: pair.far,
        ..one(thing, pair.near, toward(pair.far, pair.near))
    };
    let hearth = layout.fires.first().map(|fire| fire.at);
    let mut all = Vec::new();
    for fire in &layout.fires {
        all.push(one(CampThing::Fire, fire.at, 0.0));
        if !outline {
            all.push(one(CampThing::Embers, fire.at, 0.0));
        }
    }
    all.extend(layout.tents.iter().map(|tent| pair(CampThing::Tent, tent)));
    all.extend(layout.wagons.iter().map(|w| pair(CampThing::Wagon, w)));
    all.extend(layout.bedrolls.iter().map(|&at| {
        // Feet to the fire.
        let heading = hearth.map_or(0.0, |fire| toward(fire, at));
        one(CampThing::Bedroll, at, heading)
    }));
    all.extend(layout.beasts.iter().map(|&at| {
        let heading = hearth.map_or(0.0, |fire| toward(at, fire));
        one(CampThing::Beast, at, heading)
    }));
    all.extend(layout.supplies.map(|at| {
        let heading = hearth.map_or(0.0, |fire| toward(at, fire));
        one(CampThing::Supplies, at, heading)
    }));
    all
}

/// What the view shows of the camp now: the one pitched, or the one left
/// standing and the outline.
fn wanted(world: &VarifWorld, plan: Option<&CampPlan>) -> Vec<Standing> {
    let pitched = world.camp.as_ref().filter(|_| world.camped);
    if let Some(layout) = pitched {
        let seats = world.camp_seats().into_iter();
        // The dead keep theirs for some nights.
        let named = seats.chain(world.empty_seats());
        let banded = world.band_seats();
        let logs = named
            .map(|seat| (seat.at, seat.fire))
            .chain(banded.iter().copied())
            .map(|seat| (CampThing::Log, seat));
        let sitters = banded.iter().map(|&seat| (CampThing::Sitter, seat));
        let sat = logs.chain(sitters).map(|(thing, (at, fire))| Standing {
            prop: CampProp {
                thing,
                at,
                outline: false,
            },
            end: at,
            heading: toward(at, fire),
        });
        return things(layout, false).into_iter().chain(sat).collect();
    }
    let left = world.camp_left_standing().into_iter().flat_map(|layout| {
        let logs = layout.fires.iter().flat_map(|fire| {
            fire.seats.iter().map(|&at| Standing {
                prop: CampProp {
                    thing: CampThing::Log,
                    at,
                    outline: false,
                },
                end: at,
                heading: toward(at, fire.at),
            })
        });
        things(layout, false).into_iter().chain(logs)
    });
    let outline = plan.and_then(CampPlan::layout).into_iter();
    left.chain(outline.flat_map(|layout| things(layout, true)))
        .collect()
}

fn block(size: Vec3, at: Vec3) -> Mesh {
    Mesh::from(Cuboid::from_size(size)).translated_by(at)
}

/// A round thing `across` metres wide and `long` metres from side to side.
fn round(across: f32, long: f32, at: Vec3) -> Mesh {
    Cylinder::new(across / 2.0, long)
        .mesh()
        .resolution(10)
        .build()
        .rotated_by(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2))
        .translated_by(at)
}

/// A ridged roof standing on the ground, its ridge running north.
fn ridge(wide: f32, high: f32, long: f32, at: Vec3) -> Mesh {
    let gable = Triangle2d::new(
        Vec2::new(-wide / 2.0, 0.0),
        Vec2::new(wide / 2.0, 0.0),
        Vec2::new(0.0, high),
    );
    Extrusion::new(gable, long).mesh().build().translated_by(at)
}

/// A thing's parts and their colours, standing on the origin and facing north
/// (−Z), in metres. PLACEHOLDER.
fn parts(thing: CampThing) -> Vec<(Mesh, &'static str)> {
    let v = Vec3::new;
    match thing {
        CampThing::Fire => {
            let stones = (0..8).map(|i| {
                let way = Quat::from_rotation_y(i as f32 * std::f32::consts::FRAC_PI_4);
                let stone = block(v(0.3, 0.22, 0.24), v(0.0, 0.08, -0.62)).rotated_by(way);
                (stone, "Granite Mid")
            });
            let logs = [0.5, 1.6, 2.6].map(|turn| {
                let log = block(v(0.13, 0.13, 0.95), Vec3::Y * 0.14);
                (log.rotated_by(Quat::from_rotation_y(turn)), "Hearth Dark")
            });
            stones.chain(logs).collect()
        }
        CampThing::Embers => vec![(block(v(0.45, 0.14, 0.45), Vec3::Y * 0.17), "Star Gold")],
        CampThing::Log => vec![(round(0.4, 1.1, Vec3::Y * 0.16), "Straw Shade")],
        CampThing::Sitter => vec![
            (block(v(0.42, 0.6, 0.28), Vec3::Y * 0.66), "Cloak Mid"),
            (block(v(0.24, 0.26, 0.24), Vec3::Y * 1.12), "Skin Light"),
            // Knees up, and feet to the fire.
            (
                block(v(0.36, 0.16, 0.45), v(0.0, 0.44, -0.3)),
                "Hearth Dark",
            ),
            (
                block(v(0.34, 0.44, 0.15), v(0.0, 0.22, -0.48)),
                "Hearth Dark",
            ),
        ],
        CampThing::Tent => vec![
            (ridge(2.0, 1.7, 3.2, Vec3::ZERO), "Straw Mid"),
            // The mouth, and the poles crossed over each end.
            (ridge(1.05, 1.25, 0.04, v(0.0, 0.0, -1.61)), "Hearth Dark"),
            (
                block(v(0.07, 1.95, 0.07), v(0.0, 0.97, -1.66)),
                "Antique Bronze",
            ),
            (
                block(v(0.07, 1.95, 0.07), v(0.0, 0.97, 1.66)),
                "Antique Bronze",
            ),
        ],
        CampThing::Bedroll => vec![
            (block(v(0.8, 0.1, 1.8), Vec3::Y * 0.05), "Cloak Mid"),
            (round(0.26, 0.8, v(0.0, 0.16, -0.85)), "Straw Lit"),
        ],
        CampThing::Wagon => {
            let wheels = [(-0.85, -1.1), (0.85, -1.1), (-0.85, 1.1), (0.85, 1.1)];
            let wheels = wheels.map(|(x, z)| (round(1.0, 0.12, v(x, 0.5, z)), "Hearth Dark"));
            let mut parts = vec![
                (block(v(1.5, 0.55, 3.3), Vec3::Y * 0.95), "Antique Bronze"),
                (ridge(1.7, 1.1, 2.9, Vec3::Y * 1.2), "Lime Lit"),
                // The shafts it is drawn by.
                (
                    block(v(0.1, 0.1, 1.2), v(-0.4, 0.7, -2.1)),
                    "Antique Bronze",
                ),
                (block(v(0.1, 0.1, 1.2), v(0.4, 0.7, -2.1)), "Antique Bronze"),
            ];
            parts.extend(wheels);
            parts
        }
        CampThing::Beast => {
            let legs = [(-0.18, -0.4), (0.18, -0.4), (-0.18, 0.8), (0.18, 0.8)];
            let legs = legs.map(|(x, z)| (block(v(0.13, 0.8, 0.13), v(x, 0.4, z)), "Bronze Dark"));
            let mut parts = vec![
                (
                    block(v(0.55, 0.62, 1.5), v(0.0, 1.08, 0.2)),
                    "Antique Bronze",
                ),
                (
                    block(v(0.24, 0.75, 0.3), v(0.0, 1.5, -0.55)),
                    "Antique Bronze",
                ),
                (block(v(0.22, 0.24, 0.5), v(0.0, 1.8, -0.72)), "Bronze Dark"),
            ];
            parts.extend(legs);
            parts
        }
        // A chest, with a sack each side of it and a roll of blankets on top.
        CampThing::Supplies => vec![
            (block(v(0.8, 0.5, 0.5), Vec3::Y * 0.25), "Antique Bronze"),
            (block(v(0.84, 0.08, 0.54), Vec3::Y * 0.4), "Hearth Dark"),
            (round(0.3, 0.9, Vec3::Y * 0.65), "Cloak Mid"),
            (block(v(0.36, 0.55, 0.4), v(-0.64, 0.27, -0.1)), "Straw Lit"),
            (
                block(v(0.16, 0.16, 0.16), v(-0.64, 0.62, -0.1)),
                "Straw Shade",
            ),
            (block(v(0.4, 0.42, 0.44), v(0.66, 0.21, 0.08)), "Straw Mid"),
            (
                block(v(0.16, 0.14, 0.16), v(0.66, 0.49, 0.08)),
                "Straw Shade",
            ),
        ],
    }
}

/// How much ground a thing takes, across and along, in cells.
fn ground_of(thing: CampThing) -> Vec2 {
    match thing {
        CampThing::Tent | CampThing::Wagon => Vec2::new(1.0, 2.0),
        _ => Vec2::ONE,
    }
}

/// How high over the ground an outline is drawn, and how thick, in metres:
/// enough to clear the slope between two cells. PLACEHOLDER.
const LINE_LIFT: f32 = 0.3;
const LINE: f32 = 0.08;

/// A line round the ground `thing` takes.
fn outline_parts(thing: CampThing) -> Vec<(Mesh, &'static str)> {
    // Clear of the next thing's line.
    let size = ground_of(thing) * CELL_METRES - 0.3;
    let (x, z) = (size.x / 2.0, size.y / 2.0);
    let across = Vec3::new(size.x, LINE, LINE);
    let along = Vec3::new(LINE, LINE, size.y);
    let mut lines = vec![
        block(across, Vec3::new(0.0, LINE_LIFT, -z)),
        block(across, Vec3::new(0.0, LINE_LIFT, z)),
        block(along, Vec3::new(-x, LINE_LIFT, 0.0)),
        block(along, Vec3::new(x, LINE_LIFT, 0.0)),
    ];
    if thing == CampThing::Fire {
        // Crossed, so that a fire is told from a bed.
        for turn in [1.0, -1.0] {
            let bar = block(along, Vec3::Y * LINE_LIFT);
            lines.push(bar.rotated_by(Quat::from_rotation_y(turn * std::f32::consts::FRAC_PI_4)));
        }
    }
    lines.into_iter().map(|line| (line, "Star Gold")).collect()
}

/// A horse or an ox, standing on the origin and facing north (−Z).
pub(super) fn beast_mesh(palette: &Palette) -> Mesh {
    model_mesh(CampThing::Beast, false, palette)
}

/// A wagon on the road, its cover off so that its people are seen.
pub(super) fn open_wagon_mesh(palette: &Palette) -> Mesh {
    let mut parts = parts(CampThing::Wagon);
    parts.retain(|(_, colour)| *colour != "Lime Lit");
    whole(parts, palette)
}

fn model_mesh(thing: CampThing, outline: bool, palette: &Palette) -> Mesh {
    let parts = if outline {
        outline_parts(thing)
    } else {
        parts(thing)
    };
    whole(parts, palette)
}

/// `parts` as one mesh.
fn whole(parts: Vec<(Mesh, &'static str)>, palette: &Palette) -> Mesh {
    let painted = parts
        .into_iter()
        .map(|(mesh, colour)| painted(mesh, palette, palette.swatch(colour)));
    let whole = painted.reduce(|mut whole, part| {
        whole
            .merge(&part)
            .expect("all have positions, normals, UVs and colours");
        whole
    });
    whole.expect("everything has a part")
}

/// Where the prop is drawn, once the ground under it is.
fn placed(standing: &Standing, stream: &TerrainStream, origin: GroundOrigin) -> Option<Transform> {
    let feet = |cell| {
        let on = ViewFocus {
            cell,
            offset: Vec2::ZERO,
            walk: None,
        };
        Some(feet_position(&on, feet_height(stream, &on)?, origin))
    };
    let middle = feet(standing.prop.at)?.midpoint(feet(standing.end)?);
    Some(Transform::from_translation(middle).with_rotation(facing_rotation(standing.heading)))
}

/// What the party can use in the camp it has pitched: any bedroll or tent to
/// sleep, and the bags to pack up. PLACEHOLDER words and sizes.
fn usable(layout: &CampLayout) -> Vec<Thing> {
    let thing = |cell, (radius, height), words: &str, does| Thing {
        cell,
        offset: Vec2::ZERO,
        radius,
        height,
        words: words.to_string(),
        does: Use::Hud(does),
    };
    let beds = layout.bedrolls.iter().map(|&at| {
        let size = (0.9, 0.5);
        thing(at, size, "lie down to sleep", HudAction::Rest)
    });
    let tents = layout.tents.iter().map(|tent| {
        // Its mouth, not its middle.
        let size = (1.2, 1.7);
        let words = "turn in for the night";
        thing(tent.near, size, words, HudAction::Rest)
    });
    let bags = layout.supplies.map(|at| {
        let size = (0.95, 0.9);
        thing(at, size, "pack up the camp", HudAction::PackUp)
    });
    beds.chain(tents).chain(bags).collect()
}

/// Offers what the camp has to use, while the party is in it.
pub(crate) fn offer_the_camp(game: Option<Res<GameWorld>>, mut within: ResMut<WithinReach>) {
    let world = game.as_ref().map(|game| &game.0);
    let camp = world.filter(|w| w.camped).and_then(|w| w.camp.as_ref());
    within.0.extend(camp.into_iter().flat_map(usable));
}

/// Draws the camp pitched, or the outline of one, and takes away what is no
/// longer there.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_the_camp(
    mut commands: Commands,
    view: GroundView,
    holders: ViewHolders,
    game: Option<Res<GameWorld>>,
    plan: Option<Res<CampPlan>>,
    glow: Option<Res<Glow>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut made: Local<BTreeMap<(CampThing, bool), Handle<Mesh>>>,
    mut kept: Local<Vec<Standing>>,
    mut models: Query<(Entity, &CampProp, &mut Transform)>,
) {
    let Some(game) = game else {
        return;
    };
    // Before the rest is asked for: a change seen while the scene is still
    // being made would not be seen again.
    if game.is_changed() || plan.as_ref().is_some_and(|plan| plan.is_changed()) {
        *kept = wanted(&game.0, plan.as_deref());
    }
    let (Some(ground), Some(material), Some(origin), Some(stream), Some(glow)) =
        (view.ground, view.material, view.origin, view.stream, glow)
    else {
        return;
    };
    let on_map = holders.strategy.is_some_and(|s| s.active);
    let shown = if on_map { &[][..] } else { kept.as_slice() };
    let mut standing: BTreeMap<CampProp, (usize, Transform)> = shown
        .iter()
        .enumerate()
        .filter_map(|(n, thing)| Some((thing.prop, (n, placed(thing, &stream, *origin)?))))
        .collect();
    for (entity, prop, mut transform) in &mut models {
        match standing.remove(prop) {
            Some((_, at)) => {
                transform.set_if_neq(at);
            }
            None => commands.entity(entity).despawn(),
        }
    }
    for (prop, (n, at)) in standing {
        let mesh = made
            .entry((prop.thing, prop.outline))
            .or_insert_with(|| meshes.add(model_mesh(prop.thing, prop.outline, &ground.palette)));
        let mut entity = commands.spawn((
            Mesh3d(mesh.clone()),
            at,
            prop,
            Name::new(format!("Camp: {:?}", prop.thing)),
        ));
        if prop.outline {
            entity.insert((
                MeshMaterial3d(glow.lines().clone()),
                SurfaceObjectId(SURFACE_ID_LIGHT),
                NotShadowCaster,
            ));
        } else if prop.thing == CampThing::Embers {
            // The fire's light is over them.
            entity.insert((
                MeshMaterial3d(glow.embers().clone()),
                SurfaceObjectId(SURFACE_ID_LIGHT),
                NotShadowCaster,
            ));
        } else {
            entity.insert((
                MeshMaterial3d(material.0.clone()),
                SurfaceObjectId(OBJECT_ID_BASE + (n % OBJECT_IDS) as u16),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::camera::primitives::MeshAabb;

    const THINGS: [CampThing; 9] = [
        CampThing::Fire,
        CampThing::Embers,
        CampThing::Log,
        CampThing::Sitter,
        CampThing::Tent,
        CampThing::Bedroll,
        CampThing::Wagon,
        CampThing::Beast,
        CampThing::Supplies,
    ];

    /// Nothing reaches into the cells round it, where people walk, nor sinks
    /// into the ground or floats over it.
    #[test]
    fn everything_keeps_to_its_own_ground() {
        let palette = Palette::bundled();
        for thing in THINGS {
            let size = model_mesh(thing, false, &palette).get_aabb().unwrap();
            let (low, high) = (size.min(), size.max());
            assert!(low.y.abs() < 0.12, "{thing:?} stands at {}", low.y);
            let room = ground_of(thing) * CELL_METRES / 2.0;
            // A wagon's shafts stick out before it.
            let ahead = if thing == CampThing::Wagon { 1.0 } else { 0.0 };
            assert!(high.x.max(-low.x) <= room.x, "{thing:?} is too wide");
            assert!(high.z <= room.y, "{thing:?} sticks out behind");
            assert!(-low.z <= room.y + ahead, "{thing:?} sticks out before");
        }
    }
}
