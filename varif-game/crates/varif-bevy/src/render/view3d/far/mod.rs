//! The far terrain (Pixel Vista roadmap steps 45 and 57, spec §2.1 and
//! §2.4): rings of coarser and coarser ground round the near terrain, out
//! to level 12, about 1,049 km either way, or as far as the player has set
//! ([`crate::settings::Graphics::far_levels`]).
//!
//! - **Levels.** Level `k` (1 to [`FAR_LEVELS`]) is a square grid of
//!   [`LEVEL_QUADS`] × [`LEVEL_QUADS`] quads, 2^`k` cells (2^(`k`+1) m)
//!   apart, with a square hole where the finer ground is: the near
//!   terrain's 7 × 7 chunks inside level 1, level `k` − 1 inside level `k`.
//!   Each level is centred on the focus, snapped to twice its own spacing,
//!   so its corners are corners of the next level's grid and every hole is
//!   exactly the square inside it.
//! - **Heights.** The core's [`varif_core::Stamps::height_coarse`]: the
//!   painted height and the macro relief, without the local relief, and a
//!   terraced town's own ground, hills and all. Each level leaves out
//!   the ridges finer than its spacing, so a level's outer edge takes the
//!   next level's heights and the two share it exactly. Heights come in
//!   tiles of [`TILE_VERTICES`]² from a [`HeightCache`], an LRU held to
//!   [`HEIGHT_CACHE_BYTES`], so a level that moves bakes only the tiles it
//!   has not seen.
//! - **Curvature.** Every vertex sinks by d²/2R ([`curvature_drop`]), d
//!   from a drop origin all levels share (the focus snapped to
//!   [`DROP_SNAP`] cells). The drop is added before geomorphing, so the
//!   levels still meet exactly. When the drop origin moves, the rebuilt
//!   levels are held back and swapped in together, so two levels with
//!   different drops are never drawn side by side.
//! - **Geomorphing.** On a level's outer edge every other vertex sits on
//!   the straight edge of the coarser level's quad beyond it, and the next
//!   ring in is half way there, so the levels meet with no cracks and no
//!   step.
//! - **Skirts.** Each level hangs a curtain down from the edge of its hole.
//!   The near terrain has the local relief and the far terrain does not,
//!   so their edges can differ by a few metres; looking out from inside,
//!   the curtain fills that gap.
//! - **Far shadows.** Each vertex finds its horizon angle in 8 azimuths
//!   over its own level ([`horizons`]), from the flat heights with the
//!   curvature seen from that vertex, and carries how far the sun stands
//!   clear of it ([`sun_clearance`]). The surface shader draws the shadow's
//!   edge where that runs through nothing, so it crosses a quad smoothly. The
//!   sun is part of a level's build key, so a new sun rebuilds the levels
//!   (their heights come from the cache).
//! - **Far woods.** Each vertex also carries how much of the view the trees
//!   round it cover ([`super::woods::Stand`]), and the surface shader paints
//!   them and their shadows on the ground: no tree is drawn.
//!
//! - **Over the country.** While a journey is watched as a time lapse
//!   ([`super::time_lapse`]) the view outruns the near ground, so the levels
//!   have no hole then and begin coarser ([`over_frames`]). Each new set is
//!   built out of sight and shown all at once ([`Batch`]).
//!
//! Normals come from the flat heights, not the dropped ones, so a level's
//! shading does not change when the drop origin moves. A level is rebuilt
//! on a background task when its key changes, one new build a frame, and
//! the old one stays until the new one is ready.

use std::collections::BTreeMap;
use std::f32::consts::{FRAC_PI_4, SQRT_2, TAU};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::light::NotShadowCaster;
use bevy::math::DVec2;
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use varif_core::{
    biome_of, far_water, overlay_of, WorldCell, WorldGen, CHUNK_SIZE, STEP_METRES, SUB_STEPS,
};

use super::ground::{to_bevy_mesh, Ground, GroundOrigin, TerrainMaterial, TerrainStream};
use super::params::GroundView;
use super::surface::{
    SurfaceLighting, PLACEHOLDER_SUN_DIR, SURFACE_FLAG_SHADE_STEP, SURFACE_ID_GROUND,
    SURFACE_ID_SKIRT, SURFACE_ID_WATER,
};
use super::terrain::{FarVertex, TerrainColours, TerrainMesh, CELL_METRES};
use super::time_lapse::TimeLapse;
use super::woods::{blooming, Blooming, Stand, Stands};
use crate::game::GameWorld;
use crate::settings::Settings;

/// The coarsest level ever drawn: 1,049 km either way (Casimir, 30 Dec 2026).
/// With the planet's curve that is past every peak on the map that can be
/// seen from any other. The spec's minimum-spec budget (§7) is 10 levels. The
/// settings page draws fewer on a machine that cannot keep up.
pub const FAR_LEVELS: u32 = 12;

/// Tiles across a level, each its own mesh: the three in four or so that are
/// behind the camera or beside it are not drawn.
pub const LEVEL_TILES: i32 = 4;

/// Quads across a level (spec §2.1: 256 × 256 vertices a level).
pub const LEVEL_QUADS: i32 = 256;

/// How far level `level` reaches from the focus, in metres: 512 m for level 1
/// and twice as far for each after it.
pub const fn level_reach(level: u32) -> f32 {
    (LEVEL_QUADS / 2 * (1 << level)) as f32 * CELL_METRES
}

/// How far below the edge of level 1's hole its skirt hangs, in metres:
/// more than the near terrain's local relief and its rounding.
pub const NEAR_SKIRT: f32 = 16.0;

/// The planet's radius for the curvature drop, in metres (spec §2.4:
/// R = 6371 km, PLACEHOLDER).
pub const PLANET_RADIUS_METRES: f64 = 6_371_000.0;

/// The drop origin is the focus snapped to this many cells (512 m), so
/// the levels are not all rebuilt at every step. Near the focus the drop
/// is then at most about 2 cm, well inside level 1's skirt.
pub const DROP_SNAP: i32 = 256;

/// Vertices along a height tile's edge.
pub const TILE_VERTICES: i32 = 64;

/// The height tile cache's budget in bytes (spec §2.3: 64 MB, PLACEHOLDER).
pub const HEIGHT_CACHE_BYTES: usize = 64 << 20;

/// Quads out from a vertex at which its horizon is sampled, per azimuth.
pub const HORIZON_STEPS: [i32; 12] = [1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64];

/// The 8 azimuths, as grid steps (x east, y south), anticlockwise from
/// east as seen in Bevy's x-z plane: azimuth `a` is at `a` × 45° from +x
/// toward +z.
pub const AZIMUTHS: [(i32, i32); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

/// The horizon of a vertex with nothing sampled in an azimuth: no shadow.
pub const NO_HORIZON: f32 = -1.0e6;

/// One level's square, in world cell corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LevelFrame {
    pub level: u32,
    /// Cells between grid lines: 2^`level`.
    pub spacing: i32,
    /// The centre, a multiple of twice the spacing.
    pub centre: (i32, i32),
    /// The outer square, inclusive of its corners.
    pub outer_min: (i32, i32),
    pub outer_max: (i32, i32),
    /// The hole, where the finer ground is.
    pub hole_min: (i32, i32),
    pub hole_max: (i32, i32),
    /// Where the curvature drop is measured from, the same for every level.
    pub drop_origin: (i32, i32),
}

impl LevelFrame {
    /// How far below the hole's edge the skirt hangs, in metres.
    pub fn skirt(&self) -> f32 {
        NEAR_SKIRT.max(2.0 * self.spacing as f32 * CELL_METRES)
    }

    /// True when the quad with its top-left corner at `(x, y)` lies in the
    /// hole.
    fn in_hole(&self, x: i32, y: i32) -> bool {
        let s = self.spacing;
        self.hole_min.0 <= x
            && x + s <= self.hole_max.0
            && self.hole_min.1 <= y
            && y + s <= self.hole_max.1
    }

    /// The world cell of vertex `(i, j)`.
    fn cell(&self, i: i32, j: i32) -> (i32, i32) {
        (
            self.outer_min.0 + i * self.spacing,
            self.outer_min.1 + j * self.spacing,
        )
    }
}

/// `v` rounded to the nearest multiple of `m`.
fn snap(v: i32, m: i32) -> i32 {
    (v + m / 2).div_euclid(m) * m
}

/// The near terrain's square for a focus: the chunks within `radius` of its
/// chunk, in cell corners.
pub fn near_square(focus: WorldCell, radius: i32) -> ((i32, i32), (i32, i32)) {
    let c = focus.chunk();
    (
        ((c.x - radius) * CHUNK_SIZE, (c.y - radius) * CHUNK_SIZE),
        (
            (c.x + radius + 1) * CHUNK_SIZE,
            (c.y + radius + 1) * CHUNK_SIZE,
        ),
    )
}

/// The squares of the first `levels` levels for a focus, level 1 first, round
/// near terrain of `near_radius` chunks.
pub fn frames(focus: WorldCell, near_radius: i32, levels: u32) -> Vec<LevelFrame> {
    let mut hole = near_square(focus, near_radius);
    let drop_origin = (snap(focus.x, DROP_SNAP), snap(focus.y, DROP_SNAP));
    (1..=levels)
        .map(|level| {
            let spacing = 1 << level;
            let centre = (snap(focus.x, 2 * spacing), snap(focus.y, 2 * spacing));
            let half = LEVEL_QUADS / 2 * spacing;
            let frame = LevelFrame {
                level,
                spacing,
                centre,
                outer_min: (centre.0 - half, centre.1 - half),
                outer_max: (centre.0 + half, centre.1 + half),
                hole_min: hole.0,
                hole_max: hole.1,
                drop_origin,
            };
            hole = (frame.outer_min, frame.outer_max);
            frame
        })
        .collect()
}

/// How coarsely the drop origin is snapped in [`over_frames`], in cells (about
/// 8 km): the levels change under a view that covers that in seconds, and
/// from up there a few metres are not seen.
pub const OVER_DROP_SNAP: i32 = 4096;

/// The squares of levels `first` to `levels` for a view carried fast over
/// the ground at `centre` ([`super::time_lapse`]): like [`frames`], but the
/// finest has no hole, since there is no near ground under it.
pub fn over_frames(centre: WorldCell, first: u32, levels: u32) -> Vec<LevelFrame> {
    let drop_origin = (
        snap(centre.x, OVER_DROP_SNAP),
        snap(centre.y, OVER_DROP_SNAP),
    );
    let mut over = frames(centre, 0, levels).split_off(first as usize - 1);
    for frame in &mut over {
        frame.drop_origin = drop_origin;
    }
    if let Some(finest) = over.first_mut() {
        (finest.hole_min, finest.hole_max) = (finest.centre, finest.centre);
    }
    over
}

/// How far the planet's curve sinks `cell` below the tangent plane at
/// `origin`, in metres: d²/2R.
pub fn curvature_drop(cell: (i32, i32), origin: (i32, i32)) -> f32 {
    let metres = f64::from(CELL_METRES);
    let dx = f64::from(cell.0 - origin.0) * metres;
    let dy = f64::from(cell.1 - origin.1) * metres;
    ((dx * dx + dy * dy) / (2.0 * PLANET_RADIUS_METRES)) as f32
}

/// A tile's key: the level whose lattice and relief it holds, and its
/// place on that lattice in tiles.
type TileKey = (u32, i32, i32);

/// The far terrain's height tiles, least recently used first out.
///
/// A tile `(level, tx, ty)` holds [`varif_core::Stamps::height_coarse`] at `level`, in
/// sub-steps, for the [`TILE_VERTICES`]² cells `((tx · T + a) · 2^level,
/// (ty · T + b) · 2^level)`. The spec's tiles are `i16`; these are `i32`
/// sub-steps, since the macro relief's heights in sub-steps pass `i16`.
#[derive(Debug)]
pub struct HeightCache {
    budget: usize,
    clock: u64,
    bytes: usize,
    tiles: BTreeMap<TileKey, (u64, Arc<[i32]>)>,
}

impl Default for HeightCache {
    fn default() -> Self {
        Self::new(HEIGHT_CACHE_BYTES)
    }
}

impl HeightCache {
    /// An empty cache that keeps at most `budget` bytes of tiles (and
    /// always at least the tile just baked).
    pub fn new(budget: usize) -> Self {
        Self {
            budget,
            clock: 0,
            bytes: 0,
            tiles: BTreeMap::new(),
        }
    }

    /// Bytes of tiles held.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Tiles held.
    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    /// True when no tile is held.
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    fn get(&mut self, key: TileKey) -> Option<Arc<[i32]>> {
        self.clock += 1;
        let clock = self.clock;
        self.tiles.get_mut(&key).map(|entry| {
            entry.0 = clock;
            entry.1.clone()
        })
    }

    fn insert(&mut self, key: TileKey, tile: Arc<[i32]>) {
        let size = std::mem::size_of_val(&*tile);
        while self.bytes + size > self.budget {
            let Some(oldest) = self
                .tiles
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(key, _)| *key)
            else {
                break;
            };
            if let Some((_, old)) = self.tiles.remove(&oldest) {
                self.bytes -= std::mem::size_of_val(&*old);
            }
        }
        self.clock += 1;
        if let Some((_, old)) = self.tiles.insert(key, (self.clock, tile)) {
            self.bytes -= std::mem::size_of_val(&*old);
        }
        self.bytes += size;
    }
}

/// Bakes one tile (see [`HeightCache`]).
fn bake_tile(gen: &WorldGen, (level, tx, ty): TileKey) -> Arc<[i32]> {
    let s = 1 << level;
    (0..TILE_VERTICES)
        .flat_map(|b| (0..TILE_VERTICES).map(move |a| (a, b)))
        .map(|(a, b)| {
            let cell = WorldCell::new((tx * TILE_VERTICES + a) * s, (ty * TILE_VERTICES + b) * s);
            gen.stamps.height_coarse(cell, &gen.maps, level)
        })
        .collect()
}

/// A tile from the cache, baked (outside the lock) when it is not there.
fn cached_tile(cache: &Mutex<HeightCache>, gen: &WorldGen, key: TileKey) -> Arc<[i32]> {
    let held = cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(key);
    held.unwrap_or_else(|| {
        let tile = bake_tile(gen, key);
        cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, tile.clone());
        tile
    })
}

/// [`varif_core::Stamps::height_coarse`] at `level` for a cell on that level's lattice
/// (both coordinates multiples of 2^`level`), through the cache, with this
/// build's tiles kept in `memo`.
fn coarse_height(
    cache: &Mutex<HeightCache>,
    memo: &mut BTreeMap<TileKey, Arc<[i32]>>,
    gen: &WorldGen,
    level: u32,
    cell: (i32, i32),
) -> i32 {
    let s = 1 << level;
    let (gx, gy) = (cell.0.div_euclid(s), cell.1.div_euclid(s));
    let key = (
        level,
        gx.div_euclid(TILE_VERTICES),
        gy.div_euclid(TILE_VERTICES),
    );
    let tile = memo
        .entry(key)
        .or_insert_with(|| cached_tile(cache, gen, key));
    let (a, b) = (gx.rem_euclid(TILE_VERTICES), gy.rem_euclid(TILE_VERTICES));
    tile[(b * TILE_VERTICES + a) as usize]
}

/// Geomorphs a level's heights toward the next level on its outer two
/// rings: on the outer edge every other vertex goes onto the coarser
/// quad's edge, and the ring inside goes half way.
fn geomorph(raw: &[f32]) -> Vec<f32> {
    let n = (LEVEL_QUADS + 1) as usize;
    let last = n - 1;
    let at = |i: usize, j: usize| raw[j * n + i];
    let mut heights = raw.to_vec();
    for j in 0..n {
        for i in 0..n {
            let edge = i.min(j).min(last - i).min(last - j);
            let weight = match edge {
                0 => 1.0,
                1 => 0.5,
                _ => continue,
            };
            // The coarser grid's vertices are the even ones; between them,
            // the straight edge of its quad (split north-west to south-east).
            let target = match (i % 2, j % 2) {
                (0, 0) => continue,
                (1, 0) => (at(i - 1, j) + at(i + 1, j)) / 2.0,
                (0, 1) => (at(i, j - 1) + at(i, j + 1)) / 2.0,
                _ => (at(i - 1, j - 1) + at(i + 1, j + 1)) / 2.0,
            };
            heights[j * n + i] = at(i, j) + (target - at(i, j)) * weight;
        }
    }
    heights
}

/// A level's vertex heights in metres, row by row (`LEVEL_QUADS + 1` a
/// row), geomorphed: `flat` without the curvature drop and `shown` with
/// it (dropped before geomorphing, so the levels meet exactly).
pub struct LevelHeights {
    pub flat: Vec<f32>,
    pub shown: Vec<f32>,
}

/// A level's heights (see [`LevelHeights`]), through the cache.
pub fn level_ground(
    frame: &LevelFrame,
    gen: &WorldGen,
    cache: &Mutex<HeightCache>,
) -> LevelHeights {
    let n = LEVEL_QUADS + 1;
    let last = n - 1;
    let metres = |sub: i32| sub as f32 / SUB_STEPS as f32 * STEP_METRES as f32;
    let mut memo = BTreeMap::new();
    let raw: Vec<f32> = (0..n)
        .flat_map(|j| (0..n).map(move |i| (i, j)))
        .map(|(i, j)| {
            let cell = frame.cell(i, j);
            // The outer edge is the next level's too, and a level leaves
            // out the macro ridges finer than its spacing: take the next
            // level's height there, so both levels have the same edge. Its
            // odd vertices are geomorphed onto their even neighbours and
            // are not on the next level's lattice, so they keep their own.
            let outer = i == 0 || j == 0 || i == last || j == last;
            let level = frame.level + u32::from(outer && i % 2 == 0 && j % 2 == 0);
            metres(coarse_height(cache, &mut memo, gen, level, cell))
        })
        .collect();
    let dropped: Vec<f32> = (0..n)
        .flat_map(|j| (0..n).map(move |i| (i, j)))
        .zip(&raw)
        .map(|((i, j), h)| h - curvature_drop(frame.cell(i, j), frame.drop_origin))
        .collect();
    LevelHeights {
        flat: geomorph(&raw),
        shown: geomorph(&dropped),
    }
}

/// A level's shown vertex heights in metres (see [`level_ground`]), with a
/// cache of its own.
pub fn level_heights(frame: &LevelFrame, gen: &WorldGen) -> Vec<f32> {
    level_ground(frame, gen, &Mutex::new(HeightCache::default())).shown
}

/// Each vertex's horizon in the 8 [`AZIMUTHS`], as the tangent of its
/// elevation: the steepest rise to the vertices [`HORIZON_STEPS`] out
/// along the azimuth, within the level, from the `flat` heights with the
/// planet's curve as seen from the vertex itself. [`NO_HORIZON`] where
/// the azimuth leaves the level at once.
pub fn horizons(frame: &LevelFrame, flat: &[f32]) -> Vec<[f32; 8]> {
    let n = LEVEL_QUADS + 1;
    let quad = frame.spacing as f32 * CELL_METRES;
    let two_r = (2.0 * PLANET_RADIUS_METRES) as f32;
    (0..n)
        .flat_map(|j| (0..n).map(move |i| (i, j)))
        .map(|(i, j)| {
            let here = flat[(j * n + i) as usize];
            let mut out = [NO_HORIZON; 8];
            for (horizon, &(dx, dy)) in out.iter_mut().zip(&AZIMUTHS) {
                let unit = if dx != 0 && dy != 0 { SQRT_2 } else { 1.0 } * quad;
                for k in HORIZON_STEPS {
                    let (si, sj) = (i + dx * k, j + dy * k);
                    if !(0..n).contains(&si) || !(0..n).contains(&sj) {
                        break;
                    }
                    let run = k as f32 * unit;
                    let rise = flat[(sj * n + si) as usize] - here - run * run / two_r;
                    *horizon = horizon.max(rise / run);
                }
            }
            out
        })
        .collect()
}

/// The most [`sun_clearance`] tells of, either way: about 14 degrees. Past it
/// a vertex is plainly in the light or the dark, and a greater number would
/// only push the shadow's edge toward its neighbour.
pub const CLEARANCE: f32 = 0.25;

/// How far a sun toward `sun_dir` stands clear of a vertex's `horizon`, as
/// the difference of their elevations' tangents, held to [`CLEARANCE`]. The
/// horizon is taken between the two azimuths either side of the sun's. Below
/// nothing the vertex is in shadow: always with the sun below the flat
/// horizon, never with it straight overhead.
pub fn sun_clearance(horizon: &[f32; 8], sun_dir: Vec3) -> f32 {
    if sun_dir.y <= 0.0 {
        return -CLEARANCE;
    }
    let level = sun_dir.x.hypot(sun_dir.z);
    if level <= f32::EPSILON {
        return CLEARANCE;
    }
    let turn = sun_dir.z.atan2(sun_dir.x).rem_euclid(TAU) / FRAC_PI_4;
    let a = (turn.floor() as usize) % 8;
    let f = turn - turn.floor();
    let elevation = horizon[a] + (horizon[(a + 1) % 8] - horizon[a]) * f;
    (sun_dir.y / level - elevation).clamp(-CLEARANCE, CLEARANCE)
}

/// Builds a level's mesh, its positions from its centre, its far shadows
/// for a sun toward `sun_dir`, and the trees of `stands` on it, in blossom
/// where their calendar of `blooming` is on.
pub fn mesh_level(
    frame: &LevelFrame,
    gen: &WorldGen,
    (stands, blooming): (&Stands, Blooming),
    colours: &TerrainColours,
    cache: &Mutex<HeightCache>,
    sun_dir: Vec3,
) -> TerrainMesh {
    let n = (LEVEL_QUADS + 1) as usize;
    let s = frame.spacing;
    let LevelHeights { flat, shown } = level_ground(frame, gen, cache);
    let clearance: Vec<f32> = horizons(frame, &flat)
        .iter()
        .map(|horizon| sun_clearance(horizon, sun_dir))
        .collect();
    let woods: Vec<Stand> = (0..=LEVEL_QUADS)
        .flat_map(|j| (0..=LEVEL_QUADS).map(move |i| (i, j)))
        .zip(&flat)
        .map(|((i, j), &metres)| {
            let (x, y) = frame.cell(i, j);
            // Only what a quad's corner stands on is asked for.
            if metres <= 0.0 || (frame.in_hole(x - s, y - s) && frame.in_hole(x, y)) {
                return Stand::default();
            }
            let cell = WorldCell::new(x, y);
            stands.at(
                biome_of(gen.seed, cell, &gen.maps),
                overlay_of(gen.seed, cell, &gen.maps),
                metres as i32,
            )
        })
        .collect();
    let h = |i: i32, j: i32| shown[j as usize * n + i as usize];
    let flat_h = |i: i32, j: i32| flat[j as usize * n + i as usize];
    let at = |i: i32, j: i32, height: f32| {
        [
            ((frame.outer_min.0 + i * s - frame.centre.0) as f32) * CELL_METRES,
            height,
            ((frame.outer_min.1 + j * s - frame.centre.1) as f32) * CELL_METRES,
        ]
    };
    let mut mesh = TerrainMesh::default();
    let quad = |mesh: &mut TerrainMesh,
                corners: [[f32; 3]; 4],
                normals: [[f32; 3]; 4],
                colour: u8,
                surface_id: u16,
                flags: u8,
                tex_layer: u8,
                far: [FarVertex; 4]| {
        let base = mesh.positions.len() as u32;
        for ((corner, normal), far) in corners.into_iter().zip(normals).zip(far) {
            mesh.positions.push(corner);
            mesh.normals.push(normal);
            mesh.colours.push(colour);
            mesh.surface_ids.push(surface_id);
            mesh.flags.push(flags);
            mesh.tex_layers.push(tex_layer);
            mesh.far.push(far);
        }
        mesh.indices
            .extend([base, base + 3, base + 2, base, base + 2, base + 1]);
    };
    let corners_of = |i: i32, j: i32| [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
    // Lit from the flat ground, so the shading does not move with the drop
    // origin, and from corner to corner, so distant ground is no patchwork.
    let normal_at = |(i, j): (i32, i32)| {
        let held = |v: i32| v.clamp(0, LEVEL_QUADS);
        let slope = |a: (i32, i32), b: (i32, i32)| {
            let run = ((b.0 - a.0 + b.1 - a.1) * s) as f32 * CELL_METRES;
            (flat_h(a.0, a.1) - flat_h(b.0, b.1)) / run
        };
        Vec3::new(
            slope((held(i - 1), j), (held(i + 1), j)),
            1.0,
            slope((i, held(j - 1)), (i, held(j + 1))),
        )
        .normalize()
        .to_array()
    };
    for j in 0..LEVEL_QUADS {
        for i in 0..LEVEL_QUADS {
            let (x, y) = frame.cell(i, j);
            if frame.in_hole(x, y) {
                continue;
            }
            let corners = corners_of(i, j).map(|(ci, cj)| at(ci, cj, h(ci, cj)));
            let middle = WorldCell::new(x + s / 2, y + s / 2);
            let is_water = far_water(gen.seed, &gen.maps, middle, frame.level);
            let normals = if is_water {
                [[0.0, 1.0, 0.0]; 4]
            } else {
                corners_of(i, j).map(normal_at)
            };
            let (base, surface_id, tex_layer) = if is_water {
                (colours.water, SURFACE_ID_WATER, 0)
            } else {
                let biome = biome_of(gen.seed, middle, &gen.maps);
                let overlay = overlay_of(gen.seed, middle, &gen.maps);
                let avg_ny = (normals[0][1] + normals[1][1] + normals[2][1] + normals[3][1]) * 0.25;
                let colour = colours.ground(biome, overlay);
                let layer = colours.textures.ground(biome, overlay, avg_ny < 0.85);
                (colour, SURFACE_ID_GROUND, layer)
            };
            let at = corners_of(i, j).map(|(ci, cj)| cj as usize * n + ci as usize);
            // The quad is painted with the leaf of its thickest corner.
            let thickest = at.map(|v| woods[v]).into_iter();
            let thickest = thickest.max_by(|a, b| a.side.total_cmp(&b.side));
            let leaf = match thickest.and_then(|stand| stand.leaf) {
                Some(leaf) if !is_water => Some(leaf.colour(blooming)),
                _ => None,
            };
            let far = at.map(|v| FarVertex {
                side: woods[v].side,
                top: woods[v].top,
                clearance: clearance[v],
                leaf,
            });
            quad(
                &mut mesh, corners, normals, base, surface_id, 0, tex_layer, far,
            );
        }
    }
    // The skirt round the hole: along each grid edge on the hole's border.
    let skirt = frame.skirt();
    let index = |v: i32, min: i32| (v - min) / s;
    let (hx0, hy0) = frame.hole_min;
    let (hx1, hy1) = frame.hole_max;
    let hang = |mesh: &mut TerrainMesh, a: (i32, i32), b: (i32, i32), normal: [f32; 3]| {
        let (ai, aj) = (index(a.0, frame.outer_min.0), index(a.1, frame.outer_min.1));
        let (bi, bj) = (index(b.0, frame.outer_min.0), index(b.1, frame.outer_min.1));
        let (ha, hb) = (h(ai, aj), h(bi, bj));
        quad(
            mesh,
            [
                at(ai, aj, ha),
                at(bi, bj, hb),
                at(bi, bj, hb - skirt),
                at(ai, aj, ha - skirt),
            ],
            [normal; 4],
            colours.rock,
            SURFACE_ID_SKIRT,
            SURFACE_FLAG_SHADE_STEP,
            colours.textures.cliff,
            [FarVertex::default(); 4],
        );
    };
    let mut x = hx0;
    while x < hx1 {
        hang(&mut mesh, (x, hy0), (x + s, hy0), [0.0, 0.0, 1.0]);
        hang(&mut mesh, (x, hy1), (x + s, hy1), [0.0, 0.0, -1.0]);
        x += s;
    }
    let mut y = hy0;
    while y < hy1 {
        hang(&mut mesh, (hx0, y), (hx0, y + s), [1.0, 0.0, 0.0]);
        hang(&mut mesh, (hx1, y), (hx1, y + s), [-1.0, 0.0, 0.0]);
        y += s;
    }
    mesh
}

/// Marks a drawn level of the far terrain.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FarLevel(pub LevelFrame);

/// What a level is built for: its square, the sun (as bits), and whether the
/// trees are in blossom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BuildKey {
    frame: LevelFrame,
    sun: [u32; 3],
    blooming: Blooming,
}

/// The far terrain's levels: what is drawn, what is being built, what is
/// built and waiting for the rest of its drop origin, and the height
/// tiles.
#[derive(Resource)]
pub struct FarTerrain {
    drawn: Vec<Option<(BuildKey, Entity)>>,
    building: Vec<Option<(BuildKey, Task<Vec<Mesh>>)>>,
    ready: Vec<Option<(BuildKey, Vec<Mesh>)>>,
    heights: Arc<Mutex<HeightCache>>,
    /// The levels drawn have no hole for the near ground ([`over_frames`]).
    over: bool,
    /// The set of levels being built to take the place of all those drawn.
    batch: Option<Batch>,
    /// How long the last batch took, in seconds.
    batch_seconds: f32,
}

/// A whole set of levels, built out of sight and shown all at once.
struct Batch {
    over: bool,
    /// The cell it was built round.
    centre: WorldCell,
    parts: Vec<(BuildKey, Part)>,
    seconds: f32,
}

/// One level of a [`Batch`].
enum Part {
    Building(Task<Vec<Mesh>>),
    /// Spawned, but hidden.
    Spawned(Entity),
    /// The level drawn now will do.
    Kept(Entity),
}

impl Default for FarTerrain {
    fn default() -> Self {
        Self {
            drawn: Vec::new(),
            building: Vec::new(),
            ready: Vec::new(),
            heights: Arc::new(Mutex::new(HeightCache::default())),
            over: false,
            batch: None,
            batch_seconds: 1.0,
        }
    }
}

impl FarTerrain {
    /// The height tile cache the levels are built from.
    pub fn heights(&self) -> &Arc<Mutex<HeightCache>> {
        &self.heights
    }

    /// The levels drawn have no hole for the near ground, so it must not be
    /// seen.
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// The finest level drawn at `cell`, and where the curvature of what is
    /// drawn is measured from.
    pub fn level_at(&self, cell: WorldCell) -> Option<(u32, (i32, i32))> {
        let mut frames = self.drawn.iter().flatten().map(|(key, _)| &key.frame);
        let frame = frames.find(|frame| {
            (frame.outer_min.0..frame.outer_max.0).contains(&cell.x)
                && (frame.outer_min.1..frame.outer_max.1).contains(&cell.y)
        })?;
        Some((frame.level, frame.drop_origin))
    }

    /// Whether every level is drawn and no newer one is being built.
    pub fn is_settled(&self) -> bool {
        !self.over
            && self.batch.is_none()
            && !self.drawn.is_empty()
            && self.drawn.iter().all(Option::is_some)
            && self.building.iter().all(Option::is_none)
            && self.ready.iter().all(Option::is_none)
    }
}

/// Where a level is placed: its centre, from the origin.
pub fn level_position(frame: &LevelFrame, origin: GroundOrigin) -> Vec3 {
    let corner = origin.0.origin();
    Vec3::new(
        (i64::from(frame.centre.0) - i64::from(corner.x)) as f32 * CELL_METRES,
        0.0,
        (i64::from(frame.centre.1) - i64::from(corner.y)) as f32 * CELL_METRES,
    )
}

/// What to do with a level's built mesh this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Swap {
    /// Nothing built, or built for the new drop origin and waiting for
    /// the other levels.
    Hold,
    /// Draw it in place of the level's old mesh.
    Draw,
    /// Built for a drop origin already left behind.
    Discard,
}

/// Which built levels to draw, given the drop origin of the drawn levels
/// (`None` before any is drawn), each level's built mesh's drop origin and
/// the focus's drop origin now. A mesh with the drawn drop origin is drawn
/// at once. Once the drop origin has moved, the new meshes are held until
/// every level has one, then drawn together, so the levels never show two
/// different drops side by side.
fn swaps(
    drawn: Option<(i32, i32)>,
    ready: &[Option<(i32, i32)>],
    new_drop: (i32, i32),
) -> Vec<Swap> {
    let all_new = drawn != Some(new_drop) && ready.iter().all(|r| *r == Some(new_drop));
    let mut drawn = drawn;
    ready
        .iter()
        .map(|ready| match *ready {
            None => Swap::Hold,
            Some(drop) if all_new || drawn.is_none_or(|d| d == drop) => {
                drawn = Some(drop);
                Swap::Draw
            }
            Some(drop) if drop == new_drop => Swap::Hold,
            Some(_) => Swap::Discard,
        })
        .collect()
}

/// Starts building a level on a background task.
fn build_level(key: BuildKey, sun_dir: Vec3, ground: &Ground, far: &FarTerrain) -> Task<Vec<Mesh>> {
    let (gen, palette, stands, colours, heights) = (
        ground.gen.clone(),
        ground.palette.clone(),
        ground.stands.clone(),
        ground.colours.clone(),
        far.heights.clone(),
    );
    AsyncComputeTaskPool::get().spawn(async move {
        let frame = key.frame;
        let tile = level_reach(frame.level) * 2.0 / LEVEL_TILES as f32;
        let woods = (&*stands, key.blooming);
        mesh_level(&frame, &gen, woods, &colours, &heights, sun_dir)
            .tiles(tile)
            .iter()
            .map(|tile| to_bevy_mesh(tile, &palette))
            .collect()
    })
}

/// Puts a built level into the world.
fn spawn_level(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    material: &TerrainMaterial,
    (frame, origin): (LevelFrame, GroundOrigin),
    (tiles, visibility): (Vec<Mesh>, Visibility),
) -> Entity {
    commands
        .spawn((
            Transform::from_translation(level_position(&frame, origin)),
            visibility,
            FarLevel(frame),
        ))
        .with_children(|level| {
            for tile in tiles {
                level.spawn((
                    Mesh3d(meshes.add(tile)),
                    MeshMaterial3d(material.0.clone()),
                    Transform::default(),
                    // Its shadows are baked, and its coarse ground
                    // would shade the near ground it lies under.
                    NotShadowCaster,
                ));
            }
        })
        .id()
}

/// The finest level drawn under a view going `speed` metres a second, when a
/// batch takes `seconds` to build: fine enough to look like ground, and coarse
/// enough that the view does not run off it before the next is there.
fn over_level(speed: f32, seconds: f32, levels: u32) -> u32 {
    let coarsest = OVER_LEVELS.1.min(levels);
    (OVER_LEVELS.0.min(coarsest)..coarsest)
        .find(|&level| level_reach(level) * 0.5 > speed * seconds * 1.5)
        .unwrap_or(coarsest)
}

/// The finest and the coarsest that the finest level under a fast view may be.
/// PLACEHOLDER.
const OVER_LEVELS: (u32, u32) = (3, 6);

/// How close two suns are, as the cosine between them, for a level's far
/// shadows to do for both while the view goes by.
const SAME_SUN: f32 = 0.995;

/// Sees to the set of levels that takes the place of all those drawn, while
/// the view is carried over the country ([`super::time_lapse`]) and as it comes
/// down. True while it has the far terrain to itself.
fn stream_batches(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    far: &mut FarTerrain,
    sight: &BatchSight,
) -> bool {
    let BatchSight {
        ground,
        material,
        origin,
        stream,
        lapse,
        centre,
        near_radius,
        levels,
        sun_dir,
        blooming,
        dt,
    } = *sight;
    let wants_over = lapse.is_some_and(TimeLapse::wants_over);
    if !wants_over && !far.over && far.batch.is_none() {
        return false;
    }
    if let Some(batch) = far.batch.as_mut() {
        batch.seconds += dt;
        // One level a frame goes to the graphics card.
        let mut spawned = false;
        for (key, part) in &mut batch.parts {
            let Part::Building(task) = part else {
                continue;
            };
            if spawned {
                break;
            }
            if let Some(tiles) = check_ready(task) {
                let place = (key.frame, origin);
                let hidden = (tiles, Visibility::Hidden);
                *part = Part::Spawned(spawn_level(commands, meshes, material, place, hidden));
                spawned = true;
            }
        }
        let built = |(_, part): &(BuildKey, Part)| !matches!(part, Part::Building(_));
        // The near ground must be there to fill the hole.
        let filled = batch.over
            || stream.is_some_and(|s| s.streamer.is_ringed(batch.centre.chunk(), near_radius));
        if !spawned && filled && batch.parts.iter().all(built) {
            let batch = far.batch.take().expect("there is a batch");
            far.batch_seconds = batch.seconds;
            far.over = batch.over;
            let mut old: Vec<Entity> = far.drawn.drain(..).flatten().map(|(_, e)| e).collect();
            far.drawn.resize_with(levels as usize, || None);
            for (key, part) in batch.parts {
                let entity = match part {
                    Part::Building(_) => continue,
                    Part::Spawned(entity) => {
                        commands.entity(entity).insert(Visibility::Inherited);
                        entity
                    }
                    Part::Kept(entity) => {
                        old.retain(|&e| e != entity);
                        entity
                    }
                };
                if let Some(slot) = far.drawn.get_mut(key.frame.level as usize - 1) {
                    *slot = Some((key, entity));
                }
            }
            for entity in old {
                commands.entity(entity).despawn();
            }
        }
        return true;
    }
    let frames = if wants_over {
        let lapse = lapse.expect("it wants the coarse ground");
        let velocity = lapse.velocity();
        let speed = velocity.length() as f32 * CELL_METRES;
        // No further on than the way goes.
        let left = lapse.to().map_or(0.0, |to| {
            lapse.at().distance(DVec2::new(to.x.into(), to.y.into()))
        });
        let on = (velocity * f64::from(far.batch_seconds) * 1.3).clamp_length_max(left);
        let first = over_level(speed, far.batch_seconds, levels);
        let at = (lapse.at() + on).round().as_ivec2();
        let frames = over_frames(WorldCell::new(at.x, at.y), first, levels);
        // The levels drawn will do until the view is well on its way across
        // the finest of them.
        let finest = far.drawn.iter().flatten().next().map(|(key, _)| key.frame);
        if let (true, Some(finest)) = (far.over, finest) {
            let here = finest.centre;
            let off = DVec2::new(here.0.into(), here.1.into()).distance(at.as_dvec2());
            let reach = f64::from(level_reach(finest.level) / CELL_METRES);
            if off < reach * 0.3 && finest.level <= first {
                return true;
            }
        }
        (frames, WorldCell::new(at.x, at.y))
    } else {
        (frames(centre, near_radius, levels), centre)
    };
    let (frames, round) = frames;
    let sun = sun_dir.to_array().map(f32::to_bits);
    let parts = frames
        .into_iter()
        .map(|frame| {
            let key = BuildKey {
                frame,
                sun,
                blooming,
            };
            let same = far.drawn.iter().flatten().find(|(drawn, _)| {
                let was = Vec3::from_array(drawn.sun.map(f32::from_bits));
                let as_it_was = (drawn.frame, drawn.blooming) == (frame, blooming);
                as_it_was && was.dot(sun_dir) > SAME_SUN
            });
            match same {
                Some(&(key, entity)) => (key, Part::Kept(entity)),
                None => (key, Part::Building(build_level(key, sun_dir, ground, far))),
            }
        })
        .collect();
    // Anything half built was for the view as it was.
    far.building.iter_mut().for_each(|slot| *slot = None);
    far.ready.iter_mut().for_each(|slot| *slot = None);
    far.batch = Some(Batch {
        over: wants_over,
        centre: round,
        parts,
        seconds: 0.0,
    });
    true
}

/// What [`stream_batches`] goes by.
struct BatchSight<'a> {
    ground: &'a Ground,
    material: &'a TerrainMaterial,
    origin: GroundOrigin,
    stream: Option<&'a TerrainStream>,
    lapse: Option<&'a TimeLapse>,
    /// Where the near ground is.
    centre: WorldCell,
    near_radius: i32,
    levels: u32,
    sun_dir: Vec3,
    blooming: Blooming,
    dt: f32,
}

/// Rebuilds the levels whose square or sun has changed, one new build a
/// frame, and swaps each in when it is ready: at once when it has the
/// drawn levels' drop origin, and all together once every level is ready
/// when the drop origin has moved.
pub(crate) fn stream_far_terrain(
    mut commands: Commands,
    view: GroundView,
    far: Option<ResMut<FarTerrain>>,
    lighting: Option<Res<SurfaceLighting>>,
    (settings, world): (Res<Settings>, Option<Res<GameWorld>>),
    (lapse, time): (Option<Res<TimeLapse>>, Option<Res<Time>>),
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let GroundView {
        ground,
        material,
        origin,
        stream,
        focus,
    } = view;
    let (Some(ground), Some(focus), Some(origin), Some(mut far), Some(material)) =
        (ground, focus, origin, far, material)
    else {
        return;
    };
    let far = &mut *far;
    let graphics = settings.graphics();
    let levels = graphics.far_levels as usize;
    let sun_dir = lighting.map_or(PLACEHOLDER_SUN_DIR.normalize(), |l| l.sun_dir);
    let blooming = world.map_or([false; 2], |world| blooming(world.0.date.day_of_year));
    let near_radius = (stream.as_ref())
        .and_then(|stream| stream.near_radius)
        .unwrap_or(graphics.near_radius);
    let centre = (lapse.as_deref())
        .and_then(TimeLapse::ground_cell)
        .unwrap_or(focus.cell);
    let sight = BatchSight {
        ground: &ground,
        material: &material,
        origin: *origin,
        stream: stream.as_deref(),
        lapse: lapse.as_deref(),
        centre,
        near_radius,
        levels: graphics.far_levels,
        sun_dir,
        blooming,
        dt: time.map_or(0.0, |time| time.delta_secs()),
    };
    if stream_batches(&mut commands, &mut meshes, far, &sight) {
        return;
    }
    // The levels past a render distance just made shorter.
    for (_, level) in far.drawn.drain(levels.min(far.drawn.len())..).flatten() {
        commands.entity(level).despawn();
    }
    far.drawn.resize_with(levels, || None);
    far.building.resize_with(levels, || None);
    far.ready.resize_with(levels, || None);
    for level in 0..levels {
        let Some((key, task)) = far.building[level].as_mut() else {
            continue;
        };
        let Some(mesh) = check_ready(task) else {
            continue;
        };
        let key = *key;
        far.building[level] = None;
        far.ready[level] = Some((key, mesh));
    }
    let sun = sun_dir.to_array().map(f32::to_bits);
    let wanted: Vec<BuildKey> = frames(centre, near_radius, graphics.far_levels)
        .into_iter()
        .map(|frame| BuildKey {
            frame,
            sun,
            blooming,
        })
        .collect();
    let new_drop = wanted[0].frame.drop_origin;
    let drawn_drop = far
        .drawn
        .iter()
        .flatten()
        .map(|(key, _)| key.frame.drop_origin)
        .next();
    let ready: Vec<Option<(i32, i32)>> = far
        .ready
        .iter()
        .map(|ready| ready.as_ref().map(|(key, _)| key.frame.drop_origin))
        .collect();
    for (level, swap) in swaps(drawn_drop, &ready, new_drop).into_iter().enumerate() {
        match swap {
            Swap::Hold => {}
            Swap::Discard => far.ready[level] = None,
            Swap::Draw => {
                let Some((key, tiles)) = far.ready[level].take() else {
                    continue;
                };
                let place = (key.frame, *origin);
                let shown = (tiles, Visibility::Inherited);
                let entity = spawn_level(&mut commands, &mut meshes, &material, place, shown);
                if let Some((_, old)) = far.drawn[level].replace((key, entity)) {
                    commands.entity(old).despawn();
                }
            }
        }
    }
    for (level, key) in wanted.into_iter().enumerate() {
        let has = |slot: Option<BuildKey>| slot == Some(key);
        if has(far.drawn[level].map(|(k, _)| k))
            || has(far.building[level].as_ref().map(|(k, _)| *k))
            || has(far.ready[level].as_ref().map(|(k, _)| *k))
        {
            continue;
        }
        let task = build_level(key, sun_dir, &ground, far);
        far.building[level] = Some((key, task));
        break;
    }
}

#[cfg(test)]
mod tests;
