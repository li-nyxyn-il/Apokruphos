//! The far terrain (Pixel Vista roadmap steps 45 and 57, spec §2.1 and
//! §2.4): rings of coarser and coarser ground round the near terrain, out
//! to level 11, about 524 km either way.
//!
//! - **Levels.** Level `k` (1 to [`FAR_LEVELS`]) is a square grid of
//!   [`LEVEL_QUADS`] × [`LEVEL_QUADS`] quads, 2^`k` cells (2^(`k`+1) m)
//!   apart, with a square hole where the finer ground is: the near
//!   terrain's 7 × 7 chunks inside level 1, level `k` − 1 inside level `k`.
//!   Each level is centred on the focus, snapped to twice its own spacing,
//!   so its corners are corners of the next level's grid and every hole is
//!   exactly the square inside it.
//! - **Heights.** The core's [`ground_height_coarse`]: the painted height
//!   and the macro relief, without the local relief. Each level leaves out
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
//!   curvature seen from that vertex. A quad with two or more corners
//!   below the horizon toward the sun is flagged
//!   [`SURFACE_FLAG_FAR_SHADOW`], and the surface shader puts it in the
//!   shadow band. The sun is part of a level's build key, so a new sun
//!   rebuilds the levels (their heights come from the cache).
//!
//! Normals come from the flat heights, not the dropped ones, so a level's
//! shading does not change when the drop origin moves. A level is rebuilt
//! on a background task when its key changes, one new build a frame, and
//! the old one stays until the new one is ready.

use std::collections::BTreeMap;
use std::f32::consts::{FRAC_PI_4, SQRT_2, TAU};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use varif_core::{
    biome_of, ground_height_coarse, WorldCell, WorldGen, CHUNK_SIZE, STEP_METRES, SUB_STEPS,
};

use super::ground::{to_bevy_mesh, Ground, GroundOrigin, TerrainMaterial, ViewFocus};
use super::stream::VIEW_RADIUS;
use super::surface::{
    SurfaceLighting, PLACEHOLDER_SUN_DIR, SURFACE_FLAG_FAR_SHADOW, SURFACE_FLAG_SHADE_STEP,
    SURFACE_ID_GROUND, SURFACE_ID_SKIRT, SURFACE_ID_WATER,
};
use super::terrain::{TerrainColours, TerrainMesh, CELL_METRES};
use crate::render::palette::Palette;

/// The coarsest level drawn (the roadmap, step 57: out to level 11).
/// The spec's minimum-spec budget (§7) is 10 levels; this is the one
/// number to lower if the frame budget is not met.
pub const FAR_LEVELS: u32 = 11;

/// Quads across a level (spec §2.1: 256 × 256 vertices a level).
pub const LEVEL_QUADS: i32 = 256;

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

/// The near terrain's square for a focus: the 7 × 7 chunks round its
/// chunk, in cell corners.
pub fn near_square(focus: WorldCell) -> ((i32, i32), (i32, i32)) {
    let c = focus.chunk();
    (
        (
            (c.x - VIEW_RADIUS) * CHUNK_SIZE,
            (c.y - VIEW_RADIUS) * CHUNK_SIZE,
        ),
        (
            (c.x + VIEW_RADIUS + 1) * CHUNK_SIZE,
            (c.y + VIEW_RADIUS + 1) * CHUNK_SIZE,
        ),
    )
}

/// Every level's square for a focus, level 1 first.
pub fn frames(focus: WorldCell) -> Vec<LevelFrame> {
    let mut hole = near_square(focus);
    let drop_origin = (snap(focus.x, DROP_SNAP), snap(focus.y, DROP_SNAP));
    (1..=FAR_LEVELS)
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
/// A tile `(level, tx, ty)` holds [`ground_height_coarse`] at `level`, in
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
            ground_height_coarse(gen.seed, &gen.maps, cell, level)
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

/// [`ground_height_coarse`] at `level` for a cell on that level's lattice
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

/// True when a vertex with `horizon` is in the shadow of its horizon for
/// a sun toward `sun_dir`: the sun is below the horizon's elevation,
/// taken between the two azimuths either side of the sun's. Always true
/// with the sun below the flat horizon; never with it straight overhead.
pub fn in_horizon_shadow(horizon: &[f32; 8], sun_dir: Vec3) -> bool {
    if sun_dir.y <= 0.0 {
        return true;
    }
    let level = sun_dir.x.hypot(sun_dir.z);
    if level <= f32::EPSILON {
        return false;
    }
    let turn = sun_dir.z.atan2(sun_dir.x).rem_euclid(TAU) / FRAC_PI_4;
    let a = (turn.floor() as usize) % 8;
    let f = turn - turn.floor();
    let elevation = horizon[a] + (horizon[(a + 1) % 8] - horizon[a]) * f;
    sun_dir.y / level < elevation
}

/// Builds a level's mesh, its positions from its centre, its far shadows
/// for a sun toward `sun_dir`.
pub fn mesh_level(
    frame: &LevelFrame,
    gen: &WorldGen,
    _palette: &Palette,
    colours: &TerrainColours,
    cache: &Mutex<HeightCache>,
    sun_dir: Vec3,
) -> TerrainMesh {
    let n = (LEVEL_QUADS + 1) as usize;
    let s = frame.spacing;
    let LevelHeights { flat, shown } = level_ground(frame, gen, cache);
    let shadowed: Vec<bool> = horizons(frame, &flat)
        .iter()
        .map(|horizon| in_horizon_shadow(horizon, sun_dir))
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
                normal: [f32; 3],
                colour: u8,
                surface_id: u16,
                flags: u8| {
        let base = mesh.positions.len() as u32;
        for corner in corners {
            mesh.positions.push(corner);
            mesh.normals.push(normal);
            mesh.colours.push(colour);
            mesh.surface_ids.push(surface_id);
            mesh.flags.push(flags);
        }
        mesh.indices
            .extend([base, base + 3, base + 2, base, base + 2, base + 1]);
    };
    let corners_of = |i: i32, j: i32| [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
    for j in 0..LEVEL_QUADS {
        for i in 0..LEVEL_QUADS {
            let (x, y) = frame.cell(i, j);
            if frame.in_hole(x, y) {
                continue;
            }
            let corners = corners_of(i, j).map(|(ci, cj)| at(ci, cj, h(ci, cj)));
            // Lit from the flat ground, so the shading does not move with
            // the drop origin.
            let normal = quad_normal(&corners_of(i, j).map(|(ci, cj)| at(ci, cj, flat_h(ci, cj))));
            let middle = WorldCell::new(x + s / 2, y + s / 2);
            let (base, surface_id) =
                if ground_height_coarse(gen.seed, &gen.maps, middle, frame.level) <= 0 {
                    (colours.water, SURFACE_ID_WATER)
                } else {
                    let colour = biome_of(gen.seed, middle, &gen.maps)
                        .and_then(|biome| colours.biomes.get(biome).copied())
                        .unwrap_or(colours.unpainted);
                    (colour, SURFACE_ID_GROUND)
                };
            let dark = corners_of(i, j)
                .iter()
                .filter(|&&(ci, cj)| shadowed[cj as usize * n + ci as usize])
                .count();
            let flags = if dark >= 2 {
                SURFACE_FLAG_FAR_SHADOW
            } else {
                0
            };
            quad(&mut mesh, corners, normal, base, surface_id, flags);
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
            normal,
            colours.rock,
            SURFACE_ID_SKIRT,
            SURFACE_FLAG_SHADE_STEP,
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

/// The upward normal of a quad, from its two triangles.
fn quad_normal(c: &[[f32; 3]; 4]) -> [f32; 3] {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let a = cross(sub(c[3], c[0]), sub(c[2], c[0]));
    let b = cross(sub(c[2], c[0]), sub(c[1], c[0]));
    let v = [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if length == 0.0 {
        [0.0, 1.0, 0.0]
    } else {
        [v[0] / length, v[1] / length, v[2] / length]
    }
}

/// Marks a drawn level of the far terrain.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FarLevel(pub LevelFrame);

/// What a level is built for: its square and the sun (as bits).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BuildKey {
    frame: LevelFrame,
    sun: [u32; 3],
}

/// The far terrain's levels: what is drawn, what is being built, what is
/// built and waiting for the rest of its drop origin, and the height
/// tiles.
#[derive(Resource)]
pub struct FarTerrain {
    drawn: Vec<Option<(BuildKey, Entity)>>,
    building: Vec<Option<(BuildKey, Task<TerrainMesh>)>>,
    ready: Vec<Option<(BuildKey, TerrainMesh)>>,
    heights: Arc<Mutex<HeightCache>>,
}

impl Default for FarTerrain {
    fn default() -> Self {
        Self {
            drawn: Vec::new(),
            building: Vec::new(),
            ready: Vec::new(),
            heights: Arc::new(Mutex::new(HeightCache::default())),
        }
    }
}

impl FarTerrain {
    /// The height tile cache the levels are built from.
    pub fn heights(&self) -> &Arc<Mutex<HeightCache>> {
        &self.heights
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

/// Rebuilds the levels whose square or sun has changed, one new build a
/// frame, and swaps each in when it is ready: at once when it has the
/// drawn levels' drop origin, and all together once every level is ready
/// when the drop origin has moved.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stream_far_terrain(
    mut commands: Commands,
    ground: Option<Res<Ground>>,
    focus: Option<Res<ViewFocus>>,
    origin: Option<Res<GroundOrigin>>,
    far: Option<ResMut<FarTerrain>>,
    material: Option<Res<TerrainMaterial>>,
    lighting: Option<Res<SurfaceLighting>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let (Some(ground), Some(focus), Some(origin), Some(mut far), Some(material)) =
        (ground, focus, origin, far, material)
    else {
        return;
    };
    let far = &mut *far;
    let levels = FAR_LEVELS as usize;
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
    let sun_dir = lighting.map_or(PLACEHOLDER_SUN_DIR.normalize(), |l| l.sun_dir);
    let sun = sun_dir.to_array().map(f32::to_bits);
    let wanted: Vec<BuildKey> = frames(focus.cell)
        .into_iter()
        .map(|frame| BuildKey { frame, sun })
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
                let Some((key, mesh)) = far.ready[level].take() else {
                    continue;
                };
                let entity = commands
                    .spawn((
                        Mesh3d(meshes.add(to_bevy_mesh(&mesh, &ground.palette))),
                        MeshMaterial3d(material.0.clone()),
                        Transform::from_translation(level_position(&key.frame, *origin)),
                        FarLevel(key.frame),
                    ))
                    .id();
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
        let (gen, palette, colours, heights) = (
            ground.gen.clone(),
            ground.palette.clone(),
            ground.colours.clone(),
            far.heights.clone(),
        );
        let frame = key.frame;
        let task = AsyncComputeTaskPool::get()
            .spawn(async move { mesh_level(&frame, &gen, &palette, &colours, &heights, sun_dir) });
        far.building[level] = Some((key, task));
        break;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::view3d::ground::tests::slice_ground;
    use varif_core::{BiomeMap, HeightMap, RoadTrack};

    fn foci(gen: &WorldGen) -> Vec<WorldCell> {
        gen.roads
            .lines
            .iter()
            .flat_map(|line| {
                let track = RoadTrack::of(line);
                [1, 5].map(|share| track.cell_at(track.length() * share / 7))
            })
            .chain([
                WorldCell::new(0, 0),
                WorldCell::new(-7, 12345),
                WorldCell::new(1_000_003, -999),
            ])
            .collect()
    }

    /// Each level's hole is the square inside it, on its own grid, and
    /// well inside its outer square.
    #[test]
    fn the_levels_nest_on_each_others_grids() {
        let gen = slice_ground();
        for focus in foci(&gen) {
            let frames = frames(focus);
            assert_eq!(frames.len(), FAR_LEVELS as usize);
            let mut inner = near_square(focus);
            for frame in &frames {
                assert_eq!((frame.hole_min, frame.hole_max), inner);
                let s = frame.spacing;
                for v in [
                    frame.hole_min.0,
                    frame.hole_min.1,
                    frame.hole_max.0,
                    frame.hole_max.1,
                ] {
                    assert_eq!(
                        v.rem_euclid(s),
                        0,
                        "the hole is on level {}'s grid",
                        frame.level
                    );
                }
                for v in [
                    frame.outer_min.0,
                    frame.outer_min.1,
                    frame.outer_max.0,
                    frame.outer_max.1,
                ] {
                    assert_eq!(
                        v.rem_euclid(2 * s),
                        0,
                        "the outer square is on the next level's grid"
                    );
                }
                assert!(
                    frame.outer_min.0 + 2 * s <= frame.hole_min.0
                        && frame.hole_max.0 + 2 * s <= frame.outer_max.0
                );
                assert!(
                    frame.outer_min.1 + 2 * s <= frame.hole_min.1
                        && frame.hole_max.1 + 2 * s <= frame.outer_max.1
                );
                inner = (frame.outer_min, frame.outer_max);
            }
        }
    }

    /// Done when (Pixel Vista roadmap step 45), between far levels: where
    /// a level's outer edge meets the next level's hole, every vertex of
    /// the finer level lies on the coarser level's edge: no cracks.
    #[test]
    fn each_level_meets_the_next_with_no_crack() {
        let gen = slice_ground();
        let focus = RoadTrack::of(&gen.roads.lines[0]).cell_at(40);
        assert_no_cracks(&gen, focus, 3);
    }

    /// The same on mountains (step 56), where every far level has macro
    /// ridges and each drops the octave finer than its spacing: the levels
    /// still share their edges.
    #[test]
    fn levels_meet_with_no_crack_on_mountains() {
        let mut gen = slice_ground();
        let grid = gen.maps.height.grid;
        let pixels = (grid.width * grid.height) as usize;
        gen.maps.height = HeightMap::new(
            grid,
            0,
            8000,
            vec![HeightMap::grey_for(0, 8000, 3500); pixels],
        );
        gen.maps.biome = BiomeMap::new(grid, &vec![None; pixels]);
        let focus = RoadTrack::of(&gen.roads.lines[0]).cell_at(40);
        assert_no_cracks(&gen, focus, FAR_LEVELS as usize - 1);
    }

    /// The cache gives the heights the core does, whatever its budget:
    /// with room for every tile, and with room for one at a time.
    #[test]
    fn cached_heights_are_the_cores_heights() {
        let gen = slice_ground();
        let focus = RoadTrack::of(&gen.roads.lines[0]).cell_at(40);
        let frame = frames(focus)[2];
        let roomy = Mutex::new(HeightCache::default());
        let tight = Mutex::new(HeightCache::new(1));
        let a = level_ground(&frame, &gen, &roomy);
        let b = level_ground(&frame, &gen, &tight);
        assert_eq!(a.flat, b.flat);
        assert_eq!(a.shown, b.shown);
        // Built again from a warm cache: the same.
        assert_eq!(level_ground(&frame, &gen, &roomy).shown, a.shown);
        let tight = tight.into_inner().unwrap();
        assert_eq!(tight.len(), 1, "a one-byte budget keeps only the last tile");
        let roomy = roomy.into_inner().unwrap();
        assert!(roomy.len() > 1 && roomy.bytes() <= HEIGHT_CACHE_BYTES);
        // Away from the geomorphed rings, a flat height is the core's own.
        let n = LEVEL_QUADS + 1;
        let metres = |sub: i32| sub as f32 / SUB_STEPS as f32 * STEP_METRES as f32;
        for (i, j) in [(2, 2), (40, 77), (128, 128), (254, 3), (200, 254)] {
            let (x, y) = frame.cell(i, j);
            let core = ground_height_coarse(gen.seed, &gen.maps, WorldCell::new(x, y), frame.level);
            let v = (j * n + i) as usize;
            assert_eq!(a.flat[v], metres(core));
            assert_eq!(
                a.shown[v],
                metres(core) - curvature_drop((x, y), frame.drop_origin)
            );
        }
    }

    /// The cache holds to its budget, dropping the least recently used.
    #[test]
    fn the_cache_drops_the_least_recently_used_tile() {
        let gen = slice_ground();
        let tile = (TILE_VERTICES * TILE_VERTICES) as usize * std::mem::size_of::<i32>();
        let cache = Mutex::new(HeightCache::new(2 * tile));
        let (a, b, c) = ((1, 0, 0), (1, 1, 0), (1, 2, 0));
        cached_tile(&cache, &gen, a);
        cached_tile(&cache, &gen, b);
        cached_tile(&cache, &gen, a);
        cached_tile(&cache, &gen, c);
        let mut cache = cache.into_inner().unwrap();
        assert_eq!(cache.bytes(), 2 * tile);
        assert!(cache.get(a).is_some() && cache.get(c).is_some());
        assert!(cache.get(b).is_none(), "b was the least recently used");
    }

    /// Done when (roadmap step 57), the spec's curvature: d²/2R sinks an
    /// 8 km peak at about 320 km.
    #[test]
    fn the_curvature_drop_sinks_an_8_km_peak_at_320_km() {
        let km = |k: i32| k * 500; // cells
        assert_eq!(curvature_drop((7, -3), (7, -3)), 0.0);
        let drop = curvature_drop((km(320), 0), (0, 0));
        assert!((8000.0..8100.0).contains(&drop), "{drop} m at 320 km");
        assert_eq!(curvature_drop((0, km(320)), (0, 0)), drop);
        assert_eq!(curvature_drop((-km(320), 0), (0, 0)), drop);
        // Every level shares one drop origin, near the focus.
        for focus in [WorldCell::new(0, 0), WorldCell::new(1_000_003, -999)] {
            let frames = frames(focus);
            let origin = frames[0].drop_origin;
            assert!(frames.iter().all(|f| f.drop_origin == origin));
            assert!((origin.0 - focus.x).abs() <= DROP_SNAP / 2);
            assert!((origin.1 - focus.y).abs() <= DROP_SNAP / 2);
            assert!(curvature_drop((focus.x, focus.y), origin) < 0.02);
        }
        // Level 11 reaches past 300 km either way.
        let last = frames(WorldCell::new(0, 0))[FAR_LEVELS as usize - 1];
        assert_eq!(last.level, 11);
        assert!(last.outer_max.0 as f32 * CELL_METRES > 300_000.0);
    }

    /// A ridge shades the ground on its far side from a low sun, and not
    /// from a high one or from the other side.
    #[test]
    fn a_ridge_casts_a_far_shadow() {
        let frame = frames(WorldCell::new(0, 0))[0];
        let n = LEVEL_QUADS + 1;
        // A wall 200 m high along column 150, on flat ground.
        let flat: Vec<f32> = (0..n * n)
            .map(|v| if v % n == 150 { 200.0 } else { 0.0 })
            .collect();
        let horizons = horizons(&frame, &flat);
        let quad = frame.spacing as f32 * CELL_METRES;
        // Eight quads west of the wall, looking east: 200 m over 8 quads.
        let west = horizons[(100 * n + 142) as usize];
        let rise = 200.0 / (8.0 * quad);
        assert!((west[0] - rise).abs() < 1e-3, "{} vs {rise}", west[0]);
        let low_east = Vec3::new(1.0, 0.5 * rise, 0.0).normalize();
        let high_east = Vec3::new(1.0, 2.0 * rise, 0.0).normalize();
        let low_west = Vec3::new(-1.0, 0.5 * rise, 0.0).normalize();
        assert!(in_horizon_shadow(&west, low_east));
        assert!(!in_horizon_shadow(&west, high_east));
        assert!(!in_horizon_shadow(&west, low_west));
        assert!(!in_horizon_shadow(&west, Vec3::Y));
        assert!(in_horizon_shadow(&west, Vec3::new(0.0, -1.0, 0.0)));
        // Past the last sample (64 quads), the wall is out of reach.
        let far_west = horizons[(100 * n + 50) as usize];
        assert!(!in_horizon_shadow(&far_west, low_east));
        // East of the wall, the low east sun is clear.
        assert!(!in_horizon_shadow(
            &horizons[(100 * n + 160) as usize],
            low_east
        ));
        // On flat ground the planet's curve drops the horizon below level.
        assert!(horizons[(100 * n + 20) as usize].iter().all(|&h| h <= 0.0));
    }

    /// The flag reaches the mesh: with the sun below the horizon every
    /// ground quad is in far shadow, with it overhead none is.
    #[test]
    fn far_shadows_are_baked_into_the_level_mesh() {
        let gen = slice_ground();
        let palette = Palette::bundled();
        let colours = TerrainColours::new(&palette, &gen.maps.table);
        let frame = frames(gen.roads.lines[0].start())[0];
        let cache = Mutex::new(HeightCache::default());
        let shadowed = |sun: Vec3| {
            let mesh = mesh_level(&frame, &gen, &palette, &colours, &cache, sun);
            let ground: Vec<u8> = mesh
                .flags
                .iter()
                .zip(&mesh.surface_ids)
                .filter(|(_, &id)| id != SURFACE_ID_SKIRT)
                .map(|(&flags, _)| flags)
                .collect();
            let dark = ground
                .iter()
                .filter(|&&f| f & SURFACE_FLAG_FAR_SHADOW != 0)
                .count();
            (dark, ground.len())
        };
        let (dark, all) = shadowed(Vec3::new(0.3, -0.2, 0.1).normalize());
        assert_eq!(dark, all);
        assert_eq!(shadowed(Vec3::Y).0, 0);
    }

    /// The drawn levels' drop origin changes only all at once.
    #[test]
    fn a_new_drop_origin_swaps_in_all_levels_together() {
        use Swap::{Discard, Draw, Hold};
        let (old, new, older) = (Some((0, 0)), (256, 0), (512, 0));
        // Before anything is drawn, each level is drawn as it comes.
        assert_eq!(swaps(None, &[Some(new), None], new), [Draw, Hold]);
        // With the drawn origin, at once.
        assert_eq!(swaps(old, &[None, Some((0, 0))], new), [Hold, Draw]);
        // A new origin waits for every level, then all go in together.
        assert_eq!(swaps(old, &[Some(new), None, Some(new)], new), [Hold; 3]);
        assert_eq!(swaps(old, &[Some(new); 3], new), [Draw; 3]);
        // An origin left behind is thrown away.
        assert_eq!(swaps(old, &[Some(older), Some(new)], new), [Discard, Hold]);
        // Once drawn, a level for the new origin goes in at once.
        assert_eq!(swaps(Some(new), &[Some(new), None], new), [Draw, Hold]);
    }

    /// Roadmap step 57's budget, checked where it can be without a GPU:
    /// every level drawn at once stays under the minimum spec's 2 M
    /// triangles a frame (spec §7). The frame time is for the machine.
    #[test]
    fn the_far_terrain_fits_the_triangle_budget() {
        let mut total = 0;
        for frame in frames(WorldCell::new(0, 0)) {
            let span = (frame.hole_max.0 - frame.hole_min.0) / frame.spacing;
            let quads = LEVEL_QUADS * LEVEL_QUADS - span * span + 4 * span;
            total += 2 * quads;
        }
        println!("far terrain: {total} triangles over {FAR_LEVELS} levels");
        assert!(total <= 1_200_000, "{total} triangles");
    }

    /// Checks the first `pairs` pairs of next-door levels round `focus`.
    fn assert_no_cracks(gen: &WorldGen, focus: WorldCell, pairs: usize) {
        let frames = frames(focus);
        let n = (LEVEL_QUADS + 1) as usize;
        for pair in frames.windows(2).take(pairs) {
            let (fine, coarse) = (&pair[0], &pair[1]);
            let (hf, hc) = (level_heights(fine, gen), level_heights(coarse, gen));
            // The coarse level's height at a cell corner on one of its grid
            // edges, along that edge.
            let coarse_at = |x: i32, y: i32| {
                let s = coarse.spacing;
                let (fx, fy) = (
                    (x - coarse.outer_min.0) as f32 / s as f32,
                    (y - coarse.outer_min.1) as f32 / s as f32,
                );
                let (i0, j0) = (fx.floor() as usize, fy.floor() as usize);
                let (tx, ty) = (fx - i0 as f32, fy - j0 as f32);
                let h = |i: usize, j: usize| hc[j * n + i];
                if ty == 0.0 {
                    h(i0, j0) + (h((i0 + 1).min(n - 1), j0) - h(i0, j0)) * tx
                } else {
                    h(i0, j0) + (h(i0, (j0 + 1).min(n - 1)) - h(i0, j0)) * ty
                }
            };
            let last = n - 1;
            let mut checked = 0;
            for j in 0..n {
                for i in 0..n {
                    if !(i == 0 || j == 0 || i == last || j == last) {
                        continue;
                    }
                    let x = fine.outer_min.0 + i as i32 * fine.spacing;
                    let y = fine.outer_min.1 + j as i32 * fine.spacing;
                    let gap = (hf[j * n + i] - coarse_at(x, y)).abs();
                    assert!(
                        gap < 1e-3,
                        "level {} at ({x}, {y}) is {gap} m off level {}",
                        fine.level,
                        coarse.level
                    );
                    checked += 1;
                }
            }
            assert_eq!(checked, 4 * (n - 1));
        }
    }

    /// Done when (Pixel Vista roadmap step 45), against the near terrain:
    /// level 1's skirt hangs below the near terrain's edge all the way
    /// round, at every cell corner of the edge, round the start of every
    /// shaped road. Looking out from inside, no gap shows between them.
    #[test]
    fn level_one_meets_the_near_terrain_with_no_gap() {
        use std::collections::BTreeMap;
        let gen = slice_ground();
        for line in &gen.roads.lines {
            let focus = line.start();
            let frame = frames(focus)[0];
            let heights = level_heights(&frame, &gen);
            let n = (LEVEL_QUADS + 1) as usize;
            let s = frame.spacing;
            let mut chunks = BTreeMap::new();
            let mut cell_height = |x: i32, y: i32| {
                let cell = WorldCell::new(x, y);
                let chunk = chunks
                    .entry(cell.chunk())
                    .or_insert_with(|| gen.chunk(cell.chunk()));
                let (cx, cy) = cell.in_chunk();
                f32::from(chunk.height(cx, cy)) * STEP_METRES as f32
            };
            let (min, max) = (frame.hole_min, frame.hole_max);
            let mut border = Vec::new();
            for x in min.0..=max.0 {
                border.push((x, min.1));
                border.push((x, max.1));
            }
            for y in min.1..=max.1 {
                border.push((min.0, y));
                border.push((max.0, y));
            }
            for (x, y) in border {
                // Level 1's edge here, along its grid line.
                let (fx, fy) = (
                    (x - frame.outer_min.0) as f32 / s as f32,
                    (y - frame.outer_min.1) as f32 / s as f32,
                );
                let (i0, j0) = (fx.floor() as usize, fy.floor() as usize);
                let h = |i: usize, j: usize| heights[j * n + i];
                let edge = if fx.fract() != 0.0 {
                    h(i0, j0) + (h(i0 + 1, j0) - h(i0, j0)) * fx.fract()
                } else if fy.fract() != 0.0 {
                    h(i0, j0) + (h(i0, j0 + 1) - h(i0, j0)) * fy.fract()
                } else {
                    h(i0, j0)
                };
                // The near terrain's corner here is at least the lowest of
                // the four cells round it.
                let lowest = [(x - 1, y - 1), (x, y - 1), (x - 1, y), (x, y)]
                    .into_iter()
                    .map(|(cx, cy)| cell_height(cx, cy))
                    .fold(f32::MAX, f32::min);
                assert!(
                    edge - frame.skirt() <= lowest,
                    "near {} to {}: the skirt at ({x}, {y}) stops at {} m, above the near ground at {lowest} m",
                    line.from,
                    line.to,
                    edge - frame.skirt()
                );
            }
        }
    }

    #[test]
    fn a_level_mesh_leaves_its_hole_open_and_hangs_a_skirt() {
        let gen = slice_ground();
        let palette = Palette::bundled();
        let colours = TerrainColours::new(&palette, &gen.maps.table);
        let frame = frames(gen.roads.lines[0].start())[1];
        let mesh = mesh_level(
            &frame,
            &gen,
            &palette,
            &colours,
            &Mutex::new(HeightCache::default()),
            PLACEHOLDER_SUN_DIR.normalize(),
        );
        let hole_quads = ((frame.hole_max.0 - frame.hole_min.0) / frame.spacing).pow(2);
        let skirt_quads = 4 * (frame.hole_max.0 - frame.hole_min.0) / frame.spacing;
        assert_eq!(
            mesh.indices.len() as i32,
            6 * (LEVEL_QUADS * LEVEL_QUADS - hole_quads + skirt_quads)
        );
        assert!(mesh
            .colours
            .iter()
            .all(|&c| usize::from(c) < palette.swatches.len()));
    }
}
