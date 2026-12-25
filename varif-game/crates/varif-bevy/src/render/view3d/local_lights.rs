//! The lights people make (Lighting System Spec, sections A3, B3 and B5,
//! step A4): the party's lantern, the campfire, the towns' torches and the
//! windows of houses with someone in.
//!
//! - **Which are lit.** The lantern, the torches and the windows from dusk to
//!   dawn ([`SkyLight::torches_lit`]), the campfire at any hour while the
//!   party is camped. None on the strategy map.
//! - **How they burn.** Each is one of Bevy's point lights, brightest at its
//!   heart and gone at its [`LightKind::reach`]. A fire jumps between three
//!   strengths twelve times a second ([`flicker`]) and never fades between
//!   them.
//! - **How many.** At most [`MAX_LOCAL_LIGHTS`], the nearest to the party,
//!   and always its own lantern and the nearest [`MAX_CAMPFIRES`] of its
//!   camp's fires ([`keep_nearest`]). The rest only glow ([`super::camp`]).
//!   One casts shadows: the nearest campfire, or else the lantern
//!   ([`shadow_caster`]).
//!
//! The effects pass draws the flames ([`super::effects`]) at the same places,
//! from [`LocalLights`]. Everything here only reads the world.

use bevy::camera::visibility::RenderLayers;
use bevy::ecs::system::SystemParam;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use varif_core::combat::{Side, Standing};
use varif_core::{ChunkCoord, PlaceId, SiteId, SiteKind, World as VarifWorld, WorldCell, WorldGen};

use super::effects::cell_height;
use super::ground::{cell_position, GroundOrigin, TerrainStream, ViewFocus};
use super::lighting::{linear, LightingDebug};
use super::params::{GroundView, ViewHolders};
use super::party_model::{facing_rotation, PartyModel};
use super::rig::{feet_height, feet_position, RigMode};
use super::sky_light::SkyLight;
use super::surface::{
    surface_material, PixelBase, PixelBaseUniform, SurfaceFinishes, SurfaceLighting,
    SurfaceMaterial, SurfaceObjectId, SurfacePaletteGpu,
};
use super::terrain_textures::SurfaceTexturesGpu;
use super::tactical::{painted, FighterShape};
use super::talk::Looking;
use super::terrain::CELL_METRES;
use super::town_kit::block_at;
use crate::game::GameWorld;
use crate::render::camera::WORLD_LAYER;
use crate::render::fight::FightScreen;
use crate::render::palette::Palette;
use crate::settings::{Settings, Shadows};

/// The glowing hearts' silhouette ID in the ID target, under the party's 510
/// (spec §3.4).
pub const SURFACE_ID_LIGHT: u16 = 509;

/// How often a flame changes its strength, in times a second: the clock of
/// the stepped animation, the flames and the twinkling stars.
pub const LIGHT_TICKS_PER_SECOND: f64 = 12.0;

/// The most local lights lit at once. PLACEHOLDER.
pub const MAX_LOCAL_LIGHTS: usize = 64;

/// The most campfires lit at once: those of 64 people. PLACEHOLDER.
pub const MAX_CAMPFIRES: usize = 8;

/// The side of each of the six faces of a local light's shadow map, in
/// texels. PLACEHOLDER.
pub const LOCAL_SHADOW_SIZE: usize = 512;

/// What a local light is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LightKind {
    /// The party's own light.
    Lantern,
    Campfire,
    Torch,
    Window,
}

impl LightKind {
    /// How far its light reaches, in metres. PLACEHOLDERs (spec A3).
    pub fn reach(self) -> f32 {
        match self {
            LightKind::Lantern => 3.0,
            LightKind::Campfire => 6.0,
            LightKind::Torch => 4.0,
            LightKind::Window => 2.0,
        }
    }

    /// Its strength in lumens, set by eye against the night's exposure rather
    /// than by what such a flame gives. PLACEHOLDERs.
    pub fn lumens(self) -> f32 {
        match self {
            LightKind::Lantern => 12_000.0,
            LightKind::Campfire => 60_000.0,
            LightKind::Torch => 25_000.0,
            LightKind::Window => 4_000.0,
        }
    }

    /// The palette colour of its heart, which is the colour of its light.
    pub fn colour(self) -> &'static str {
        match self {
            LightKind::Campfire => "Star Gold",
            _ => "Lamp Gold",
        }
    }

    /// The three strengths it jumps between, as shares of its lumens.
    /// PLACEHOLDERs.
    pub fn strengths(self) -> [f32; 3] {
        match self {
            LightKind::Lantern => [0.97, 1.0, 1.03],
            LightKind::Campfire => [0.85, 1.0, 1.15],
            LightKind::Torch => [0.9, 1.0, 1.1],
            LightKind::Window => [1.0; 3],
        }
    }

    /// The flame the effects pass draws at it, as its radius and height in
    /// metres. The lantern's is behind glass. PLACEHOLDERs.
    pub fn flame(self) -> Option<(f32, f32)> {
        match self {
            LightKind::Campfire => Some((0.5, 1.4)),
            LightKind::Torch => Some((0.15, 0.5)),
            LightKind::Lantern | LightKind::Window => None,
        }
    }

    /// The size of the glowing thing at its heart, in metres: the lantern's
    /// glass, a torch's head, a window's pane. PLACEHOLDERs.
    fn glow_size(self) -> Option<Vec3> {
        match self {
            LightKind::Lantern => Some(Vec3::new(0.14, 0.2, 0.14)),
            LightKind::Torch => Some(Vec3::new(0.12, 0.2, 0.12)),
            LightKind::Window => Some(Vec3::new(0.7, 0.8, 0.06)),
            LightKind::Campfire => None,
        }
    }

    /// Never dropped, however many lights there are.
    fn always_lit(self) -> bool {
        matches!(self, LightKind::Lantern | LightKind::Campfire)
    }
}

/// The light clock's tick at `seconds` of real time.
pub fn light_tick(seconds: f64) -> u64 {
    (seconds.max(0.0) * LIGHT_TICKS_PER_SECOND) as u64
}

/// How strong a light of `kind` burns at `tick`, as a share of its lumens:
/// one of its three [`LightKind::strengths`], the same for the same seed and
/// tick.
pub fn flicker(seed: u64, tick: u64, kind: LightKind) -> f32 {
    // SplitMix64's finaliser, over the seed and the tick.
    let mut h = seed ^ tick.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^= h >> 31;
    kind.strengths()[(h % 3) as usize]
}

/// Which light this is: the same one from frame to frame.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LightKey {
    pub kind: LightKind,
    /// The cell it was set on. The lantern moves, so its is always the same.
    pub cell: WorldCell,
}

impl LightKey {
    const LANTERN: LightKey = LightKey {
        kind: LightKind::Lantern,
        cell: WorldCell { x: 0, y: 0 },
    };

    /// Its flicker's seed.
    pub fn seed(self) -> u64 {
        (u64::from(self.cell.x as u32) << 32 | u64::from(self.cell.y as u32))
            .wrapping_mul(4)
            .wrapping_add(self.kind as u64)
    }
}

/// A lit light, from the floating origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalLight {
    pub key: LightKey,
    /// The ground under it, or for the lantern the feet of whoever has it.
    pub base: Vec3,
    /// Where its light comes from.
    pub at: Vec3,
    /// Which way it faces, clockwise from north in radians: a window, out of
    /// its house.
    pub heading: f32,
    /// Whether its glowing heart shows.
    pub glows: bool,
}

/// The lights lit this frame, the party's own first and then the nearest.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct LocalLights(pub Vec<LocalLight>);

impl LocalLights {
    /// Each flame's base, radius and height, in the same order.
    pub fn flames(&self) -> impl Iterator<Item = (Vec3, f32, f32)> + '_ {
        self.0.iter().filter_map(|light| {
            let (radius, height) = light.key.kind.flame()?;
            let base = match light.key.kind {
                LightKind::Campfire => light.base,
                _ => light.at,
            };
            Some((base, radius, height))
        })
    }
}

/// The [`MAX_LOCAL_LIGHTS`] of `lights` nearest to `from`, but always the
/// lantern and the nearest [`MAX_CAMPFIRES`] campfires, which come first.
pub fn keep_nearest(mut lights: Vec<LocalLight>, from: Vec3) -> Vec<LocalLight> {
    lights.sort_by(|a, b| {
        let rank = |l: &LocalLight| (!l.key.kind.always_lit(), l.at.distance_squared(from));
        let ((a_far, a_d), (b_far, b_d)) = (rank(a), rank(b));
        a_far
            .cmp(&b_far)
            .then(a_d.total_cmp(&b_d))
            .then(a.key.cmp(&b.key))
    });
    // Two sites can share a wall.
    lights.dedup_by_key(|light| light.key);
    let mut campfires = 0;
    lights.retain(|light| {
        campfires += usize::from(light.key.kind == LightKind::Campfire);
        light.key.kind != LightKind::Campfire || campfires <= MAX_CAMPFIRES
    });
    lights.truncate(MAX_LOCAL_LIGHTS);
    lights
}

/// The one light of `lights` that casts shadows: the campfire, or else the
/// lantern.
pub fn shadow_caster(lights: &[LocalLight]) -> Option<LightKey> {
    let first = |kind| lights.iter().map(|l| l.key).find(|key| key.kind == kind);
    first(LightKind::Campfire).or_else(|| first(LightKind::Lantern))
}

/// How high the light of each kind is above the ground, in metres.
/// PLACEHOLDERs.
pub const LANTERN_LIFT: f32 = 1.1;
pub const CAMPFIRE_LIFT: f32 = 0.6;
pub const TORCH_LIFT: f32 = 2.0;
pub const WINDOW_LIFT: f32 = 1.6;

/// Where the lantern is held, in metres to the right of whoever has it and
/// before them: clear of the stand-in's body. PLACEHOLDER.
pub const LANTERN_HELD: Vec2 = Vec2::new(0.45, 0.35);

/// How far out from its pane a window's light comes from, in metres, so that
/// it falls on the wall and the ground before it. PLACEHOLDER.
pub const WINDOW_OUT: f32 = 0.6;

/// How far from a site a wall for its lights is looked for, in cells.
/// PLACEHOLDER.
pub const WALL_SEARCH: i32 = 8;

/// How far to either side of the middle of its wall a window and the torch
/// beside it are, in metres. PLACEHOLDERs.
pub const WINDOW_ASIDE: f32 = -0.35;
pub const TORCH_ASIDE: f32 = 0.7;

/// How far a torch stands out from its wall, in metres. PLACEHOLDER.
pub const TORCH_OUT: f32 = 0.3;

/// A stretch of wall a light can hang on, by the open cell before it and the
/// way it faces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WallSpot {
    pub cell: WorldCell,
    /// The way out from the wall, in cells (x east, y south).
    pub out: (i32, i32),
}

/// Where every town of a world can have a light.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TownLights {
    /// One torch on the wall nearest each site that has one.
    pub torches: Vec<WallSpot>,
    /// One window for each site with a roof.
    pub windows: Vec<(PlaceId, SiteId, WallSpot)>,
}

/// Whether a site of `kind` is a house someone can be at home in. ASSUMPTION:
/// a gate has a gatehouse, where the gate's people sleep; a market or a
/// landmark is out of doors.
pub fn has_a_roof(kind: SiteKind) -> bool {
    !matches!(kind, SiteKind::Market | SiteKind::Landmark)
}

/// The wall nearest to `site`, within [`WALL_SEARCH`] cells, that stands
/// beside an open cell.
pub fn wall_near(gen: &WorldGen, site: WorldCell) -> Option<WallSpot> {
    let mut near: Vec<(i32, i32)> = (-WALL_SEARCH..=WALL_SEARCH)
        .flat_map(|y| (-WALL_SEARCH..=WALL_SEARCH).map(move |x| (x, y)))
        .collect();
    near.sort_by_key(|&(x, y)| (x * x + y * y, y, x));
    near.into_iter().find_map(|(x, y)| {
        let cell = site.offset(x, y);
        if gen.stamps.footprint(cell)?.walkable_at(cell) != Some(true) {
            return None;
        }
        [(0, -1), (1, 0), (0, 1), (-1, 0)]
            .into_iter()
            .find(|&(dx, dy)| block_at(gen, cell.offset(dx, dy)).is_some())
            .map(|(dx, dy)| WallSpot {
                cell,
                out: (-dx, -dy),
            })
    })
}

/// Where the towns of `world` on the ground of `gen` can have a light.
pub fn town_lights(world: &VarifWorld, gen: &WorldGen) -> TownLights {
    let mut lights = TownLights::default();
    for stamp in &gen.stamps.stamps {
        let place = world.find_place(&stamp.place);
        let sites = place.and_then(|id| world.place(id)).map(|p| &p.sites);
        for (key, &spot) in &stamp.sites {
            let cell = stamp.world_cell(spot);
            let Some(wall) = wall_near(gen, cell) else {
                continue;
            };
            lights.torches.push(wall);
            let site = sites.and_then(|sites| {
                let index = sites.iter().position(|s| &s.key == key)?;
                has_a_roof(sites[index].kind).then_some(SiteId(index as u32))
            });
            if let (Some(place), Some(site)) = (place, site) {
                lights.windows.push((place, site, wall));
            }
        }
    }
    lights
}

/// The sites with someone at them now, going by everyone's schedule. The
/// party's own do not count.
pub fn sites_with_someone_in(world: &VarifWorld) -> BTreeSet<(PlaceId, SiteId)> {
    world
        .people
        .iter()
        .filter(|person| !person.in_party && !person.dead && person.captive.is_none())
        .filter_map(|person| {
            let (place, site) = world.current_site_of(person)?;
            Some((place, site?))
        })
        .collect()
}

/// Where a campfire is laid for a party camped at `party`: the nearest open
/// ground two cells off, north-east first, so nobody stands in it.
pub fn campfire_cell(party: WorldCell, open: impl Fn(WorldCell) -> bool) -> WorldCell {
    [
        (1, -2),
        (2, -1),
        (-1, -2),
        (2, 1),
        (-2, -1),
        (1, 2),
        (-2, 1),
        (-1, 2),
    ]
    .into_iter()
    .map(|(x, y)| party.offset(x, y))
    .find(|&cell| open(cell))
    .unwrap_or(party.offset(1, -2))
}

fn open_ground(stream: &TerrainStream, cell: WorldCell) -> bool {
    let (x, y) = cell.in_chunk();
    stream
        .streamer
        .chunk(cell.chunk())
        .is_some_and(|chunk| chunk.walkable(x, y))
}

/// What [`choose_local_lights`] keeps from frame to frame.
#[derive(Default)]
pub(crate) struct Kept {
    /// The world the towns' lights are for.
    generation: Option<u32>,
    towns: TownLights,
    someone_in: BTreeSet<(PlaceId, SiteId)>,
    /// Where the fires of the camp now pitched were laid.
    campfires: Vec<WorldCell>,
}

/// Who is out with the lantern: the party's stand-in, or in a fight the
/// first of the party still standing.
#[derive(SystemParam)]
pub(crate) struct LanternBearer<'w, 's> {
    model: Query<'w, 's, &'static Transform, (With<PartyModel>, Without<FighterShape>)>,
    fighters: Query<'w, 's, (&'static FighterShape, &'static Transform)>,
    screen: Option<Res<'w, FightScreen>>,
    looking: Looking<'w>,
}

impl LanternBearer<'_, '_> {
    /// The lantern, held by whoever has it, or by the party at `focus`.
    fn lantern(
        &self,
        fighting: bool,
        focus: &ViewFocus,
        stream: &TerrainStream,
        origin: GroundOrigin,
    ) -> Option<LocalLight> {
        let bearer = if fighting { self.fighter() } else { None };
        let (rig, _) = self.looking.look();
        let first_person = rig.mode == RigMode::FirstPerson;
        let (base, turned) = match bearer {
            Some(base) => (base, Quat::IDENTITY),
            None => {
                let height =
                    feet_height(stream, focus).or_else(|| cell_height(stream, focus.cell))?;
                let turned = if first_person {
                    facing_rotation(rig.yaw.to_radians())
                } else {
                    self.model
                        .iter()
                        .next()
                        .map_or(Quat::IDENTITY, |t| t.rotation)
                };
                (feet_position(focus, height, origin), turned)
            }
        };
        let held = Vec3::new(LANTERN_HELD.x, LANTERN_LIFT, -LANTERN_HELD.y);
        Some(LocalLight {
            key: LightKey::LANTERN,
            base,
            at: base + turned * held,
            heading: 0.0,
            glows: bearer.is_some() || !first_person,
        })
    }

    /// The feet of the first of the party still standing in the fight.
    fn fighter(&self) -> Option<Vec3> {
        let board = self.screen.as_ref()?.board.as_ref()?;
        let bearer = board
            .tokens
            .values()
            .find(|t| t.side == Side::PARTY && t.standing == Standing::Up)?;
        self.fighters
            .iter()
            .find(|(shape, _)| shape.0 == bearer.key)
            .map(|(_, at)| at.translation - Vec3::Y * super::tactical::CAPSULE_HEIGHT / 2.0)
    }
}

/// Works out which lights are lit, and where.
pub(crate) fn choose_local_lights(
    ground: GroundView,
    holders: ViewHolders,
    bearer: LanternBearer,
    world: Option<Res<GameWorld>>,
    sky: Option<Res<SkyLight>>,
    mut lights: ResMut<LocalLights>,
    mut kept: Local<Kept>,
) {
    let on_map = holders.strategy.is_some_and(|s| s.active);
    let fighting = holders.tactical.is_some_and(|view| view.engaged());
    let wanted = match (ground, &world, &sky) {
        (
            GroundView {
                ground: Some(ground),
                origin: Some(origin),
                stream: Some(stream),
                focus: Some(focus),
                ..
            },
            Some(world),
            Some(sky),
        ) => {
            if kept.generation != Some(ground.generation) {
                *kept = Kept {
                    generation: Some(ground.generation),
                    towns: town_lights(&world.0, &ground.gen),
                    someone_in: sites_with_someone_in(&world.0),
                    campfires: Vec::new(),
                };
            } else if world.is_changed() {
                kept.someone_in = sites_with_someone_in(&world.0);
            }
            if !world.0.camped || world.0.rough_halt {
                kept.campfires.clear();
                // Only those who stayed keep the fires in.
                if !world.0.camp_people().is_empty() {
                    let left = world.0.camp_left_standing();
                    let fires = left.iter().flat_map(|camp| &camp.fires);
                    kept.campfires.extend(fires.map(|fire| fire.at));
                }
            } else if let Some(camp) = &world.0.camp {
                kept.campfires.clear();
                kept.campfires.extend(camp.fires.iter().map(|fire| fire.at));
            } else if kept.campfires.is_empty()
                && stream.streamer.chunk(focus.cell.chunk()).is_some()
            {
                let laid = campfire_cell(focus.cell, |c| open_ground(&stream, c));
                kept.campfires.push(laid);
            }
            if on_map {
                Vec::new()
            } else {
                let party_at = feet_position(&focus, 0.0, *origin)
                    .with_y(cell_height(&stream, focus.cell).unwrap_or(0.0));
                let mut all = Vec::new();
                if sky.torches_lit {
                    all.extend(bearer.lantern(fighting, &focus, &stream, *origin));
                    all.extend(kept.town_lights_near(&stream, *origin));
                }
                all.extend(kept.campfires.iter().filter_map(|&cell| {
                    standing_light(LightKind::Campfire, cell, CAMPFIRE_LIFT, &stream, *origin)
                }));
                keep_nearest(all, party_at)
            }
        }
        _ => Vec::new(),
    };
    lights.set_if_neq(LocalLights(wanted));
}

/// A light of `kind` standing `lift` metres over the middle of `cell`, if the
/// ground there is loaded.
fn standing_light(
    kind: LightKind,
    cell: WorldCell,
    lift: f32,
    stream: &TerrainStream,
    origin: GroundOrigin,
) -> Option<LocalLight> {
    let base = cell_position(cell, 0.0, origin).with_y(cell_height(stream, cell)?);
    Some(LocalLight {
        key: LightKey { kind, cell },
        base,
        at: base + Vec3::Y * lift,
        heading: 0.0,
        glows: true,
    })
}

/// A light of `kind` on `wall`, `lift` metres up, `aside` metres along it
/// from its middle and `from_wall` metres out from it.
fn wall_light(
    kind: LightKind,
    wall: WallSpot,
    [aside, lift, from_wall]: [f32; 3],
    stream: &TerrainStream,
    origin: GroundOrigin,
) -> Option<LocalLight> {
    let light = standing_light(kind, wall.cell, lift, stream, origin)?;
    let out = Vec3::new(wall.out.0 as f32, 0.0, wall.out.1 as f32);
    let along = Vec3::new(-out.z, 0.0, out.x);
    Some(LocalLight {
        // From the middle of the cell back to the wall, then out.
        at: light.at - out * (CELL_METRES / 2.0 - from_wall) + along * aside,
        heading: out.x.atan2(-out.z),
        ..light
    })
}

impl Kept {
    /// The torches and lit windows on the loaded ground.
    fn town_lights_near(&self, stream: &TerrainStream, origin: GroundOrigin) -> Vec<LocalLight> {
        let torches = self.towns.torches.iter().filter_map(|&wall| {
            let hung = [TORCH_ASIDE, TORCH_LIFT, TORCH_OUT];
            wall_light(LightKind::Torch, wall, hung, stream, origin)
        });
        let windows = self
            .towns
            .windows
            .iter()
            .filter(|(place, site, _)| self.someone_in.contains(&(*place, *site)))
            .filter_map(|&(.., wall)| {
                let set = [WINDOW_ASIDE, WINDOW_LIFT, WINDOW_OUT];
                wall_light(LightKind::Window, wall, set, stream, origin)
            });
        torches.chain(windows).collect()
    }
}

/// How brightly a light's glowing heart shines, as a share of its colour.
/// Over 1, it blooms. PLACEHOLDERs.
const HEART_GLOW: f32 = 3.0;
const PANE_GLOW: f32 = 1.2;

/// The glowing hearts' meshes and their two materials.
#[derive(Resource)]
pub(crate) struct Glow {
    meshes: BTreeMap<LightKind, Handle<Mesh>>,
    heart: Handle<SurfaceMaterial>,
    pane: Handle<SurfaceMaterial>,
    colours: BTreeMap<LightKind, Color>,
}

/// What [`Glow`] is made of.
#[derive(SystemParam)]
pub(crate) struct GlowAssets<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<SurfaceMaterial>>,
    images: ResMut<'w, Assets<Image>>,
    palette_gpu: Option<Res<'w, SurfacePaletteGpu>>,
    textures_gpu: Option<Res<'w, SurfaceTexturesGpu>>,
    glow: Option<Res<'w, Glow>>,
    debug: Res<'w, LightingDebug>,
}

impl Glow {
    /// What a fire's embers are made of, and dimmer, the lines of an outline.
    pub fn embers(&self) -> &Handle<SurfaceMaterial> {
        &self.heart
    }

    pub fn lines(&self) -> &Handle<SurfaceMaterial> {
        &self.pane
    }
}

impl GlowAssets<'_> {
    fn make(&mut self) -> Option<Glow> {
        let ramps = self.palette_gpu.as_ref()?.ramps.clone();
        let palette = Palette::bundled();
        let rgb = |name| palette.swatches[usize::from(palette.swatch(name))].rgb;
        let kinds = [
            LightKind::Lantern,
            LightKind::Campfire,
            LightKind::Torch,
            LightKind::Window,
        ];
        let fallback_textures;
        let textures = match self.textures_gpu.as_deref() {
            Some(gpu) => gpu,
            None => {
                fallback_textures = SurfaceTexturesGpu::fallback(&mut self.images);
                &fallback_textures
            }
        };
        let mut material = |glow: f32| {
            let mut made = surface_material(PixelBase::new(
                PixelBaseUniform::from_lighting(
                    &SurfaceLighting::default(),
                    ChunkCoord::new(0, 0),
                    &SurfaceFinishes::default(),
                ),
                ramps.clone(),
                textures,
            ));
            let c = linear(rgb("Lamp Gold")) * glow;
            made.base.emissive = LinearRgba::rgb(c.x, c.y, c.z);
            self.materials.add(made)
        };
        Some(Glow {
            heart: material(HEART_GLOW),
            pane: material(PANE_GLOW),
            meshes: kinds
                .into_iter()
                .filter_map(|kind| {
                    let body = Cuboid::from_size(kind.glow_size()?).mesh().build();
                    let body = painted(body, &palette, palette.swatch(kind.colour()));
                    Some((kind, self.meshes.add(body)))
                })
                .collect(),
            colours: kinds
                .into_iter()
                .map(|kind| {
                    let [r, g, b] = rgb(kind.colour());
                    (kind, Color::srgb_u8(r, g, b))
                })
                .collect(),
        })
    }
}

/// Lights Bevy's point lights to match [`LocalLights`]: one entity for each,
/// kept for as long as it is lit.
pub(crate) fn light_local_lights(
    mut commands: Commands,
    lights: Res<LocalLights>,
    settings: Res<Settings>,
    time: Res<Time>,
    mut assets: GlowAssets,
    mut lit: Query<(Entity, &LightKey, &mut PointLight, &mut Transform)>,
) {
    if assets.glow.is_none() {
        if let Some(glow) = assets.make() {
            commands.insert_resource(glow);
        }
        return;
    }
    let Some(glow) = assets.glow.as_ref() else {
        return;
    };
    if assets.debug.is_changed() {
        for handle in [&glow.heart, &glow.pane] {
            if let Some(mut material) = assets.materials.get_mut(handle) {
                let uniform = material.extension.uniform;
                material.extension.uniform = uniform.with_debug(*assets.debug);
            }
        }
    }
    let tick = light_tick(time.elapsed_secs_f64());
    let shadowed = shadow_caster(&lights.0).filter(|_| settings.graphics().shadows != Shadows::Off);
    let mut wanted: BTreeMap<LightKey, &LocalLight> =
        lights.0.iter().map(|light| (light.key, light)).collect();
    let burning = |light: &LocalLight| {
        light.key.kind.lumens() * flicker(light.key.seed(), tick, light.key.kind)
    };
    let placed = |light: &LocalLight| {
        Transform::from_translation(light.at).with_rotation(facing_rotation(light.heading))
    };
    for (entity, key, mut point, mut transform) in &mut lit {
        let Some(light) = wanted.remove(key) else {
            commands.entity(entity).despawn();
            continue;
        };
        let (intensity, shadows) = (burning(light), shadowed == Some(*key));
        if point.intensity != intensity || point.shadow_maps_enabled != shadows {
            point.intensity = intensity;
            point.shadow_maps_enabled = shadows;
        }
        transform.set_if_neq(placed(light));
    }
    for (key, light) in wanted {
        let mut entity = commands.spawn((
            PointLight {
                color: glow.colours[&key.kind],
                intensity: burning(light),
                range: key.kind.reach(),
                shadow_maps_enabled: shadowed == Some(key),
                ..default()
            },
            placed(light),
            RenderLayers::layer(WORLD_LAYER),
            key,
            Name::new(format!("{:?}", key.kind)),
        ));
        let Some(mesh) = glow.meshes.get(&key.kind) else {
            continue;
        };
        let (material, back) = match key.kind {
            LightKind::Window => (&glow.pane, WINDOW_OUT),
            _ => (&glow.heart, 0.0),
        };
        entity.with_child((
            Mesh3d(mesh.clone()),
            MeshMaterial3d(material.clone()),
            Transform::from_translation(Vec3::Z * back),
            SurfaceObjectId(SURFACE_ID_LIGHT),
            // The light is inside it.
            NotShadowCaster,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::super::ground::tests::slice_ground;
    use super::super::strategy::StrategyView;
    use super::super::tests::{stream_in, view3d_app};
    use super::*;
    use crate::game::testing::first_leg;
    use crate::InsertWorld;

    const KINDS: [LightKind; 4] = [
        LightKind::Lantern,
        LightKind::Campfire,
        LightKind::Torch,
        LightKind::Window,
    ];

    fn light(kind: LightKind, x: i32) -> LocalLight {
        let at = Vec3::X * x as f32;
        LocalLight {
            key: LightKey {
                kind,
                cell: WorldCell::new(x, 0),
            },
            base: at,
            at,
            heading: 0.0,
            glows: true,
        }
    }

    fn kinds(lights: &[LocalLight]) -> BTreeSet<LightKind> {
        lights.iter().map(|l| l.key.kind).collect()
    }

    /// A flame has the same strength for the same seed and tick, only ever
    /// one of its three, and each of them in turn; a window is steady.
    #[test]
    fn a_flame_jumps_between_three_strengths() {
        for kind in KINDS {
            let mut seen = BTreeSet::new();
            for tick in 0..200 {
                let strength = flicker(7, tick, kind);
                assert_eq!(strength, flicker(7, tick, kind));
                assert!(kind.strengths().contains(&strength), "{kind:?} {strength}");
                seen.insert(strength.to_bits());
            }
            let steady = kind == LightKind::Window;
            assert_eq!(seen.len(), if steady { 1 } else { 3 }, "{kind:?}");
        }
        let differs = (0..50)
            .any(|t| flicker(1, t, LightKind::Campfire) != flicker(2, t, LightKind::Campfire));
        assert!(differs, "two fires do not beat together");
        assert_eq!([0.0, 0.08, 0.09, 1.0].map(light_tick), [0, 0, 1, 12]);
    }

    /// Past the cap the farthest are dropped, but never the party's own.
    #[test]
    fn the_cap_drops_the_farthest_but_keeps_the_lantern_and_the_campfire() {
        let mut all: Vec<LocalLight> = (1..=100).map(|x| light(LightKind::Torch, x)).collect();
        all.push(light(LightKind::Lantern, 5_000));
        all.push(light(LightKind::Campfire, 9_000));
        let kept = keep_nearest(all, Vec3::ZERO);
        assert_eq!(kept.len(), MAX_LOCAL_LIGHTS);
        assert_eq!(kept[0].key.kind, LightKind::Lantern);
        assert_eq!(kept[1].key.kind, LightKind::Campfire);
        let farthest = kept.iter().skip(2).map(|l| l.key.cell.x).max();
        assert_eq!(farthest, Some(MAX_LOCAL_LIGHTS as i32 - 2));
    }

    /// Of a big camp's fires the nearest are lit, and the nearest casts the
    /// shadows.
    #[test]
    fn the_nearest_campfires_are_lit() {
        let fires = (1..=25).map(|x| light(LightKind::Campfire, x)).collect();
        let kept = keep_nearest(fires, Vec3::X * 25.0);
        let lit: BTreeSet<i32> = kept.iter().map(|l| l.key.cell.x).collect();
        assert_eq!(lit, (26 - MAX_CAMPFIRES as i32..=25).collect());
        assert_eq!(shadow_caster(&kept).map(|key| key.cell.x), Some(25));
    }

    /// Every town has torches, and only a site with a roof a window,
    /// which looks from a wall onto open ground.
    #[test]
    fn windows_look_out_of_walls_onto_open_ground() {
        let (world, gen) = (first_leg(), slice_ground());
        let towns = town_lights(&world, &gen);
        assert!(!towns.torches.is_empty() && !towns.windows.is_empty());
        for (place, site, window) in &towns.windows {
            let site = &world.place(*place).unwrap().sites[site.0 as usize];
            assert!(has_a_roof(site.kind), "{}", site.key);
            let stamp = gen.stamps.footprint(window.cell).unwrap();
            assert_eq!(stamp.walkable_at(window.cell), Some(true));
            let (x, y) = window.out;
            assert!(block_at(&gen, window.cell.offset(-x, -y)).is_some());
        }
    }

    /// The fire is laid beside the party, on open ground when there is any.
    #[test]
    fn the_campfire_is_laid_on_open_ground_beside_the_party() {
        let party = WorldCell::new(10, 10);
        assert_eq!(campfire_cell(party, |_| true), party.offset(1, -2));
        assert_eq!(campfire_cell(party, |c| c.y > 11), party.offset(1, 2));
        assert_ne!(campfire_cell(party, |_| false), party);
    }

    /// The first leg, with somebody at the inn of the party's town at all
    /// hours.
    fn someone_at_the_inn() -> VarifWorld {
        let mut world = first_leg();
        let town = world.party_at;
        let sites = &world.place(town).unwrap().sites;
        let inn = sites.iter().position(|s| s.kind == SiteKind::Inn).unwrap();
        let person = world.people.iter_mut().find(|p| !p.in_party).unwrap();
        (person.at, person.site) = (town, Some(SiteId(inn as u32)));
        person.schedule = default();
        world
    }

    /// The lights in the scene, and the one that casts shadows.
    fn lit(app: &mut App) -> (BTreeSet<LightKind>, Vec<LightKind>) {
        // A change of the world shows in the lights at the next frame.
        for _ in 0..3 {
            app.update();
        }
        let world = app.world_mut();
        let lights: Vec<_> = world
            .query::<(&LightKey, &PointLight)>()
            .iter(world)
            .map(|(key, light)| (key.kind, *light))
            .collect();
        for (kind, light) in &lights {
            assert_eq!(light.range, kind.reach());
            assert!(light.intensity > 0.0);
        }
        (
            lights.iter().map(|(kind, _)| *kind).collect(),
            lights
                .iter()
                .filter(|(_, light)| light.shadow_maps_enabled)
                .map(|(kind, _)| *kind)
                .collect(),
        )
    }

    fn at_hour(app: &mut App, hour: u32) {
        app.world_mut().resource_mut::<GameWorld>().0.hour = hour;
    }

    /// The lantern is out at noon, lit at midnight and casts the one shadow,
    /// until the party camps and the shadow is the campfire's. The strategy
    /// map has none of them, and the view writes nothing back.
    #[test]
    fn the_lantern_burns_by_night_and_the_campfire_takes_its_shadow() {
        let mut world = someone_at_the_inn();
        world.hour = 12;
        let mut app = view3d_app(1280, 720);
        app.insert_world(world);
        stream_in(&mut app);
        let (kinds_lit, shadows) = lit(&mut app);
        assert!(kinds_lit.is_empty() && shadows.is_empty(), "{kinds_lit:?}");

        at_hour(&mut app, 0);
        let (kinds_lit, shadows) = lit(&mut app);
        for kind in [LightKind::Lantern, LightKind::Torch, LightKind::Window] {
            assert!(kinds_lit.contains(&kind), "{kind:?} is lit at midnight");
        }
        assert_eq!(shadows, [LightKind::Lantern]);
        let flames = app
            .world()
            .resource::<super::super::effects::EffectsFrame>()
            .fires
            .len();
        assert!((1..=super::super::effects::MAX_FIRES).contains(&flames));

        app.world_mut().resource_mut::<GameWorld>().0.camped = true;
        let camped = app.world().resource::<GameWorld>().0.clone();
        let (kinds_lit, shadows) = lit(&mut app);
        assert!(kinds_lit.contains(&LightKind::Lantern));
        assert_eq!(shadows, [LightKind::Campfire]);
        assert_eq!(app.world().resource::<GameWorld>().0, camped);

        // By day the campfire burns on alone; packing up puts it out.
        at_hour(&mut app, 12);
        let (kinds_lit, shadows) = lit(&mut app);
        assert_eq!(kinds_lit, BTreeSet::from([LightKind::Campfire]));
        assert_eq!(shadows, [LightKind::Campfire]);
        app.world_mut().resource_mut::<GameWorld>().0.camped = false;
        assert!(lit(&mut app).0.is_empty());

        at_hour(&mut app, 0);
        assert!(!lit(&mut app).0.is_empty());
        app.world_mut().resource_mut::<StrategyView>().manual_open = true;
        let (kinds_lit, _) = lit(&mut app);
        assert!(app.world().resource::<StrategyView>().active);
        assert!(kinds_lit.is_empty(), "no lights on the map: {kinds_lit:?}");
    }

    /// A window is lit only while someone's schedule has them at its site.
    #[test]
    fn a_window_is_lit_only_where_someone_is_in() {
        let mut world = someone_at_the_inn();
        world.hour = 0;
        let mut app = view3d_app(1280, 720);
        app.insert_world(world);
        stream_in(&mut app);
        assert!(lit(&mut app).0.contains(&LightKind::Window));
        for person in &mut app.world_mut().resource_mut::<GameWorld>().0.people {
            person.dead = true;
        }
        let (kinds_lit, _) = lit(&mut app);
        assert!(!kinds_lit.contains(&LightKind::Window));
        assert!(kinds_lit.contains(&LightKind::Torch));
        let lights = app.world().resource::<LocalLights>().clone();
        assert_eq!(kinds(&lights.0), kinds_lit);
    }
}
