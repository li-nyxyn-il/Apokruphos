//! The near terrain's mesh (Pixel Vista roadmap step 44, spec §2.2): one
//! mesh per 32 × 32 chunk, built from the chunk the core generates
//! ([`varif_core::WorldGen::chunk`]), so it is exactly the ground the
//! simulation walks on.
//!
//! - **Smooth ground.** Each cell has a height at each of its four corners.
//!   Around a corner, the cells that join smoothly (next-door ground within
//!   a step) share one value there: the mean of their heights. So gentle
//!   ground is one smooth surface.
//! - **Cliff faces.** Where two next-door cells do not share their corner
//!   values, a face closes the gap between them. Where they cannot be
//!   walked between (more than a step apart), it is drawn in the region's
//!   rock: what you cannot walk across is visibly a ledge. A ledge runs
//!   slantwise across the corners of its cells and is worn back under its lip
//!   ([`shape`]), which nothing but the view knows of.
//! - **Water.** The ground under water is its bed, as deep as
//!   [`crate::wading`] has it, and the water is a mesh of its own over it
//!   ([`mesh_water`]). The shore is where the two cross, so it does not follow
//!   the cells. Shallow water shows the bed through a dither.
//! - **Grounds.** A triangle holds two grounds and how much of each shows at
//!   its corners ([`paint`]), picked between texel by texel in the shader: so
//!   shores, biome borders and rocky slopes run into each other ([`shore`]).
//! - **Flat tops.** Bridge, stairs and town stamp cells keep their own height
//!   at every corner, so they are flat at their exact step.
//! - **Roads.** A road lies on the smooth ground and is drawn as one band
//!   along its line ([`super::road_band`]), not cell by cell.
//! - **Seams.** A corner's value depends only on the world cells around it,
//!   never on which chunk is asking, and each chunk closes the gaps on the
//!   east and south edges of its cells, its far borders included. Two
//!   chunks built apart therefore meet with no holes.
//!
//! Colours are unshaded base palette indices, paired with per-face surface
//! material IDs and flags; index-space banded lighting and world-anchored
//! texels run in `surface.wesl` (step 46). Heights are in metres
//! ([`varif_core::STEP_METRES`] a step) and positions are 2 m a cell, from
//! the chunk's top-left corner: x east, y up, z south.

use std::collections::BTreeMap;
use std::sync::Arc;

use varif_core::{
    cell_walkable, is_ford, BiomeTable, Chunk, ChunkCoord, WorldCell, BRIDGE, CHUNK_SIZE, STAIRS,
    STAMP, STEP_METRES, WATER,
};

use bevy::math::{DVec2, Vec2};

use super::road_band::RoadBand;
use super::surface::{
    SURFACE_FLAG_SHADE_STEP, SURFACE_ID_BRIDGE, SURFACE_ID_CLIFF, SURFACE_ID_GROUND,
    SURFACE_ID_ROAD, SURFACE_ID_STAIRS, SURFACE_ID_STAMP, SURFACE_ID_WALL, SURFACE_ID_WATER,
};
use super::terrain_textures::{bundled_terrain_textures, TerrainTextureLookup};
use crate::render::palette::Palette;
use crate::wading::{bundled_transitions, corner_depth, open_water};

pub(crate) mod paint;
mod shape;
pub(crate) mod shore;

use paint::{Grounds, Paint, Piece, Transitional};
use shape::{is_ledge, Column};
pub use shore::Setting;

/// Metres along one side of a cell (spec §2.1: 2 m per cell).
pub const CELL_METRES: f32 = 2.0;

/// Metres along one side of a chunk.
pub const CHUNK_METRES: f32 = CELL_METRES * CHUNK_SIZE as f32;

/// Metres in one height step.
pub const STEP_HEIGHT: f32 = STEP_METRES as f32;

const SIDE: i32 = CHUNK_SIZE;

/// The flags of a cell that is drawn as a flat top at its own height.
const FLAT: u8 = BRIDGE | STAIRS | STAMP;

/// Whether a cell with these flags is drawn flat. A stream's shallow water
/// slopes with its bed.
fn flat(flags: u8) -> bool {
    flags & FLAT != 0 && !is_ford(flags)
}

/// A chunk and the eight around it, which its mesh reads along its edges.
#[derive(Clone)]
pub struct Neighbourhood {
    /// Row by row from the north-west: index `(dy + 1) * 3 + (dx + 1)`.
    chunks: [Arc<Chunk>; 9],
}

impl Neighbourhood {
    /// The chunks around `centre`, from `get`. `None` if any is missing.
    pub fn gather(
        centre: ChunkCoord,
        mut get: impl FnMut(ChunkCoord) -> Option<Arc<Chunk>>,
    ) -> Option<Neighbourhood> {
        let mut chunks = Vec::with_capacity(9);
        for dy in -1..=1 {
            for dx in -1..=1 {
                chunks.push(get(ChunkCoord::new(centre.x + dx, centre.y + dy))?);
            }
        }
        let chunks: [Arc<Chunk>; 9] = chunks.try_into().ok()?;
        Some(Neighbourhood { chunks })
    }

    /// The middle chunk, the one meshed.
    pub fn centre(&self) -> &Chunk {
        &self.chunks[4]
    }

    /// The chunk holding cell `(x, y)`, counted from the middle chunk's
    /// top-left cell one chunk out either way, and the cell inside it.
    fn locate(&self, x: i32, y: i32) -> (&Chunk, u32, u32) {
        let (dx, dy) = (x.div_euclid(SIDE), y.div_euclid(SIDE));
        assert!((-1..=1).contains(&dx) && (-1..=1).contains(&dy));
        let chunk = &self.chunks[((dy + 1) * 3 + (dx + 1)) as usize];
        (chunk, x.rem_euclid(SIDE) as u32, y.rem_euclid(SIDE) as u32)
    }

    /// The height and flags of cell `(x, y)`, as [`Neighbourhood::locate`]
    /// counts it. A town's open country is drawn as the land round it is, so
    /// it does not count as [`STAMP`] here.
    pub(crate) fn cell(&self, x: i32, y: i32) -> (i16, u8) {
        let (chunk, lx, ly) = self.locate(x, y);
        let flags = chunk.flags(lx, ly);
        let country = chunk.country(lx, ly);
        (
            chunk.height(lx, ly),
            if country { flags & !STAMP } else { flags },
        )
    }

    /// The world cell of `(x, y)`, counted as [`Neighbourhood::locate`] does.
    fn in_world(&self, x: i32, y: i32) -> WorldCell {
        self.centre().coord.origin().offset(x, y)
    }
}

/// The palette colours the terrain is drawn in, as palette indices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerrainColours {
    /// Each biome's map colour, by its place in the biome table.
    pub biomes: Vec<u8>,
    /// Each overlay's map colour, by its place in the biome table: farmland and
    /// marsh, drawn in place of the biome's.
    pub overlays: Vec<u8>,
    /// Land with no biome.
    pub unpainted: u8,
    /// Rock in the skirts under the far terrain and of ground with no biome.
    pub rock: u8,
    pub road: u8,
    pub bridge: u8,
    pub stairs: u8,
    /// A town stamp's open ground.
    pub stamp: u8,
    /// A town stamp's blocked cells (its walls and buildings, until the
    /// building kit of step 63 stands on them).
    pub wall: u8,
    pub water: u8,
    /// Per-biome, overlay and surface 1-based texture-array layer indices.
    pub textures: TerrainTextureLookup,
    /// Rock, shores and water, by biome and by kind of water.
    pub transitional: Transitional,
}

impl TerrainColours {
    /// The colours for `table`'s biomes. Every biome map colour is a
    /// colour in the loaded palette; one that is not is drawn in its
    /// nearest.
    pub fn new(palette: &Palette, table: &BiomeTable) -> TerrainColours {
        let named = |name: &str| {
            palette
                .swatches
                .iter()
                .position(|swatch| swatch.name == name)
                .unwrap_or_else(|| panic!("the palette has no colour called {name}"))
                as u8
        };
        let all = &[
            crate::render::palette::SwatchMode::Core,
            crate::render::palette::SwatchMode::Day,
            crate::render::palette::SwatchMode::Night,
        ];
        let swatch = |colour: &String| palette.nearest(hex_rgb(colour), all);
        let mapping = bundled_terrain_textures();
        let textures = TerrainTextureLookup::new(&mapping, table);
        let ground =
            |b: &varif_core::Biome| swatch(mapping.biome_grounds.get(&b.key).unwrap_or(&b.colour));
        TerrainColours {
            biomes: table.biomes.iter().map(ground).collect(),
            overlays: table.overlays.iter().map(|o| swatch(&o.colour)).collect(),
            unpainted: named("Granite Mid"),
            rock: named("Granite Mid"),
            road: named("Sandstone"),
            bridge: named("Antique Bronze"),
            stairs: named("Sun Stone"),
            stamp: named("Cold Ashlar"),
            wall: named("Cliff Teal"),
            water: named("River Teal"),
            transitional: Transitional::new(
                palette,
                table,
                &mapping,
                &textures,
                named("Granite Mid"),
            ),
            textures,
        }
    }

    /// The swatch of open ground: its overlay's, farmland or marsh, where one
    /// lies on it, or else its biome's.
    pub fn ground(&self, biome: Option<usize>, overlay: Option<usize>) -> u8 {
        overlay
            .and_then(|overlay| self.overlays.get(overlay))
            .or_else(|| biome.and_then(|biome| self.biomes.get(biome)))
            .copied()
            .unwrap_or(self.unpainted)
    }

    /// What a cell of a town, or of a road where it runs over the cell
    /// (`on_road`), is drawn in, and its surface ID. `None` for open country,
    /// whose ground [`TerrainColours::open_ground`] picks.
    fn made_ground(
        &self,
        chunk: &Chunk,
        x: u32,
        y: u32,
        on_road: bool,
    ) -> Option<(Grounds<3>, u16)> {
        let flags = chunk.flags(x, y);
        let town = flags & STAMP != 0 && !chunk.country(x, y);
        if !town && !on_road {
            return None;
        }
        let (colour, id, layer) = if flags & STAIRS != 0 {
            (self.stairs, SURFACE_ID_STAIRS, self.textures.stairs)
        } else if town && flags & WATER != 0 {
            (self.water, SURFACE_ID_WATER, 0)
        } else if town && cell_walkable(flags) {
            (self.stamp, SURFACE_ID_STAMP, self.textures.town_ground)
        } else if town {
            (self.wall, SURFACE_ID_WALL, self.textures.wall)
        } else if flags & WATER != 0 {
            (self.bridge, SURFACE_ID_BRIDGE, self.textures.bridge)
        } else {
            (self.road, SURFACE_ID_ROAD, self.textures.road)
        };
        let paint = Paint {
            colour,
            layer,
            tint: false,
        };
        Some((Grounds::plain(paint, 0), id))
    }
}

/// `#RRGGBB` as bytes; black if it does not read.
fn hex_rgb(hex: &str) -> [u8; 3] {
    let hex = hex.trim_start_matches('#');
    let byte = |i: usize| {
        hex.get(i..i + 2)
            .and_then(|pair| u8::from_str_radix(pair, 16).ok())
            .unwrap_or(0)
    };
    [byte(0), byte(2), byte(4)]
}

/// A chunk's terrain mesh, ready to hand to the GPU: triangles over
/// `positions`, with a normal, an unshaded palette colour index, a surface
/// material ID and surface flags per vertex.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerrainMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub colours: Vec<u8>,
    pub surface_ids: Vec<u16>,
    pub flags: Vec<u8>,
    /// 1-based texture-array layer per vertex (`0` = flat palette swatch fallback).
    pub tex_layers: Vec<u8>,
    /// The second ground of each vertex's triangle, if it has one.
    pub unders: Vec<Option<Under>>,
    /// What each vertex of the far terrain carries besides; empty for any
    /// other mesh.
    pub far: Vec<FarVertex>,
    pub indices: Vec<u32>,
}

/// The ground that takes the place of a triangle's own by a `share` from 0 to 1
/// at each vertex: its palette colour and its 1-based texture layer, the same at
/// every corner. On water it is the deep water's colour, and the share the
/// water's depth ([`depth_share`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Under {
    pub colour: u8,
    pub layer: u8,
    pub share: f32,
}

/// The water's depths a vertex can tell, in metres: from a metre over the
/// water, which the land at a shore is, to three under it. Mirrored in
/// `dither.wesl`.
pub const DEPTH_TOLD: (f32, f32) = (-1.0, 3.0);

/// A depth of water as [`Under::share`].
pub fn depth_share(depth: f32) -> f32 {
    ((depth - DEPTH_TOLD.0) / (DEPTH_TOLD.1 - DEPTH_TOLD.0)).clamp(0.0, 1.0)
}

/// What a vertex of the far terrain carries for the surface shader to paint
/// the trees and the shadows it stands for ([`super::far`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FarVertex {
    /// How much the trees round it cover, in square metres a square metre of
    /// level ground: seen from the side, and from above.
    pub side: f32,
    pub top: f32,
    /// How far the sun stands clear of its horizon
    /// ([`super::far::sun_clearance`]).
    pub clearance: f32,
    /// The palette colour of the trees' leaves, if there are any. The same at
    /// every corner of a triangle.
    pub leaf: Option<u8>,
}

impl TerrainMesh {
    fn vertex(
        &mut self,
        at: [f32; 3],
        normal: [f32; 3],
        colour: u8,
        surface_id: u16,
        flags: u8,
        tex_layer: u8,
    ) -> u32 {
        let index = self.positions.len() as u32;
        self.positions.push(at);
        self.normals.push(normal);
        self.colours.push(colour);
        self.surface_ids.push(surface_id);
        self.flags.push(flags);
        self.tex_layers.push(tex_layer);
        self.unders.push(None);
        index
    }

    /// A triangle in `grounds`, with a normal at each corner.
    pub(crate) fn grounded(
        &mut self,
        corners: [[f32; 3]; 3],
        normals: [[f32; 3]; 3],
        surface_id: u16,
        grounds: Grounds<3>,
    ) {
        let first = self.positions.len();
        let Paint { colour, layer, .. } = grounds.over;
        self.curved_textured(corners, normals, colour, surface_id, grounds.flags, layer);
        if let Some(under) = grounds.under {
            for (place, share) in self.unders[first..].iter_mut().zip(grounds.share) {
                *place = Some(Under {
                    colour: under.colour,
                    layer: under.layer,
                    share,
                });
            }
        }
    }

    pub(crate) fn triangle(
        &mut self,
        corners: [[f32; 3]; 3],
        normal: [f32; 3],
        colour: u8,
        surface_id: u16,
        flags: u8,
    ) {
        self.curved_textured(corners, [normal; 3], colour, surface_id, flags, 0);
    }

    /// A triangle with a normal at each corner, so that light runs smoothly
    /// over it into the next.
    fn curved_textured(
        &mut self,
        corners: [[f32; 3]; 3],
        normals: [[f32; 3]; 3],
        colour: u8,
        surface_id: u16,
        flags: u8,
        tex_layer: u8,
    ) {
        for (at, normal) in corners.into_iter().zip(normals) {
            let index = self.vertex(at, normal, colour, surface_id, flags, tex_layer);
            self.indices.push(index);
        }
    }

    /// The mesh cut into square tiles `side` metres across, each triangle
    /// going to the tile its middle is in, so that the tiles out of sight need
    /// not be drawn.
    pub(crate) fn tiles(&self, side: f32) -> Vec<TerrainMesh> {
        let mut tiles: BTreeMap<(i32, i32), (TerrainMesh, BTreeMap<u32, u32>)> = BTreeMap::new();
        for triangle in self.indices.as_chunks::<3>().0 {
            let middle = |axis: usize| {
                let sum: f32 = triangle
                    .iter()
                    .map(|&i| self.positions[i as usize][axis])
                    .sum();
                (sum / (3.0 * side)).floor() as i32
            };
            let (tile, moved) = tiles.entry((middle(0), middle(2))).or_default();
            for &i in triangle {
                let index = *moved.entry(i).or_insert_with(|| {
                    let i = i as usize;
                    tile.far.extend(self.far.get(i));
                    let moved = tile.vertex(
                        self.positions[i],
                        self.normals[i],
                        self.colours[i],
                        self.surface_ids[i],
                        self.flags[i],
                        self.tex_layers.get(i).copied().unwrap_or(0),
                    );
                    tile.unders[moved as usize] = self.unders.get(i).copied().flatten();
                    moved
                });
                tile.indices.push(index);
            }
        }
        tiles.into_values().map(|(tile, _)| tile).collect()
    }

    /// The triangles, as corner positions.
    pub fn triangles(&self) -> impl Iterator<Item = [[f32; 3]; 3]> + '_ {
        self.indices.as_chunks::<3>().0.iter().map(|t| {
            [
                self.positions[t[0] as usize],
                self.positions[t[1] as usize],
                self.positions[t[2] as usize],
            ]
        })
    }
}

/// True when two next-door cells around a corner share it smoothly: two
/// flat tops or a flat top and ground at the same height, or two cells of
/// ground within a step of each other.
fn smooth(a: (i16, u8), b: (i16, u8)) -> bool {
    match (flat(a.1), flat(b.1)) {
        (false, false) => a.0.abs_diff(b.0) <= 1,
        _ => a.0 == b.0,
    }
}

/// The cells joined to cell `(x, y)` round the corner `(x + kx, y + ky)` by
/// smooth links, itself among them.
fn joined(n: &Neighbourhood, x: i32, y: i32, kx: i32, ky: i32) -> impl Iterator<Item = (i32, i32)> {
    joined_by(n, (x, y), (kx, ky), smooth)
}

/// The same by any link.
fn joined_by(
    n: &Neighbourhood,
    (x, y): (i32, i32),
    (kx, ky): (i32, i32),
    linked: impl Fn((i16, u8), (i16, u8)) -> bool,
) -> impl Iterator<Item = (i32, i32)> {
    let (px, py) = (x + kx, y + ky);
    // The four cells around the corner, in order round it.
    let ring = [(px - 1, py - 1), (px, py - 1), (px, py), (px - 1, py)];
    let cells = ring.map(|(cx, cy)| n.cell(cx, cy));
    let start = ring
        .iter()
        .position(|&c| c == (x, y))
        .expect("a cell is around its own corner");
    let mut joined = [false; 4];
    joined[start] = true;
    let mut grew = true;
    while grew {
        grew = false;
        for i in 0..4 {
            let j = (i + 1) % 4;
            if joined[i] != joined[j] && linked(cells[i], cells[j]) {
                joined[i] = true;
                joined[j] = true;
                grew = true;
            }
        }
    }
    (0..4).filter(move |&i| joined[i]).map(move |i| ring[i])
}

/// The height, in steps, of cell `(x, y)` at the corner `(x + kx, y + ky)`:
/// of its bed, where it is under water.
fn corner(n: &Neighbourhood, x: i32, y: i32, kx: i32, ky: i32) -> f32 {
    let me = n.cell(x, y);
    if flat(me.1) {
        return f32::from(me.0);
    }
    let group: Vec<(i16, u8)> = joined(n, x, y, kx, ky)
        .map(|(cx, cy)| n.cell(cx, cy))
        .collect();
    let flats: Vec<i16> = group
        .iter()
        .filter(|cell| flat(cell.1))
        .map(|cell| cell.0)
        .collect();
    if let Some(&first) = flats.first() {
        if flats.iter().all(|&h| h == first) {
            return f32::from(first);
        }
    }
    let ground: Vec<f32> = group
        .iter()
        .filter(|cell| !flat(cell.1))
        .map(|cell| f32::from(cell.0))
        .collect();
    let height = ground.iter().sum::<f32>() / ground.len() as f32;
    if !open_water(me.1) {
        return height;
    }
    let water = &bundled_transitions().water_depth;
    let bed = corner_depth(
        |x, y| n.cell(x, y),
        (x + kx, y + ky),
        n.in_world(0, 0),
        water,
    );
    height - bed / STEP_HEIGHT
}

/// The four corner heights of cell `(x, y)`, in steps: north-west,
/// north-east, south-east, south-west.
fn corners(n: &Neighbourhood, x: i32, y: i32) -> [f32; 4] {
    [
        corner(n, x, y, 0, 0),
        corner(n, x, y, 1, 0),
        corner(n, x, y, 1, 1),
        corner(n, x, y, 0, 1),
    ]
}

/// The height, in steps, of the drawn ground at `(fx, fy)` inside cell
/// `(x, y)` (each from 0 at its north-west corner to 1), blended from its
/// four corners: what a person walking across the cell stands on, rising
/// and falling smoothly with the ground rather than a whole step at once.
/// In water it is the bed.
pub fn surface_height(n: &Neighbourhood, x: i32, y: i32, fx: f32, fy: f32) -> f32 {
    let [nw, ne, se, sw] = corners(n, x, y);
    let (fx, fy) = (fx.clamp(0.0, 1.0), fy.clamp(0.0, 1.0));
    let moved = [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(kx, ky)| shape::offset(n, x + kx, y + ky));
    let blend = |at: Vec2, [nw, ne, se, sw]: [Vec2; 4]| {
        let (north, south) = (nw.lerp(ne, at.x), sw.lerp(se, at.x));
        north.lerp(south, at.y)
    };
    // The cell's corners may be drawn from their places: find the point that
    // is drawn at the one asked for.
    let mut at = Vec2::new(fx, fy);
    if moved.iter().any(|moved| *moved != Vec2::ZERO) {
        for _ in 0..6 {
            at = (Vec2::new(fx, fy) - blend(at, moved)).clamp(Vec2::ZERO, Vec2::ONE);
        }
    }
    let north = nw + (ne - nw) * at.x;
    let south = sw + (se - sw) * at.x;
    north + (south - north) * at.y
}

/// The height of the water, in steps, at the corner `(x + kx, y + ky)` of a cell
/// of open water: flat on a lake, and falling with a river.
fn water_level(n: &Neighbourhood, (x, y): (i32, i32), corner: (i32, i32)) -> f32 {
    let linked =
        |a: (i16, u8), b: (i16, u8)| open_water(a.1) && open_water(b.1) && a.0.abs_diff(b.0) <= 1;
    let (sum, count) = joined_by(n, (x, y), corner, linked)
        .map(|(x, y)| f32::from(n.cell(x, y).0))
        .fold((0.0, 0.0), |(sum, count), height| {
            (sum + height, count + 1.0)
        });
    sum / count
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalise(v: [f32; 3]) -> [f32; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if length == 0.0 {
        [0.0, 1.0, 0.0]
    } else {
        [v[0] / length, v[1] / length, v[2] / length]
    }
}

/// The point that is `shares` of each of a triangle's corners.
fn mix(corners: [[f32; 3]; 3], shares: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|axis| (0..3).map(|i| corners[i][axis] * shares[i]).sum())
}

/// Builds the mesh of the middle chunk of `n`, with the road `band` over it, in
/// its `setting`. The water on it is [`mesh_water`]'s.
pub fn mesh_chunk(
    n: &Neighbourhood,
    colours: &TerrainColours,
    band: &RoadBand,
    setting: &Setting,
) -> TerrainMesh {
    let origin = n.centre().coord.origin();
    let origin = DVec2::new(f64::from(origin.x), f64::from(origin.y));
    let in_world = |at: Vec2| origin + at.as_dvec2();
    let mut mesh = TerrainMesh::default();
    // The corners of the chunk's cells and of the ring round them, and the
    // way each of those cells faces, longer the more ground it covers.
    let place = |x: i32, y: i32| ((y + 1) * (SIDE + 2) + x + 1) as usize;
    let ringed = || (-1..=SIDE).flat_map(|y| (-1..=SIDE).map(move |x| (x, y)));
    let heights: Vec<[f32; 4]> = ringed().map(|(x, y)| corners(n, x, y)).collect();
    // Where each corner is drawn: one more a side than there are cells.
    let post = |x: i32, y: i32| ((y + 1) * (SIDE + 3) + x + 1) as usize;
    let offsets: Vec<Vec2> = (-1..=SIDE + 1)
        .flat_map(|y| (-1..=SIDE + 1).map(move |x| (x, y)))
        .map(|(x, y)| shape::offset(n, x, y))
        .collect();
    let drawn = |x: i32, y: i32| Vec2::new(x as f32, y as f32) + offsets[post(x, y)];
    let positions = |x: i32, y: i32| {
        let [nw, ne, se, sw] = heights[place(x, y)];
        [
            at(drawn(x, y), nw),
            at(drawn(x + 1, y), ne),
            at(drawn(x + 1, y + 1), se),
            at(drawn(x, y + 1), sw),
        ]
    };
    let facing: Vec<[f32; 3]> = ringed()
        .map(|(x, y)| {
            let [nw, ne, se, sw] = positions(x, y);
            let a = cross(sub(sw, nw), sub(se, nw));
            let b = cross(sub(se, nw), sub(ne, nw));
            [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
        })
        .collect();
    // The ground's own light: each corner faces the middle way of the cells
    // joined there, so gentle ground is not a patchwork of lit and dark cells.
    let normal_at = |x: i32, y: i32, (kx, ky): (i32, i32)| {
        if flat(n.cell(x, y).1) {
            return normalise(facing[place(x, y)]);
        }
        let sum = joined(n, x, y, kx, ky)
            .map(|(cx, cy)| facing[place(cx, cy)])
            .fold([0.0; 3], |a, b| [a[0] + b[0], a[1] + b[1], a[2] + b[2]]);
        normalise(sum)
    };
    let corner_cells =
        |x: i32, y: i32| [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(kx, ky)| (x + kx, y + ky));
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (_, cell_flags) = n.cell(x, y);
            let positions = positions(x, y);
            let normals = [(0, 0), (1, 0), (1, 1), (0, 1)].map(|corner| normal_at(x, y, corner));
            let posts = corner_cells(x, y);
            let places = posts.map(|(x, y)| in_world(drawn(x, y)));
            let (lx, ly) = (x as u32, y as u32);
            let wet = open_water(cell_flags);
            for round in [[0, 3, 2], [0, 2, 1]] {
                let corners = round.map(|i| positions[i]);
                let normals = round.map(|i| normals[i]);
                let posts = round.map(|i| posts[i]);
                let open = || {
                    if wet {
                        return colours.bed(setting.kind((x, y)));
                    }
                    colours.open_ground(&Piece {
                        biome: n.centre().biome(lx, ly),
                        overlay: n.centre().overlay(lx, ly),
                        border: setting.borders().mix(posts.map(|(x, y)| {
                            let at = n.in_world(x, y);
                            (at.x, at.y)
                        })),
                        shores: std::array::from_fn(|i| {
                            setting.shore(posts[i], corners[i][1] / STEP_HEIGHT)
                        }),
                        normals_y: normals.map(|normal| normal[1]),
                    })
                };
                let mut whole = None;
                for (points, on_road) in band.cut(round.map(|i| places[i])) {
                    let made = colours.made_ground(n.centre(), lx, ly, on_road);
                    let (grounds, id) = made.unwrap_or_else(|| {
                        let whole: &Grounds<3> = whole.get_or_insert_with(open);
                        // The same grounds on a piece of it.
                        let share = points
                            .map(|shares| (0..3).map(|i| whole.share[i] * shares[i]).sum::<f32>());
                        (Grounds { share, ..*whole }, SURFACE_ID_GROUND)
                    });
                    mesh.grounded(
                        points.map(|shares| mix(corners, shares)),
                        points.map(|shares| normalise(mix(normals, shares))),
                        id,
                        grounds,
                    );
                }
            }
        }
    }
    // The east and south edge of every cell, the chunk's far borders
    // included: the west and north ones belong to the chunks there.
    let columns: Vec<Column> = (0..=SIDE)
        .flat_map(|y| (0..=SIDE).map(move |x| (x, y)))
        .map(|(x, y)| {
            let round = [
                heights[place(x - 1, y - 1)][2],
                heights[place(x, y - 1)][3],
                heights[place(x, y)][0],
                heights[place(x - 1, y)][1],
            ];
            Column::at(n, (x, y), offsets[post(x, y)], round)
        })
        .collect();
    let column = |(x, y): (i32, i32)| &columns[(y * (SIDE + 1) + x) as usize];
    for y in 0..SIDE {
        for x in 0..SIDE {
            let here = heights[place(x, y)];
            let east = heights[place(x + 1, y)];
            let south = heights[place(x, y + 1)];
            for (b, ends, a_at, b_at, middle) in [
                (
                    (x + 1, y),
                    [(x + 1, y), (x + 1, y + 1)],
                    (here[1], here[2]),
                    (east[0], east[3]),
                    Vec2::new(x as f32 + 1.0, y as f32 + 0.5),
                ),
                (
                    (x, y + 1),
                    [(x + 1, y + 1), (x, y + 1)],
                    (here[2], here[3]),
                    (south[1], south[0]),
                    Vec2::new(x as f32 + 0.5, y as f32 + 1.0),
                ),
            ] {
                let edge = Edge {
                    cells: [(x, y), b],
                    ends,
                    columns: ends.map(column),
                    heights: [a_at, b_at],
                };
                edge_face(
                    &mut mesh,
                    n,
                    colours,
                    setting,
                    &edge,
                    band.covers(in_world(middle)),
                );
            }
        }
    }
    mesh
}

/// A point of the chunk, in cells from its top-left corner, `height` steps
/// high, in metres.
fn at(point: Vec2, height: f32) -> [f32; 3] {
    [
        point.x * CELL_METRES,
        height * STEP_HEIGHT,
        point.y * CELL_METRES,
    ]
}

/// The edge two next-door cells share.
struct Edge<'a> {
    /// The cells, the second east or south of the first.
    cells: [(i32, i32); 2],
    /// The corners at its ends, the first on the left as the second cell sees
    /// the edge from over it, and their columns.
    ends: [(i32, i32); 2],
    columns: [&'a Column; 2],
    /// How high each cell is at the two ends, in steps.
    heights: [(f32, f32); 2],
}

/// Closes the gap between the two cells of `edge`. `on_road` is whether the
/// road crosses the edge's middle.
fn edge_face(
    mesh: &mut TerrainMesh,
    n: &Neighbourhood,
    colours: &TerrainColours,
    setting: &Setting,
    edge: &Edge,
    on_road: bool,
) {
    let [(ap, aq), (bp, bq)] = edge.heights;
    if ap == bp && aq == bq {
        return;
    }
    let [a, b] = edge.cells;
    let (ca, cb) = (n.cell(a.0, a.1), n.cell(b.0, b.1));
    // The face looks out over the lower side.
    let a_higher = ap + aq > bp + bq;
    let (high, low) = if a_higher { (a, b) } else { (b, a) };
    let biome = |(x, y): (i32, i32)| {
        let (chunk, x, y) = n.locate(x, y);
        chunk.biome(x, y)
    };
    let (mut grounds, surface_id) = if is_ledge(ca, cb) {
        (colours.strata(biome(high).or(biome(low))), SURFACE_ID_CLIFF)
    } else {
        // A small step between ground that joins: the lower cell's colour,
        // shaded one extra step darker in the surface shader.
        let (chunk, x, y) = n.locate(low.0, low.1);
        let made = colours.made_ground(chunk, x, y, on_road);
        made.unwrap_or_else(|| {
            let wet = open_water(n.cell(low.0, low.1).1);
            let open = if wet {
                colours.bed(setting.kind(low))
            } else {
                colours.open_ground(&Piece {
                    biome: chunk.biome(x, y),
                    overlay: chunk.overlay(x, y),
                    border: None,
                    shores: std::array::from_fn(|i| {
                        setting.shore(edge.ends[i % 2], f32::from(n.cell(low.0, low.1).0))
                    }),
                    normals_y: [1.0; 3],
                })
            };
            (open, SURFACE_ID_GROUND)
        })
    };
    if surface_id != SURFACE_ID_CLIFF {
        grounds.share = [grounds.share.iter().sum::<f32>() / 3.0; 3];
        grounds.flags |= SURFACE_FLAG_SHADE_STEP;
    }
    let corner = |end: usize| Vec2::new(edge.ends[end].0 as f32, edge.ends[end].1 as f32);
    // The line up one end of the face, from its foot to its top.
    let line = |end: usize, a: f32, b: f32| -> Vec<[f32; 3]> {
        let points = edge.columns[end].between(a.min(b), a.max(b));
        points
            .map(|(height, off)| at(corner(end) + off, height))
            .collect()
    };
    let (mut first, mut second) = (line(0, ap, bp), line(1, aq, bq));
    let mut close = |corners: [[f32; 3]; 3], flip: bool| {
        let [a, b, c] = corners;
        // Wound to be seen from the side it looks out on.
        let corners = if flip { [a, c, b] } else { corners };
        let normal = cross(sub(corners[1], corners[0]), sub(corners[2], corners[0]));
        mesh.grounded(corners, [normalise(normal); 3], surface_id, grounds);
    };
    let (dp, dq) = (ap - bp, aq - bq);
    if dp * dq < 0.0 {
        // The two sides cross: a fan of triangles at each end, meeting where
        // they do. The far end's looks the other way.
        let t = dp / (dp - dq);
        let [p, q] = [0, 1].map(|end| corner(end) + edge.columns[end].foot());
        let x = at(p.lerp(q, t), ap + (aq - ap) * t);
        for pair in first.windows(2) {
            close([pair[0], x, pair[1]], dp > 0.0);
        }
        for pair in second.windows(2) {
            close([x, pair[0], pair[1]], dq > 0.0);
        }
        return;
    }
    // Up both ends at once, whichever is less far along.
    first.dedup();
    second.dedup();
    let (mut i, mut j) = (0, 0);
    while i + 1 < first.len() || j + 1 < second.len() {
        let up = |i: usize, line: &[[f32; 3]]| match i + 1 < line.len() {
            true => (i + 1) as f32 / (line.len() - 1) as f32,
            false => f32::INFINITY,
        };
        if up(i, &first) <= up(j, &second) {
            close([first[i], second[j], first[i + 1]], a_higher);
            i += 1;
        } else {
            close([first[i], second[j], second[j + 1]], a_higher);
            j += 1;
        }
    }
}

/// The open water on the middle chunk of `n`: a face at its level over the bed
/// that [`mesh_chunk`] draws, and one down each fall. Empty where there is none.
pub fn mesh_water(n: &Neighbourhood, colours: &TerrainColours, setting: &Setting) -> TerrainMesh {
    let mut mesh = TerrainMesh::default();
    const CORNERS: [(i32, i32); 4] = [(0, 0), (1, 0), (1, 1), (0, 1)];
    let drawn = |(x, y): (i32, i32)| Vec2::new(x as f32, y as f32) + shape::offset(n, x, y);
    for y in 0..SIDE {
        for x in 0..SIDE {
            if !open_water(n.cell(x, y).1) {
                continue;
            }
            let levels = CORNERS.map(|corner| water_level(n, (x, y), corner));
            let beds = corners(n, x, y);
            let places = CORNERS.map(|(kx, ky)| drawn((x + kx, y + ky)));
            let biome = n.centre().biome(x as u32, y as u32);
            let [shallow, deep] = colours.water_of(setting.kind((x, y)), biome);
            let paint = |colour: u8| Paint {
                colour,
                ..Paint::default()
            };
            let mut close = |corners: [[f32; 3]; 3], depths: [f32; 3]| {
                let normal = normalise(cross(
                    sub(corners[1], corners[0]),
                    sub(corners[2], corners[0]),
                ));
                let grounds = Grounds {
                    over: paint(shallow),
                    under: Some(paint(deep)),
                    share: depths.map(depth_share),
                    flags: 0,
                };
                mesh.grounded(corners, [normal; 3], SURFACE_ID_WATER, grounds);
            };
            for round in [[0, 3, 2], [0, 2, 1]] {
                let corners = round.map(|i| at(places[i], levels[i]));
                close(corners, round.map(|i| (levels[i] - beds[i]) * STEP_HEIGHT));
            }
            // Falls: from the higher of two cells of water to the lower.
            for (way, [from, to], [a, b]) in [
                ((1, 0), [1, 2], [0, 3]),
                ((-1, 0), [3, 0], [2, 1]),
                ((0, 1), [2, 3], [1, 0]),
                ((0, -1), [0, 1], [3, 2]),
            ] {
                let next = (x + way.0, y + way.1);
                let there = n.cell(next.0, next.1);
                if !open_water(there.1) || there.0 >= n.cell(x, y).0 {
                    continue;
                }
                let low = [a, b].map(|i| water_level(n, next, CORNERS[i]));
                if low == [levels[from], levels[to]] {
                    continue;
                }
                let [p, q] = [places[from], places[to]];
                // Falling water hides what is behind it.
                let white = [DEPTH_TOLD.1; 3];
                close([at(p, levels[from]), at(p, low[0]), at(q, low[1])], white);
                close(
                    [at(p, levels[from]), at(q, low[1]), at(q, levels[to])],
                    white,
                );
            }
        }
    }
    mesh
}

#[cfg(test)]
mod tests;
