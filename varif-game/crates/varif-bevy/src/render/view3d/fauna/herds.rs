//! The great herds, drawn: hundreds of bison, wild oxen, pronghorn, deer and
//! elk on the land ([`varif_core::herds`]), and the livestock by the towns.
//!
//! - **What they do.** The core says where the herd is and where each animal
//!   has its place in it. Here each feeds there, takes a few steps now and
//!   then. Shy kinds run when the party comes near: first the ones by it, then
//!   more as the fright spreads. When the party has gone they walk back. Calm
//!   ones, bison and the like, only look up, unless there has just been a fight.
//! - **How they are drawn.** The nearest ([`FULL_WITHIN`]) are posed one by one
//!   and drawn as one mesh. The rest are a few faces each, one mesh a herd,
//!   made anew now and then. Far off fewer are drawn, larger, so that a herd
//!   stays a dark crowd on the land and does not flicker.
//! - **What they keep off.** Water, cliffs, walls and towns: on the near ground
//!   an animal whose place is there is not drawn, and none runs into it.
//!
//! PLACEHOLDER: every distance, pace and time here.

use std::collections::{BTreeMap, HashMap};
use std::f32::consts::{PI, TAU};

use bevy::light::NotShadowCaster;
use bevy::math::DVec2;
use bevy::prelude::*;
use varif_core::herds::EIGHTHS;
use varif_core::mob::Temperament;
use varif_core::roam::can_stand;
use varif_core::taming::Wild;
use varif_core::{herds_near, mob, ChunkCoord, Herd, MobDef, MobId, Season, WorldCell};

use super::shapes::{shape_of, Drove, Pose, Shape};
use super::{cell_at, chance, heading_of, in_scene, middle_of, place_of, way_of, Living, Stage};
use crate::game::GameWorld;
use crate::render::palette::Palette;
use crate::render::view3d::far::FarTerrain;
use crate::render::view3d::ground::{Ground, TerrainStream, ViewFocus};
use crate::render::view3d::params::{GroundView, ViewHolders};
use crate::render::view3d::party_model::facing_rotation;
use crate::render::view3d::surface::{SURFACE_ID_GROUND, SURFACE_ID_OBJECT_BASE};
use crate::render::view3d::terrain::{surface_height, Neighbourhood, CELL_METRES, STEP_HEIGHT};
use crate::render::view3d::time_lapse::drawn_height;
use crate::render::view3d::townsfolk::CREATURE_IDS;

/// How far off a herd is drawn, in metres. A bison is then under two canvas
/// pixels long.
pub const HERDS_SEEN: f32 = 2_000.0;
/// Within this many metres an animal is drawn whole, and moves.
pub const FULL_WITHIN: f32 = 70.0;
/// The most drawn whole at once, nearest first.
pub const MOST_FULL: usize = 150;
/// Within this many metres of the party an animal has a mind of its own.
const MINDED_WITHIN: f32 = 260.0;
/// Past this many metres a herd is drawn as fewer, larger animals.
const THIN_FROM: f32 = 600.0;

/// How often the whole animals are posed, a second.
const POSED_A_SECOND: f32 = 30.0;
/// How often a herd's far animals are made anew, in seconds: near, and far.
const REMADE_EVERY: (f32, f32) = (0.6, 4.0);
/// How often the land is searched for herds, in seconds.
const LOOKED_FOR_EVERY: f32 = 2.0;

/// How near the party an animal runs from it, in metres: at ease, and how much
/// farther in a herd that is running.
const SHY_WITHIN: f32 = 20.0;
const FRIGHT_REACH: f32 = 26.0;
/// One that runs stops this far from the party, and does not come back while it
/// is nearer than this to its place.
const SAFE_AT: f32 = 58.0;
/// How long a herd's fright lasts, in seconds.
const FRIGHT_SECONDS: f32 = 7.0;
/// Paces in metres a second: running, going back a long way, and grazing on.
const RUN: f32 = 8.5;
const TROT: f32 = 2.6;
const WALK: f32 = 0.9;
/// A herd whose middle jumps farther than this in a frame, in metres, was
/// brought there by the clock and did not walk.
const JUMP: f64 = 12.0;

/// How near a calm animal lets the party come before it looks up, in metres,
/// and for how many seconds it runs like the others once there has been a fight.
const LOOKS_UP: f32 = 7.0;
const SPOOKED_SECONDS: f32 = 25.0;

/// How far round a fight no herd animal is drawn, in metres.
const FIGHT_CLEAR: f32 = 45.0;

/// One animal of a drawn herd.
#[derive(Clone, Debug)]
struct Animal {
    /// Its place from the herd's middle, in metres.
    place: DVec2,
    /// Where it is in the world, in metres.
    at: DVec2,
    heading: f32,
    speed: f32,
    gait: f32,
    feeding: f32,
    seed: u32,
    scale: f32,
    runs: bool,
    /// Drawn whole: as the herd's far mesh was last made.
    whole: bool,
    /// The ground under it, and where that was read.
    height: f32,
    read_at: DVec2,
    /// It stands where no animal can.
    lost: bool,
    /// The party has tamed it, and it walks with them.
    gone: bool,
}

/// A herd that is drawn.
struct Drawn {
    herd: Herd,
    middle: DVec2,
    animals: Vec<Animal>,
    /// 1 when one of it has just run, down to 0.
    fright: f32,
    manner: Manner,
    /// How fast it runs, trots and walks, in metres a second.
    paces: [f32; 3],
    far: Option<Entity>,
    /// Where the far mesh is measured from.
    far_from: DVec2,
    remade: f32,
}

/// What a herd makes of the party.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Manner {
    /// Livestock, which pays it no mind.
    Tame,
    /// Lets it walk in among them, and looks up (Casimir, 31 Dec 2026: "They
    /// are a herd animal, they should be fine with people walking up to them").
    Calm,
    Shy,
}

impl Manner {
    fn of(def: &MobDef) -> Manner {
        match def.temperament {
            _ if !def.huntable() => Manner::Tame,
            Temperament::Passive => Manner::Calm,
            _ => Manner::Shy,
        }
    }
}

/// The herds that are drawn.
#[derive(Resource, Default)]
pub struct Herds {
    drawn: BTreeMap<u64, Drawn>,
    shapes: BTreeMap<String, (Shape, Shape)>,
    season: Option<Season>,
    /// Which built ground they are on, seconds since the land was searched and
    /// since the whole ones were posed.
    generation: u32,
    looked: Option<f32>,
    posed: f32,
    seconds: f32,
    /// How long the calm ones still run after a fight, in seconds.
    spooked: f32,
    /// How many animals the party had tamed when they were last looked for.
    tamed: usize,
    whole: Living,
}

impl Herds {
    /// How many animals are drawn, for the tests and the frame counter.
    pub fn count(&self) -> usize {
        self.drawn.values().map(|herd| herd.animals.len()).sum()
    }

    /// The animals within `cells` of `focus`: which, their species and where.
    pub(crate) fn within(
        &self,
        focus: &ViewFocus,
        cells: f32,
    ) -> Vec<(Wild, &MobId, (WorldCell, Vec2))> {
        let party = place_of(focus);
        let near = f64::from(cells * CELL_METRES);
        let mut found = Vec::new();
        for (&herd, drawn) in &self.drawn {
            for (animal, one) in drawn.animals.iter().enumerate() {
                if one.lost || one.gone || one.at.distance(party) > near {
                    continue;
                }
                let cell = cell_at(one.at);
                let offset = (one.at - middle_of(cell)).as_vec2() / CELL_METRES;
                let wild = Wild::OfHerd { herd, animal };
                found.push((wild, &drawn.herd.mob, (cell, offset)));
            }
        }
        found
    }
}

/// The ground as the herds read it in one frame.
struct Footing<'a> {
    ground: &'a Ground,
    stream: Option<&'a TerrainStream>,
    far: &'a FarTerrain,
    near: HashMap<ChunkCoord, Option<Neighbourhood>>,
}

impl Footing<'_> {
    /// The height of the ground at `place` as it is drawn, in metres, and
    /// whether an animal can stand there.
    fn at(&mut self, place: DVec2) -> (f32, bool) {
        let cell = cell_at(place);
        let coord = cell.chunk();
        let stream = self.stream.filter(|stream| stream.is_drawn(coord));
        let near = self
            .near
            .entry(coord)
            .or_insert_with(|| stream.and_then(|stream| stream.streamer.neighbourhood(coord)));
        match near {
            Some(near) => {
                let (x, y) = cell.in_chunk();
                let within = (place / f64::from(CELL_METRES)).fract().as_vec2();
                let height = surface_height(near, x as i32, y as i32, within.x, within.y);
                (height * STEP_HEIGHT, can_stand(near.centre().flags(x, y)))
            }
            None => (drawn_height(&self.ground.gen, self.far, cell), true),
        }
    }
}

/// A herd's middle in the world, in metres.
fn middle(herd: &Herd) -> DVec2 {
    let metres = f64::from(CELL_METRES) / f64::from(EIGHTHS);
    DVec2::new(herd.middle.0 as f64, herd.middle.1 as f64) * metres
}

impl Drawn {
    fn new(herd: Herd) -> Drawn {
        let from = middle(&herd);
        let metres = f64::from(CELL_METRES) / f64::from(EIGHTHS);
        let animals = herd
            .animals()
            .into_iter()
            .enumerate()
            .map(|(i, (x, y))| {
                let seed = (herd.key as u32) ^ (i as u32).wrapping_mul(0x85eb_ca77);
                let place = DVec2::new(x.into(), y.into()) * metres;
                // One in seven is a calf.
                let young = chance(seed, 1) < 0.14;
                let scale = if young {
                    0.5 + chance(seed, 2) * 0.2
                } else {
                    0.88 + chance(seed, 2) * 0.2
                };
                Animal {
                    place,
                    at: from + place,
                    heading: chance(seed, 3) * TAU,
                    speed: 0.0,
                    gait: chance(seed, 4) * TAU,
                    feeding: f32::from(chance(seed, 5) < 0.6),
                    seed,
                    scale,
                    runs: false,
                    whole: false,
                    height: 0.0,
                    read_at: DVec2::NAN,
                    lost: false,
                    gone: false,
                }
            })
            .collect();
        let def = mob(&herd.mob);
        let times = |of: fn(&MobDef) -> u32, usual: f32| def.map_or(1.0, |d| of(d) as f32 / usual);
        let runs = times(|def| def.combat_speed, 16.0);
        Drawn {
            middle: from,
            animals,
            fright: 0.0,
            manner: def.map_or(Manner::Tame, Manner::of),
            paces: [RUN * runs, TROT * runs, WALK * times(|def| def.walk, 8.0)],
            far: None,
            far_from: from,
            remade: f32::MAX,
            herd,
        }
    }

    /// The herd as the core has it now, its animals taken along when the clock
    /// has jumped.
    fn take_up(&mut self, herd: Herd) {
        let now = middle(&herd);
        if now.distance(self.middle) > JUMP {
            for animal in &mut self.animals {
                animal.at = now + animal.place;
                (animal.speed, animal.runs) = (0.0, false);
            }
            self.remade = f32::MAX;
        }
        self.middle = now;
        self.herd = herd;
    }

    /// `seconds` go by, `now` seconds into the watch, with the party at
    /// `party`.
    fn live(
        &mut self,
        (seconds, now): (f32, f32),
        spooked: bool,
        party: DVec2,
        footing: &mut Footing,
    ) {
        let mut ran = false;
        let shy_now = match self.manner {
            Manner::Tame => false,
            Manner::Calm => spooked,
            Manner::Shy => true,
        };
        let [run, trot, walk] = self.paces;
        let shy = SHY_WITHIN + FRIGHT_REACH * self.fright;
        for animal in &mut self.animals {
            let from_party = (animal.at - party).as_vec2();
            let away = from_party.length();
            if away > MINDED_WITHIN {
                // Too far to see it walk.
                animal.at = self.middle + animal.place;
                animal.runs = false;
                continue;
            }
            // It has a new spot to feed on every so often.
            let spell = 9.0 + chance(animal.seed, 6) * 16.0;
            let turn = (now / spell + chance(animal.seed, 7)) as u32;
            let round = chance(animal.seed, turn.wrapping_add(100)) * TAU;
            let spot = self.middle + animal.place + way_of(round).as_dvec2() * 1.6;
            let to_spot = (spot - animal.at).as_vec2();
            let far = to_spot.length();
            animal.runs = shy_now && away < if animal.runs { SAFE_AT } else { shy };
            let (way, pace) = if animal.runs {
                ran |= away < SHY_WITHIN;
                // Away from the party, each a little its own way.
                let bent = heading_of(from_party) + (chance(animal.seed, 8) - 0.5) * 0.9;
                (way_of(bent), run * (0.85 + chance(animal.seed, 9) * 0.3))
            } else if self.manner == Manner::Calm && !spooked && away < LOOKS_UP {
                // It stops and looks at whoever has come.
                (-from_party, 0.0)
            } else if shy_now && spot.distance(party) < f64::from(SAFE_AT) {
                // Its place is too near the party: it stands and watches.
                (-from_party, 0.0)
            } else if far > 14.0 {
                (to_spot, trot)
            } else if far > if animal.speed > 0.1 { 0.25 } else { 1.0 } {
                (to_spot, walk.min(far))
            } else {
                (Vec2::ZERO, 0.0)
            };
            let quick = 1.0 - (-seconds * if animal.runs { 4.0 } else { 2.0 }).exp();
            animal.speed += (pace - animal.speed) * quick;
            if way != Vec2::ZERO {
                let turn = heading_of(way) - animal.heading;
                let turn = (turn + PI).rem_euclid(TAU) - PI;
                animal.heading += turn * quick;
            }
            if animal.speed > 0.05 {
                let step = way_of(animal.heading) * animal.speed * seconds;
                let next = animal.at + step.as_dvec2();
                if footing.at(next).1 || animal.lost {
                    animal.at = next;
                } else {
                    // It turns along what stops it.
                    animal.heading += 2.5 * seconds.min(0.1) * 10.0;
                    animal.speed *= 0.5;
                }
                animal.gait += animal.speed * seconds * 3.4 / animal.scale;
            }
            let feeds = animal.speed < 0.3
                && way == Vec2::ZERO
                && chance(animal.seed, turn.wrapping_add(9_000)) < 0.72;
            let quick = 1.0 - (-seconds * 1.6).exp();
            animal.feeding += (f32::from(feeds) - animal.feeding) * quick;
        }
        self.fright = if ran {
            1.0
        } else {
            (self.fright - seconds / FRIGHT_SECONDS).max(0.0)
        };
    }

    /// Reads the ground under every animal that has moved.
    fn find_feet(&mut self, party: DVec2, footing: &mut Footing) {
        for animal in &mut self.animals {
            let far = animal.at.distance(party) as f32;
            let stale = if far < MINDED_WITHIN { 0.02 } else { 3.0 };
            if animal.read_at.distance(animal.at) < stale {
                continue;
            }
            let (height, stands) = footing.at(animal.at);
            (animal.height, animal.lost) = (height, !stands);
            animal.read_at = animal.at;
        }
    }

    /// The mesh of the animals that are not drawn whole, from its middle.
    fn far_mesh(&self, shape: &Shape, off: f32) -> Option<Mesh> {
        let mut drove = Drove::default();
        // A third as many, each as much larger as keeps the crowd as dark.
        let (every, larger) = if off > THIN_FROM { (3, 1.7) } else { (1, 1.0) };
        for (i, animal) in self.animals.iter().enumerate() {
            if animal.whole || animal.lost || animal.gone || i % every != 0 {
                continue;
            }
            let at = (animal.at - self.far_from).as_vec2();
            drove.add(
                shape,
                Vec3::new(at.x, animal.height, at.y),
                facing_rotation(animal.heading),
                animal.scale * larger,
                Pose::default(),
                SURFACE_ID_GROUND,
            );
        }
        (!drove.is_empty()).then(|| drove.mesh())
    }
}

/// The shapes of `mob` near and far, made once a season.
fn shapes_of<'a>(
    shapes: &'a mut BTreeMap<String, (Shape, Shape)>,
    def: &MobDef,
    palette: &Palette,
    season: Season,
) -> &'a (Shape, Shape) {
    shapes.entry(def.id.to_string()).or_insert_with(|| {
        let near = shape_of(def, palette, season).unwrap_or_default();
        let far = near.from_afar();
        (near, far)
    })
}

/// Finds the herds round the party, has them live, and draws them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_herds(
    mut commands: Commands,
    stage: Stage,
    view: GroundView,
    holders: ViewHolders,
    game: Option<Res<GameWorld>>,
    far: Option<Res<FarTerrain>>,
    mut herds: ResMut<Herds>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut placed: Query<&mut Transform>,
) {
    let on_map = holders.strategy.is_some_and(|s| s.active);
    let (Some(ground), Some(material), Some(origin), Some(focus), Some(game), Some(far)) = (
        view.ground,
        view.material,
        view.origin,
        view.focus,
        game,
        far,
    ) else {
        return;
    };
    let herds = &mut *herds;
    let season = Season::of_day(game.0.date.day_of_year);
    let stale = herds.season != Some(season) || herds.generation != ground.generation;
    if on_map || stage.is_aloft() || stale {
        for (_, herd) in std::mem::take(&mut herds.drawn) {
            if let Some(entity) = herd.far {
                commands.entity(entity).despawn();
            }
        }
        let none = || NotShadowCaster;
        herds.whole.show(
            &mut commands,
            &mut meshes,
            &material,
            None,
            Vec3::ZERO,
            none,
        );
        herds.looked = None;
        if stale {
            herds.shapes.clear();
            (herds.season, herds.generation) = (Some(season), ground.generation);
        }
        return;
    }
    let (origin, party) = (*origin, place_of(&focus));
    let seconds = stage.seconds();
    herds.seconds += seconds;
    herds.posed += seconds;
    // Searched for again now and then: a herd walks a few centimetres a second.
    let looked = herds.looked.map(|since| since + stage.time.delta_secs());
    herds.looked = looked;
    if looked.is_none_or(|since| since >= LOOKED_FOR_EVERY) {
        herds.looked = Some(0.0);
        let reach = (HERDS_SEEN / CELL_METRES) as i32;
        let minute = game.0.absolute_minute();
        let mut found: BTreeMap<u64, Herd> = herds_near(&ground.gen, minute, focus.cell, reach)
            .into_iter()
            .map(|herd| (herd.key, herd))
            .collect();
        herds.drawn.retain(|key, drawn| match found.remove(key) {
            Some(herd) => {
                drawn.take_up(herd);
                true
            }
            None => {
                if let Some(entity) = drawn.far {
                    commands.entity(entity).despawn();
                }
                false
            }
        });
        let new = found.into_iter().map(|(key, herd)| (key, Drawn::new(herd)));
        herds.drawn.extend(new);
    }
    if looked.is_none() || herds.looked == Some(0.0) || herds.tamed != game.0.tamed.len() {
        herds.tamed = game.0.tamed.len();
        for (&herd, drawn) in &mut herds.drawn {
            for (animal, one) in drawn.animals.iter_mut().enumerate() {
                let wild = Wild::OfHerd { herd, animal };
                one.gone = herds.tamed > 0 && game.0.has_tamed(wild.id());
            }
        }
    }

    let mut footing = Footing {
        ground: &ground,
        stream: view.stream.as_deref(),
        far: &far,
        near: HashMap::new(),
    };
    let fighting = game.0.fight.is_some();
    herds.spooked = if fighting {
        SPOOKED_SECONDS
    } else {
        (herds.spooked - seconds).max(0.0)
    };
    let mut full: Vec<(f32, u64, usize)> = Vec::new();
    let mut remade = false;
    for (&key, drawn) in &mut herds.drawn {
        let Some(def) = mob(&drawn.herd.mob) else {
            continue;
        };
        drawn.remade += stage.time.delta_secs();
        let off = drawn.middle.distance(party) as f32;
        if off < MINDED_WITHIN * 2.0 && !fighting {
            let spooked = herds.spooked > 0.0;
            drawn.live((seconds, herds.seconds), spooked, party, &mut footing);
        }
        let every = if off < MINDED_WITHIN * 2.0 {
            REMADE_EVERY.0
        } else {
            REMADE_EVERY.1
        };
        // One herd a frame, so that no frame pays for them all.
        if drawn.remade >= every && !remade {
            remade = true;
            drawn.remade = 0.0;
            drawn.find_feet(party, &mut footing);
            let mut near: Vec<(f32, usize)> = (drawn.animals.iter().enumerate())
                .map(|(i, animal)| (animal.at.distance(party) as f32, i))
                .filter(|&(off, _)| off < FULL_WITHIN)
                .collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            near.truncate(MOST_FULL);
            for animal in &mut drawn.animals {
                animal.whole = false;
            }
            for (_, i) in near {
                drawn.animals[i].whole = true;
            }
            drawn.far_from = drawn.middle;
            let shape = &shapes_of(&mut herds.shapes, def, &ground.palette, season).1;
            let mesh = drawn.far_mesh(shape, off);
            if let Some(old) = drawn.far.take() {
                commands.entity(old).despawn();
            }
            drawn.far = mesh.map(|mesh| {
                let at = in_scene(drawn.far_from, 0.0, origin);
                let parts = (
                    Mesh3d(meshes.add(mesh)),
                    MeshMaterial3d(material.0.clone()),
                    Transform::from_translation(at),
                    NotShadowCaster,
                    Name::new(format!("Herd: {}", def.name)),
                );
                commands.spawn(parts).id()
            });
        } else if let Some(mut transform) = drawn.far.and_then(|e| placed.get_mut(e).ok()) {
            let at = in_scene(drawn.far_from, 0.0, origin);
            transform.set_if_neq(Transform::from_translation(at));
        }
        full.extend(
            (drawn.animals.iter().enumerate())
                .filter(|(_, animal)| animal.whole)
                .map(|(i, animal)| (animal.at.distance(party) as f32, key, i)),
        );
    }

    if herds.posed < 1.0 / POSED_A_SECOND && !stage.is_held() && !remade {
        return;
    }
    herds.posed = 0.0;
    full.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut drove = Drove::default();
    for (n, (off, key, i)) in full.into_iter().enumerate() {
        if fighting && off < FIGHT_CLEAR {
            continue;
        }
        let Some(drawn) = herds.drawn.get_mut(&key) else {
            continue;
        };
        let Some(def) = mob(&drawn.herd.mob) else {
            continue;
        };
        let animal = &mut drawn.animals[i];
        let (height, stands) = footing.at(animal.at);
        (animal.height, animal.lost, animal.read_at) = (height, !stands, animal.at);
        if animal.lost || animal.gone {
            continue;
        }
        let (near, afar) = shapes_of(&mut herds.shapes, def, &ground.palette, season);
        let from = (animal.at - party).as_vec2();
        let going = (animal.speed / TROT).min(1.4);
        // A running animal bounds.
        let bound = (animal.speed / RUN).powi(2) * animal.gait.sin().abs() * 0.18;
        drove.add(
            if n < MOST_FULL { near } else { afar },
            Vec3::new(from.x, height + bound * animal.scale, from.y),
            facing_rotation(animal.heading),
            animal.scale,
            Pose {
                gait: animal.gait,
                going,
                feeding: animal.feeding,
            },
            SURFACE_ID_OBJECT_BASE + (n as u16 % CREATURE_IDS),
        );
    }
    let mesh = (!drove.is_empty()).then(|| drove.mesh());
    let at = in_scene(party, 0.0, origin);
    herds
        .whole
        .show(&mut commands, &mut meshes, &material, mesh, at, || {
            Name::new("Herd animals near by")
        });
}
