//! Grass that stands up and sways, round the camera (Casimir, 31 Dec 2026: "I
//! want grass to have more volume to it", something lightweight for swaying
//! grass).
//!
//! - **What grows where** is `data/render/greenery.ron`: so many blades a
//!   square metre, how tall, how much of the ground, and which palette colours,
//!   by biome. Only the view knows it, so walking through it costs nothing.
//! - **Tiles.** Blades are built [`TILE_CELLS`] cells square on background
//!   tasks, as children of the chunk they stand on, so they move with the
//!   floating origin, hide and go with it.
//! - **Layers.** Every blade has a distance past which it is gone. A tile's
//!   blades are cut into [`LAYERS`] meshes by it, and one is built only where
//!   some of its blades show: full thickness underfoot, thinning out to the
//!   reach ([`crate::settings::Graphics::grass`]) with no edge to see.
//! - **The wind** is the hour's weather: its way and its force. The graphics
//!   card bends the blades (`sway.wesl`), so nothing is built again as they
//!   move. Gusts run over the ground downwind.
//! - **No flicker.** A blade turns its flat side to the eye, and is never
//!   thinner than about a canvas pixel; it sinks into the ground before it is
//!   gone. While the clock is held for a capture, the wind holds its breath.
//!
//! PLACEHOLDER: every distance and size here.

use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::ecs::system::SystemParam;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef};
use bevy::pbr::{
    ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline,
    MaterialPlugin,
};
use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::{
    AsBindGroup, PrimitiveTopology, RenderPipelineDescriptor, ShaderType,
    SpecializedMeshPipelineError, VertexFormat,
};
use bevy::shader::ShaderRef;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use varif_core::chunk::{BLOCKED, BRIDGE, CLIFF, ROAD, STAIRS, STAMP, WATER};
use varif_core::{
    parse_greenery, BiomeTable, ChunkCoord, Grass, Greenery, Weather, WorldCell, CHUNK_SIZE,
};

use super::ground::{Ground, GroundOrigin, TerrainMaterial, TerrainStream};
use super::sky_light::SkyLight;
use super::strategy::StrategyView;
use super::surface::{
    hash_u32, pack_surface_vertex, surface_material, PixelBase, PixelBaseUniform, SurfaceMaterial,
    PIXEL_RADIANS, SURFACE_ID_GROUND, SURFACE_SHADER_PATH,
};
use super::terrain::{surface_height, Neighbourhood, CELL_METRES, CHUNK_METRES, STEP_HEIGHT};
use crate::game::clock::ClockHeld;
use crate::render::camera::WorldCamera;
use crate::render::palette::Palette;
use crate::settings::Settings;

/// The greenery file, built in so the browser has it too.
const GREENERY_RON: &str = include_str!("../../../../../data/render/greenery.ron");

/// Embedded path of the grass's vertex shader.
pub const GRASS_SHADER_PATH: &str = "varif_bevy/view3d/grass.wesl";

/// Its source: the corners, then what bends a blade.
const GRASS_SHADER_SOURCE: &str = concat!(include_str!("grass.wesl"), include_str!("sway.wesl"));

/// The farthest grass can be set to reach, in metres.
pub const GRASS_REACH: i32 = 60;

/// The side of a tile of grass, in cells: 16 m.
const TILE_CELLS: i32 = 8;

/// Tiles along a chunk's side.
const TILES: i32 = CHUNK_SIZE / TILE_CELLS;

/// The meshes a tile is cut into, by how far off their blades go.
const LAYERS: u8 = 4;

/// The layers whose blades are near enough for their bend to show, and have a
/// joint for it.
const JOINTED: u8 = 2;

/// The nearest blades to go do so this share of the reach off, as
/// `FIRST_TO_GO` in `sway.wesl`.
const FIRST_TO_GO: f32 = 0.22;

/// How much farther off than it is built a layer is kept, in metres, so that
/// walking to and fro builds nothing.
const KEPT_PAST: f32 = 6.0;

/// Tiles being built at once.
const IN_FLIGHT: usize = 8;

/// The most a cell's corners may differ in height and still hold grass, in
/// steps: past it the ground is drawn as a slope of rock.
const STEEPEST: f32 = 1.5;

/// How big the bare patches and the patches of one colour are, in metres.
const BARE_METRES: f32 = 3.5;
const COLOUR_METRES: f32 = 7.0;

/// How far a blade may reach past its tile's box, in metres.
const LEAN: f32 = 1.0;

/// A corner of a blade beside where it stands still: how far to its side, in
/// half widths, how high over its foot, and two draws of the blade's own.
pub const ATTRIBUTE_BLADE: MeshVertexAttribute =
    MeshVertexAttribute::new("Blade", 0x5a_1c_e0_01, VertexFormat::Float32x4);

/// The eye and the wind, as `GrassWind` in `sway.wesl`.
#[derive(Resource, ExtractResource, Clone, Copy, Debug, Default, PartialEq, ShaderType)]
#[extract_app(bevy::render::RenderApp)]
pub struct GrassWind {
    /// xyz: the eye; w: the angle a canvas pixel covers, in radians.
    pub eye: Vec4,
    /// xy: how far the tip of a blade a metre tall is pushed, east and south;
    /// z: how far it shivers; w: how far off the grass reaches, in metres.
    pub push: Vec4,
    /// Where the two gusts and the shiver are in their waves, in radians.
    pub phases: Vec4,
    /// xy: the floating origin, in metres, on the square the waves repeat over.
    pub origin: Vec4,
}

/// The waves of the wind, in whole waves over [`WAVE_SQUARE`], as `GUST` and
/// `EDDY` in `sway.wesl`.
const GUST: Vec2 = Vec2::new(9.0, 6.0);
const EDDY: Vec2 = Vec2::new(-17.0, 23.0);

/// The side of the square the waves repeat over, in metres.
const WAVE_SQUARE: f32 = 256.0;

/// How fast blades shiver, in radians a second.
const SHIVER_RATE: f32 = 5.0;

/// How long the grass takes most of the way to a new wind, in seconds.
const EASED_SECONDS: f32 = 2.0;

/// The way the hour's wind blows (x east, y south) times its share of a storm,
/// 0 to 1. With no weather known, a light air from the west.
fn wind_of(weather: Option<Weather>) -> Vec2 {
    let Some(weather) = weather else {
        return Vec2::X * 0.2;
    };
    let toward = f32::from(weather.wind_from_deg).to_radians();
    Vec2::new(-toward.sin(), toward.cos()) * (f32::from(weather.wind_force) / 12.0)
}

impl GrassWind {
    /// The wind `seconds` on, easing toward `wind` ([`wind_of`]).
    fn blow(self, wind: Vec2, seconds: f32) -> GrassWind {
        let now = Vec2::new(self.push.x, self.push.y);
        // Even still air stirs grass, and a gale only lays it over.
        let wanted = wind.normalize_or(Vec2::X) * (0.25 + wind.length() * 1.5);
        let push = wanted + (now - wanted) * (-seconds / EASED_SECONDS).exp();
        // A gust runs over the ground with the wind.
        let metres = push * 6.0;
        let turn = |wave: Vec2| wave.dot(metres) * TAU / WAVE_SQUARE * seconds;
        let phases = Vec4::new(
            self.phases.x + turn(GUST),
            self.phases.y + turn(EDDY),
            self.phases.z + SHIVER_RATE * seconds,
            0.0,
        );
        GrassWind {
            push: Vec4::new(push.x, push.y, 0.12 + push.length() * 0.12, self.push.w),
            phases: Vec4::from_array(phases.to_array().map(|phase| phase.rem_euclid(TAU))),
            ..self
        }
    }
}

/// Where the floating origin is on the square the waves repeat over.
fn wave_origin(origin: ChunkCoord) -> Vec4 {
    let chunks = (WAVE_SQUARE / CHUNK_METRES) as i32;
    let on = |chunk: i32| chunk.rem_euclid(chunks) as f32 * CHUNK_METRES;
    Vec4::new(on(origin.x), on(origin.y), 0.0, 0.0)
}

/// The grass's material: the ground's own colours and light, on blades that
/// bend.
pub type GrassMaterial = ExtendedMaterial<StandardMaterial, GrassBase>;

/// [`PixelBase`]'s bindings, which `surface.wesl` reads, and the wind.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct GrassBase {
    #[uniform(100)]
    pub uniform: PixelBaseUniform,
    #[texture(101)]
    pub ramp_texture: Handle<Image>,
    #[texture(102, dimension = "2d_array")]
    #[sampler(103)]
    pub albedo_textures: Handle<Image>,
    #[texture(104, dimension = "2d_array")]
    #[sampler(105)]
    pub normal_textures: Handle<Image>,
    #[texture(106, dimension = "2d_array")]
    #[sampler(107)]
    pub roughness_textures: Handle<Image>,
    #[uniform(108)]
    pub wind: GrassWind,
}

impl GrassBase {
    fn new(ground: &PixelBase, wind: GrassWind) -> GrassBase {
        let ground = ground.clone();
        GrassBase {
            uniform: ground.uniform,
            ramp_texture: ground.ramp_texture,
            albedo_textures: ground.albedo_textures,
            normal_textures: ground.normal_textures,
            roughness_textures: ground.roughness_textures,
            wind,
        }
    }
}

impl MaterialExtension for GrassBase {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Path(format!("embedded://{GRASS_SHADER_PATH}").into())
    }

    fn prepass_vertex_shader() -> ShaderRef {
        Self::vertex_shader()
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(format!("embedded://{SURFACE_SHADER_PATH}").into())
    }

    fn specialize(
        _: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            ATTRIBUTE_BLADE.at_shader_location(1),
            Mesh::ATTRIBUTE_COLOR.at_shader_location(2),
        ])?];
        Ok(())
    }
}

/// One biome's grass, ready to build blades from.
#[derive(Clone, Debug, PartialEq)]
struct Sward {
    grass: Grass,
    /// Its tips' colours, as palette indices.
    colours: Vec<u8>,
}

/// The grass of each biome and overlay, by its place in the biome table.
#[derive(Clone, Debug, Default, PartialEq)]
struct Swards {
    biomes: Vec<Option<Sward>>,
    overlays: Vec<Option<Sward>>,
}

impl Swards {
    fn new(greenery: &Greenery, table: &BiomeTable, palette: &Palette) -> Swards {
        let sward = |grass: Option<&Grass>| {
            grass.map(|grass| Sward {
                colours: grass.colours.iter().map(|c| palette.swatch(c)).collect(),
                grass: grass.clone(),
            })
        };
        let (biomes, overlays) = (table.biomes.iter(), table.overlays.iter());
        Swards {
            biomes: biomes.map(|b| sward(greenery.biomes.get(&b.key))).collect(),
            overlays: overlays
                .map(|o| sward(greenery.overlays.get(&o.key)))
                .collect(),
        }
    }

    /// The grass on cell `(x, y)` of the middle chunk of `n`, if any grows.
    fn on(&self, n: &Neighbourhood, x: i32, y: i32) -> Option<&Sward> {
        let (_, flags) = n.cell(x, y);
        // A tree's or a boulder's cell is blocked, and grass grows round it.
        let taken = WATER | ROAD | BRIDGE | STAIRS | STAMP | CLIFF;
        let (chunk, ux, uy) = (n.centre(), x as u32, y as u32);
        if flags & taken != 0 || flags & BLOCKED != 0 && chunk.prop(ux, uy).is_none() {
            return None;
        }
        let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
            .map(|(fx, fy)| surface_height(n, x, y, fx, fy));
        let high = corners.into_iter().fold(f32::MIN, f32::max);
        let low = corners.into_iter().fold(f32::MAX, f32::min);
        if high - low > STEEPEST {
            return None;
        }
        match chunk.overlay(ux, uy) {
            Some(overlay) => self.overlays.get(overlay)?.as_ref(),
            None => self.biomes.get(chunk.biome(ux, uy)?)?.as_ref(),
        }
    }
}

/// A number from 0 to 1 for the point `(x, z)` of a lattice.
fn draw_at(x: i32, z: i32, salt: u32) -> f32 {
    let seed = (x as u32).wrapping_mul(0x9e37_79b1) ^ (z as u32).wrapping_mul(0x85eb_ca77);
    (hash_u32(seed ^ salt) & 0xffff) as f32 / 65_535.0
}

/// A place in the world on a lattice `size` metres apart: the point north-west
/// of it, and how far past that it is, from 0 to 1. The cell is kept apart, so
/// that nothing is lost a million metres out.
fn on_lattice(cell: WorldCell, within: Vec2, size: f32) -> (IVec2, Vec2) {
    let at = |cell: i32, within: f32| {
        let metres = f64::from(cell) * f64::from(CELL_METRES) + f64::from(within);
        let place = metres / f64::from(size);
        (place.floor() as i32, (place - place.floor()) as f32)
    };
    let ((x, fx), (z, fz)) = (at(cell.x, within.x), at(cell.y, within.y));
    (IVec2::new(x, z), Vec2::new(fx, fz))
}

/// Smooth noise from 0 to 1, about [`BARE_METRES`] from one patch to the next.
fn patchiness(cell: WorldCell, within: Vec2) -> f32 {
    let (IVec2 { x, y }, part) = on_lattice(cell, within, BARE_METRES);
    let t = part * part * (Vec2::splat(3.0) - 2.0 * part);
    let corner = |dx, dz| draw_at(x + dx, y + dz, 0x3c1f);
    let row = |dz| corner(0, dz) + (corner(1, dz) - corner(0, dz)) * t.x;
    row(0) + (row(1) - row(0)) * t.y
}

/// A tile's blades as a mesh is made of them.
#[derive(Clone, Debug, Default, PartialEq)]
struct Blades {
    positions: Vec<[f32; 3]>,
    blades: Vec<[f32; 4]>,
    colours: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl Blades {
    /// Adds one standing on `foot`, with its tip in `tip`, a packed colour.
    fn add(&mut self, foot: Vec3, height: f32, draws: [f32; 2], tip: [f32; 4], jointed: bool) {
        let first = self.positions.len() as u32;
        // A step and a half down its ramp at the foot.
        let dark = 1.5_f32.min(tip[1]);
        let mut corner = |side: f32, up: f32| {
            let high = height * up;
            self.positions.push((foot + Vec3::Y * high).to_array());
            self.blades.push([side, high, draws[0], draws[1]]);
            let step = tip[1] - dark * (1.0 - up);
            self.colours.push([tip[0], step, tip[2], tip[3]]);
        };
        corner(-1.0, 0.0);
        corner(1.0, 0.0);
        if jointed {
            corner(-0.75, 0.5);
            corner(0.75, 0.5);
        }
        corner(0.0, 1.0);
        let faces: &[u32] = if jointed {
            &[0, 1, 2, 2, 1, 3, 2, 3, 4]
        } else {
            &[0, 1, 2]
        };
        self.indices.extend(faces.iter().map(|i| first + i));
    }

    fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// The box they stand and lean in.
    fn bounds(&self) -> Aabb {
        let points = self.positions.iter().map(|&p| Vec3::from(p));
        let (low, high) = points.fold((Vec3::MAX, Vec3::MIN), |(low, high), p| {
            (low.min(p), high.max(p))
        });
        Aabb::from_min_max(low - LEAN, high + LEAN)
    }

    fn mesh(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(ATTRIBUTE_BLADE, self.blades)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colours)
        .with_inserted_indices(Indices::U32(self.indices))
    }
}

/// A layer of a tile: the chunk, the tile in it, and the layer, nearest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    chunk: (i32, i32),
    tile: (i32, i32),
    layer: u8,
}

/// How far off the last of `layer`'s blades go, with grass out to `reach`.
fn layer_reach(layer: u8, reach: f32) -> f32 {
    let last = f32::from(layer + 1) / f32::from(LAYERS);
    reach * (FIRST_TO_GO + (1.0 - FIRST_TO_GO) * last)
}

/// The blades of `key`, from its chunk's corner.
fn build_tile(key: Key, n: &Neighbourhood, swards: &Swards, palette: &Palette) -> Blades {
    let mut out = Blades::default();
    let corner = ChunkCoord::new(key.chunk.0, key.chunk.1).origin();
    let (left, top) = (key.tile.0 * TILE_CELLS, key.tile.1 * TILE_CELLS);
    for y in top..top + TILE_CELLS {
        for x in left..left + TILE_CELLS {
            let Some(sward) = swards.on(n, x, y) else {
                continue;
            };
            let grass = &sward.grass;
            let cell = corner.offset(x, y);
            let in_cell = grass.blades as f32 * CELL_METRES * CELL_METRES;
            for i in 0..(in_cell / f32::from(LAYERS)).round() as i32 {
                // Each blade's own draws, by its cell, its layer and its number.
                let number = (i as u32) << 8 | u32::from(key.layer) << 4;
                let own = |what: u32| draw_at(cell.x, cell.y, hash_u32(number | what));
                let within = Vec2::new(own(0), own(1));
                let metres = within * CELL_METRES;
                let bare = 0.5 - (grass.cover as f32 / 100.0 - 0.5) * 0.9;
                let thick = patchiness(cell, metres) - bare;
                if thick < 0.0 {
                    continue;
                }
                let (low, high) = grass.height_cm;
                let share = own(2) * 0.5 + thick.min(0.5);
                let tall = low as f32 + (high - low) as f32 * share;
                // Shorter at the edge of a bare patch.
                let height = tall / 100.0 * (0.4 + thick * 6.0).min(1.0);
                // The edges of the patches of colour are ragged.
                let ragged = metres + Vec2::new(own(3), own(4)) * 3.0;
                let (patch, _) = on_lattice(cell, ragged, COLOUR_METRES);
                let of = (draw_at(patch.x, patch.y, 0x77) * sward.colours.len() as f32) as usize;
                let colour = sward.colours[of.min(sward.colours.len() - 1)];
                let foot = Vec3::new(
                    (x as f32 + within.x) * CELL_METRES,
                    surface_height(n, x, y, within.x, within.y) * STEP_HEIGHT - 0.03,
                    (y as f32 + within.y) * CELL_METRES,
                );
                let goes = (f32::from(key.layer) + own(5)) / f32::from(LAYERS);
                let tip = pack_surface_vertex(palette, colour, SURFACE_ID_GROUND, 0);
                out.add(foot, height, [goes, own(6)], tip, key.layer < JOINTED);
            }
        }
    }
    out
}

/// A tile that is there: on which drawn chunk, and its entity if it has grass.
type Drawn = (Entity, Option<Entity>);

/// The grass that is drawn and being built.
#[derive(Resource, Default)]
pub struct Meadow {
    /// The [`Ground::generation`] the swards are for.
    generation: Option<u32>,
    swards: Arc<Swards>,
    drawn: BTreeMap<Key, Drawn>,
    building: Vec<(Key, Entity, Task<Blades>)>,
    /// Nothing was wanted that is not there.
    settled: bool,
}

impl Meadow {
    /// Whether all the grass wanted is drawn.
    pub fn is_settled(&self) -> bool {
        self.settled
    }
}

/// The material every blade is drawn with.
#[derive(Resource)]
pub(crate) struct GrassLook(Handle<GrassMaterial>);

/// Moves the wind on, and puts the ground's colours and light, the wind and the
/// eye in the grass's material. Runs after the ground's own is brought up to
/// date.
pub(crate) fn blow_the_grass(
    mut commands: Commands,
    (time, held): (Res<Time>, Option<Res<ClockHeld>>),
    (sky, mut wind): (Option<Res<SkyLight>>, ResMut<GrassWind>),
    (settings, origin): (Res<Settings>, Option<Res<GroundOrigin>>),
    cameras: Query<&Transform, With<WorldCamera>>,
    ground: (Option<Res<TerrainMaterial>>, Res<Assets<SurfaceMaterial>>),
    (look, mut materials): (Option<Res<GrassLook>>, ResMut<Assets<GrassMaterial>>),
) {
    let (Some(origin), Ok(camera)) = (origin, cameras.single()) else {
        return;
    };
    let Some(ground) = ground.0.and_then(|handle| ground.1.get(&handle.0)) else {
        return;
    };
    let seconds = if held.is_some() {
        0.0
    } else {
        time.delta_secs()
    };
    let mut now = wind.blow(wind_of(sky.and_then(|sky| sky.weather)), seconds);
    now.eye = camera.translation.extend(PIXEL_RADIANS);
    now.push.w = settings.graphics().grass as f32;
    now.origin = wave_origin(origin.0);
    wind.set_if_neq(now);
    let extension = GrassBase::new(&ground.extension, now);
    match look {
        Some(look) => {
            if let Some(mut material) = materials.get_mut(&look.0) {
                material.extension = extension;
            }
        }
        None => {
            let base = surface_material(ground.extension.clone()).base;
            commands.insert_resource(GrassLook(
                materials.add(ExtendedMaterial { base, extension }),
            ));
        }
    }
}

/// What [`stream_the_grass`] stands the grass on.
#[derive(SystemParam)]
pub(crate) struct Lawn<'w, 's> {
    ground: Option<Res<'w, Ground>>,
    stream: Option<Res<'w, TerrainStream>>,
    origin: Option<Res<'w, GroundOrigin>>,
    settings: Res<'w, Settings>,
    strategy: Option<Res<'w, StrategyView>>,
    look: Option<Res<'w, GrassLook>>,
    cameras: Query<'w, 's, &'static Transform, With<WorldCamera>>,
}

/// The layers of tiles near enough to `eye`, from the corner of chunk `origin`,
/// to show with grass out to `reach` metres, each with how far off it is.
/// `height` is the ground's under a tile, in metres, where it is known.
fn wanted(
    eye: Vec3,
    origin: ChunkCoord,
    reach: f32,
    height: impl Fn(ChunkCoord, (i32, i32)) -> Option<f32>,
) -> Vec<(Key, f32)> {
    let mut out = Vec::new();
    if reach <= 0.0 {
        return out;
    }
    let side = TILE_CELLS as f32 * CELL_METRES;
    let kept = reach + KEPT_PAST;
    let tiles = |eye: f32| {
        let at = |metres: f32| (metres / side).floor() as i32;
        at(eye - kept)..=at(eye + kept)
    };
    for tz in tiles(eye.z) {
        for tx in tiles(eye.x) {
            let chunk = ChunkCoord::new(
                origin.x + tx.div_euclid(TILES),
                origin.y + tz.div_euclid(TILES),
            );
            let tile = (tx.rem_euclid(TILES), tz.rem_euclid(TILES));
            let Some(ground) = height(chunk, tile) else {
                continue;
            };
            let low = Vec2::new(tx as f32, tz as f32) * side;
            let flat = Vec2::new(eye.x, eye.z);
            let across = flat.distance(flat.clamp(low, low + side));
            // The ground may rise toward the eye by as much as a tile is wide.
            let down = ((eye.y - ground).abs() - side).max(0.0);
            let away = across.hypot(down);
            for layer in 0..LAYERS {
                if away <= layer_reach(layer, reach) + KEPT_PAST {
                    let key = Key {
                        chunk: (chunk.x, chunk.y),
                        tile,
                        layer,
                    };
                    out.push((key, away));
                }
            }
        }
    }
    out.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    out
}

/// Collects finished tiles, starts the ones wanted nearest first, and drops
/// the ones left behind.
pub(crate) fn stream_the_grass(
    mut commands: Commands,
    lawn: Lawn,
    mut meadow: ResMut<Meadow>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let (Some(ground), Some(stream), Some(origin), Some(look), Ok(camera)) = (
        lawn.ground,
        lawn.stream,
        lawn.origin,
        lawn.look,
        lawn.cameras.single(),
    ) else {
        return;
    };
    let meadow = &mut *meadow;
    if meadow.generation != Some(ground.generation) {
        // The chunks the old grass stood on are gone, and it with them.
        let greenery = parse_greenery(GREENERY_RON).expect("the built-in greenery file reads");
        let swards = Swards::new(&greenery, &ground.gen.maps.table, &ground.palette);
        *meadow = Meadow {
            generation: Some(ground.generation),
            swards: Arc::new(swards),
            ..default()
        };
    }
    let reach = if lawn.strategy.is_some_and(|strategy| strategy.active) {
        0.0
    } else {
        lawn.settings.graphics().grass as f32
    };
    let near = wanted(camera.translation, origin.0, reach, |chunk, tile| {
        let middle = |tile: i32| (tile * TILE_CELLS + TILE_CELLS / 2) as u32;
        let held = stream.streamer.chunk(chunk)?;
        Some(f32::from(held.height(middle(tile.0), middle(tile.1))) * STEP_HEIGHT)
    });
    let kept: BTreeMap<Key, Entity> = near
        .iter()
        .filter_map(|(key, _)| {
            let chunk = ChunkCoord::new(key.chunk.0, key.chunk.1);
            Some((*key, stream.entity(chunk)?))
        })
        .collect();

    // A chunk that went took its grass with it, so only the rest is told to go.
    meadow.drawn.retain(|key, (chunk, grass)| {
        let keep = kept.get(key) == Some(chunk);
        if let (false, Some(grass)) = (keep, *grass) {
            commands.entity(grass).try_despawn();
        }
        keep
    });
    let mut i = 0;
    while i < meadow.building.len() {
        let (key, chunk, task) = &mut meadow.building[i];
        let (key, chunk) = (*key, *chunk);
        if kept.get(&key) != Some(&chunk) {
            drop(meadow.building.swap_remove(i));
            continue;
        }
        let Some(blades) = check_ready(task) else {
            i += 1;
            continue;
        };
        drop(meadow.building.swap_remove(i));
        let grass = (!blades.is_empty()).then(|| {
            let grass = commands
                .spawn((
                    blades.bounds(),
                    Mesh3d(meshes.add(blades.mesh())),
                    MeshMaterial3d(look.0.clone()),
                    Transform::default(),
                    NotShadowCaster,
                ))
                .id();
            commands.entity(chunk).add_child(grass);
            grass
        });
        meadow.drawn.insert(key, (chunk, grass));
    }
    let mut settled = true;
    for (key, away) in near {
        let near_enough = away <= layer_reach(key.layer, reach);
        let there = meadow.drawn.contains_key(&key);
        if !near_enough || there {
            continue;
        }
        settled = false;
        if meadow.building.len() >= IN_FLIGHT {
            break;
        }
        if meadow
            .building
            .iter()
            .any(|(building, ..)| *building == key)
        {
            continue;
        }
        let coord = ChunkCoord::new(key.chunk.0, key.chunk.1);
        let (Some(&chunk), Some(n)) = (kept.get(&key), stream.streamer.neighbourhood(coord)) else {
            continue;
        };
        let (swards, palette) = (meadow.swards.clone(), ground.palette.clone());
        let task = AsyncComputeTaskPool::get()
            .spawn(async move { build_tile(key, &n, &swards, &palette) });
        meadow.building.push((key, chunk, task));
    }
    meadow.settled = settled;
}

/// Registers the grass's material, shader and state.
pub(crate) fn build_meadow(app: &mut App) {
    app.world_mut()
        .resource_mut::<EmbeddedAssetRegistry>()
        .insert_asset(
            PathBuf::new(),
            Path::new(GRASS_SHADER_PATH),
            GRASS_SHADER_SOURCE.as_bytes(),
        );
    app.init_resource::<Meadow>()
        .init_resource::<GrassWind>()
        .add_plugins((
            MaterialPlugin::<GrassMaterial>::default(),
            ExtractResourcePlugin::<GrassWind>::default(),
        ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::view3d::ground::tests::slice_ground;
    use varif_core::WorldGen;

    /// Keep sampling the same stretch of meadow below Yhlgrym, even when
    /// the split between the two roads moves.
    fn valley() -> (WorldGen, Swards, ChunkCoord) {
        let gen = slice_ground();
        let greenery = parse_greenery(GREENERY_RON).unwrap();
        // A colour the palette does not have would panic here.
        let swards = Swards::new(&greenery, &gen.maps.table, &Palette::bundled());
        let bend = WorldCell::new(912516, 861924);
        assert!(gen.roads.is_road(bend));
        (gen, swards, bend.chunk())
    }

    fn keys(chunk: ChunkCoord) -> impl Iterator<Item = Key> {
        (0..TILES * TILES).flat_map(move |i| {
            (0..LAYERS).map(move |layer| Key {
                chunk: (chunk.x, chunk.y),
                tile: (i % TILES, i / TILES),
                layer,
            })
        })
    }

    /// Grass stands on the ground of grassy cells and nowhere else, in its own
    /// colours, the same every time, and each layer holds the blades that go
    /// where it ends.
    #[test]
    fn grass_grows_on_open_ground_alone_the_same_every_time() {
        let (gen, swards, road) = valley();
        let palette = Palette::bundled();
        let (mut blades, mut bare) = (0, 0);
        for step in 0..6 {
            let coord = ChunkCoord::new(road.x + step, road.y);
            let n = Neighbourhood::gather(coord, |c| Some(Arc::new(gen.chunk(c)))).unwrap();
            for key in keys(coord) {
                let tile = build_tile(key, &n, &swards, &palette);
                assert_eq!(tile, build_tile(key, &n, &swards, &palette));
                for (at, blade) in tile.positions.iter().zip(&tile.blades) {
                    let (x, y) = ((at[0] / CELL_METRES) as i32, (at[2] / CELL_METRES) as i32);
                    assert!(swards.on(&n, x, y).is_some(), "grass on cell {x}, {y}");
                    let part = |at: f32| at / CELL_METRES - (at / CELL_METRES).floor();
                    let ground = surface_height(&n, x, y, part(at[0]), part(at[2])) * STEP_HEIGHT;
                    let foot = at[1] - blade[1];
                    assert!((foot - ground).abs() < 0.1, "{foot} on {ground}");
                    let goes = f32::from(key.layer)..=f32::from(key.layer + 1);
                    assert!(goes.contains(&(blade[2] * f32::from(LAYERS))));
                    blades += 1;
                }
            }
            for y in 0..CHUNK_SIZE {
                for x in 0..CHUNK_SIZE {
                    if n.cell(x, y).1 & (ROAD | WATER | STAMP) != 0 {
                        assert_eq!(swards.on(&n, x, y), None);
                        bare += 1;
                    }
                }
            }
        }
        assert!(blades > 10_000 && bare > 0, "{blades} corners, {bare} bare");
    }

    /// The nearer layers are wanted only close by, everything goes past the
    /// reach, and an eye high up sees none.
    #[test]
    fn grass_thins_out_to_its_reach_and_no_farther() {
        let reach = 60.0;
        let origin = ChunkCoord::new(100, 200);
        let flat = |_, _| Some(0.0);
        let near = wanted(Vec3::new(10.0, 2.0, 10.0), origin, reach, flat);
        let mut farthest = [0.0_f32; LAYERS as usize];
        for (key, away) in &near {
            let far = &mut farthest[usize::from(key.layer)];
            *far = far.max(*away);
        }
        assert!(
            farthest.is_sorted() && farthest[0] < farthest[3] / 1.5,
            "{farthest:?}"
        );
        assert!(farthest[3] <= reach + KEPT_PAST);
        assert!(near.is_sorted_by_key(|(_, away)| *away));
        assert!(wanted(Vec3::Y * 200.0, origin, reach, flat).is_empty());
        assert!(wanted(Vec3::Y, origin, 0.0, flat).is_empty());
    }

    /// The waves stay where they are in the world when the floating origin
    /// moves, and the shader has the constants of the CPU.
    #[test]
    fn the_wind_does_not_jump_when_the_origin_moves() {
        let (before, after) = (ChunkCoord::new(-3, 7), ChunkCoord::new(59, -58));
        let phase = |origin: ChunkCoord, wave: Vec2| {
            let place = Vec2::new(1234.5 * CHUNK_METRES, 77.25 * CHUNK_METRES);
            let corner = Vec2::new(origin.x as f32, origin.y as f32) * CHUNK_METRES;
            let on = wave_origin(origin);
            let at = place - corner + Vec2::new(on.x, on.y);
            (at * TAU / WAVE_SQUARE).dot(wave).sin()
        };
        for wave in [GUST, EDDY] {
            assert!((phase(before, wave) - phase(after, wave)).abs() < 0.02);
        }
        for line in [
            format!("GUST: vec2<f32> = vec2<f32>({:?}, {:?});", GUST.x, GUST.y),
            format!("EDDY: vec2<f32> = vec2<f32>({:?}, {:?});", EDDY.x, EDDY.y),
            format!("WAVE_SQUARE: f32 = {WAVE_SQUARE:?};"),
            format!("FIRST_TO_GO: f32 = {FIRST_TO_GO:?};"),
        ] {
            assert!(GRASS_SHADER_SOURCE.contains(&line), "{line}");
        }
    }

    /// Grass leans downwind, farther in a stronger wind, and a held clock
    /// leaves it as it is.
    #[test]
    fn grass_leans_the_way_the_wind_blows() {
        let west = |force| {
            wind_of(Some(Weather {
                sky: varif_core::SkyState::Clear,
                wind_from_deg: 270,
                wind_force: force,
                visibility: varif_core::Visibility::Clear,
            }))
        };
        let still = GrassWind::default();
        let blown = |wind| (0..600).fold(still, |now, _| now.blow(wind, 1.0 / 60.0));
        let (light, strong) = (blown(west(2)), blown(west(8)));
        assert!(light.push.x > 0.0 && light.push.y.abs() < 1e-3, "{light:?}");
        assert!(strong.push.x > light.push.x * 1.5);
        let held = light.blow(west(2), 0.0);
        assert_eq!((held.push, held.phases), (light.push, light.phases));
    }
}
