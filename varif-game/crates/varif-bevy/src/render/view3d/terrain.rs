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
//!   walked between (more than a step apart), it is drawn in the rock
//!   ramp: what you cannot walk across is visibly a ledge.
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
    cell_walkable, cells_join, is_ford, BiomeTable, Chunk, ChunkCoord, BRIDGE, CHUNK_SIZE, STAIRS, STAMP,
    STEP_METRES, WATER,
};

use bevy::math::DVec2;

use super::road_band::RoadBand;
use super::surface::{
    SURFACE_FLAG_GROUND_NOISE, SURFACE_FLAG_SHADE_STEP, SURFACE_ID_BRIDGE, SURFACE_ID_CLIFF,
    SURFACE_ID_GROUND, SURFACE_ID_ROAD, SURFACE_ID_STAIRS, SURFACE_ID_STAMP, SURFACE_ID_WALL,
    SURFACE_ID_WATER,
};
use super::terrain_textures::{bundled_terrain_textures, TerrainTextureLookup};
use crate::render::palette::Palette;

/// Triangles with average `normal.y` below this threshold (~32° slope) use
/// their biome's `biome_slopes` texture when one is configured (e.g.
/// `snow_rock_012` on `vin_vonelhyl` slopes).
const SLOPE_NORMAL_Y: f32 = 0.85;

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

/// How deep whoever wades a stream stands in it, in steps: to the shins.
/// ASSUMPTION: 35 cm.
const WADE: f32 = 0.35;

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
    /// The faces of ledges a person cannot climb.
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

    /// The unshaded swatch, surface material ID, flags, and 1-based texture
    /// layer of a cell's top, where the road runs over it (`on_road`) or
    /// beside it. `steep` selects the biome's slope texture when configured.
    fn top_surface(
        &self,
        chunk: &Chunk,
        x: u32,
        y: u32,
        on_road: bool,
        steep: bool,
    ) -> (u8, u16, u8, u8) {
        let flags = chunk.flags(x, y);
        if flags & STAMP != 0 && !chunk.country(x, y) {
            if flags & STAIRS != 0 {
                (self.stairs, SURFACE_ID_STAIRS, 0, self.textures.stairs)
            } else if flags & WATER != 0 {
                (self.water, SURFACE_ID_WATER, 0, 0)
            } else if cell_walkable(flags) {
                (self.stamp, SURFACE_ID_STAMP, 0, self.textures.town_ground)
            } else {
                (self.wall, SURFACE_ID_WALL, 0, self.textures.wall)
            }
        } else if on_road {
            if flags & STAIRS != 0 {
                (self.stairs, SURFACE_ID_STAIRS, 0, self.textures.stairs)
            } else if flags & WATER != 0 {
                (self.bridge, SURFACE_ID_BRIDGE, 0, self.textures.bridge)
            } else {
                (self.road, SURFACE_ID_ROAD, 0, self.textures.road)
            }
        } else if flags & WATER != 0 {
            (self.water, SURFACE_ID_WATER, 0, 0)
        } else {
            let biome = chunk.biome(x, y);
            let overlay = chunk.overlay(x, y);
            let colour = self.ground(biome, overlay);
            let layer = self.textures.ground(biome, overlay, steep);
            (colour, SURFACE_ID_GROUND, SURFACE_FLAG_GROUND_NOISE, layer)
        }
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
    /// What each vertex of the far terrain carries besides; empty for any
    /// other mesh.
    pub far: Vec<FarVertex>,
    pub indices: Vec<u32>,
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
        index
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

    fn triangle_textured(
        &mut self,
        corners: [[f32; 3]; 3],
        normal: [f32; 3],
        colour: u8,
        surface_id: u16,
        flags: u8,
        tex_layer: u8,
    ) {
        self.curved_textured(corners, [normal; 3], colour, surface_id, flags, tex_layer);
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
                    tile.vertex(
                        self.positions[i],
                        self.normals[i],
                        self.colours[i],
                        self.surface_ids[i],
                        self.flags[i],
                        self.tex_layers.get(i).copied().unwrap_or(0),
                    )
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
            if joined[i] != joined[j] && smooth(cells[i], cells[j]) {
                joined[i] = true;
                joined[j] = true;
                grew = true;
            }
        }
    }
    (0..4).filter(move |&i| joined[i]).map(move |i| ring[i])
}

/// The height, in steps, of cell `(x, y)` at the corner `(x + kx, y + ky)`.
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
    ground.iter().sum::<f32>() / ground.len() as f32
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
pub fn surface_height(n: &Neighbourhood, x: i32, y: i32, fx: f32, fy: f32) -> f32 {
    let [nw, ne, se, sw] = corners(n, x, y);
    let (fx, fy) = (fx.clamp(0.0, 1.0), fy.clamp(0.0, 1.0));
    let north = nw + (ne - nw) * fx;
    let south = sw + (se - sw) * fx;
    north + (south - north) * fy - wading(n, x, y, fx, fy)
}

/// How far below the water's face its bed is at a point of a cell, in steps:
/// nothing at the water's edge, and [`WADE`] where there is shallow water all
/// round.
fn wading(n: &Neighbourhood, x: i32, y: i32, fx: f32, fy: f32) -> f32 {
    let ford = |x: i32, y: i32| is_ford(n.cell(x, y).1);
    if !ford(x, y) {
        return 0.0;
    }
    let deep = |kx: i32, ky: i32| {
        let (kx, ky) = (x + kx, y + ky);
        let round = [(kx - 1, ky - 1), (kx, ky - 1), (kx - 1, ky), (kx, ky)];
        f32::from(u8::from(round.into_iter().all(|(x, y)| ford(x, y))))
    };
    let north = deep(0, 0) * (1.0 - fx) + deep(1, 0) * fx;
    let south = deep(0, 1) * (1.0 - fx) + deep(1, 1) * fx;
    WADE * (north + (south - north) * fy)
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

/// Builds the mesh of the middle chunk of `n`, with the road `band` over it.
pub fn mesh_chunk(n: &Neighbourhood, colours: &TerrainColours, band: &RoadBand) -> TerrainMesh {
    let origin = n.centre().coord.origin();
    let origin = DVec2::new(f64::from(origin.x), f64::from(origin.y));
    let in_world = |x: i32, y: i32| origin + DVec2::new(f64::from(x), f64::from(y));
    let mut mesh = TerrainMesh::default();
    let at = |x: i32, y: i32, height: f32| {
        [
            x as f32 * CELL_METRES,
            height * STEP_HEIGHT,
            y as f32 * CELL_METRES,
        ]
    };
    // The corners of the chunk's cells and of the ring round them, and the
    // way each of those cells faces, longer the more ground it covers.
    let place = |x: i32, y: i32| ((y + 1) * (SIDE + 2) + x + 1) as usize;
    let ringed = || (-1..=SIDE).flat_map(|y| (-1..=SIDE).map(move |x| (x, y)));
    let heights: Vec<[f32; 4]> = ringed().map(|(x, y)| corners(n, x, y)).collect();
    let positions = |x: i32, y: i32| {
        let [nw, ne, se, sw] = heights[place(x, y)];
        [
            at(x, y, nw),
            at(x + 1, y, ne),
            at(x + 1, y + 1, se),
            at(x, y + 1, sw),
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
    for y in 0..SIDE {
        for x in 0..SIDE {
            let [pnw, pne, pse, psw] = positions(x, y);
            let [nnw, nne, nse, nsw] =
                [(0, 0), (1, 0), (1, 1), (0, 1)].map(|corner| normal_at(x, y, corner));
            let [wnw, wne, wse, wsw] =
                [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(kx, ky)| in_world(x + kx, y + ky));
            for (corners, normals, places) in [
                ([pnw, psw, pse], [nnw, nsw, nse], [wnw, wsw, wse]),
                ([pnw, pse, pne], [nnw, nse, nne], [wnw, wse, wne]),
            ] {
                for (points, on_road) in band.cut(places) {
                    let tri_normals = points.map(|shares| normalise(mix(normals, shares)));
                    let avg_ny = (tri_normals[0][1] + tri_normals[1][1] + tri_normals[2][1]) / 3.0;
                    let steep = avg_ny < SLOPE_NORMAL_Y;
                    let (base, surface_id, flags, tex_layer) =
                        colours.top_surface(n.centre(), x as u32, y as u32, on_road, steep);
                    mesh.curved_textured(
                        points.map(|shares| mix(corners, shares)),
                        tri_normals,
                        base,
                        surface_id,
                        flags,
                        tex_layer,
                    );
                }
            }
        }
    }
    // The east and south edge of every cell, the chunk's far borders
    // included: the west and north ones belong to the chunks there.
    for y in 0..SIDE {
        for x in 0..SIDE {
            let here = heights[place(x, y)];
            let east = heights[place(x + 1, y)];
            edge_face(
                &mut mesh,
                n,
                colours,
                ((x, y), (x + 1, y)),
                (at(x + 1, y, 0.0), at(x + 1, y + 1, 0.0)),
                (here[1], here[2]),
                (east[0], east[3]),
                [1.0, 0.0, 0.0],
                band.covers(in_world(x + 1, y) + DVec2::new(0.0, 0.5)),
            );
            let south = heights[place(x, y + 1)];
            edge_face(
                &mut mesh,
                n,
                colours,
                ((x, y), (x, y + 1)),
                (at(x, y + 1, 0.0), at(x + 1, y + 1, 0.0)),
                (here[3], here[2]),
                (south[0], south[1]),
                [0.0, 0.0, 1.0],
                band.covers(in_world(x, y + 1) + DVec2::new(0.5, 0.0)),
            );
        }
    }
    mesh
}

/// Closes the gap between cell `a` and cell `b` along their shared edge,
/// from `p` to `q` (positions at height 0), where `a` is at `(ap, aq)` and
/// `b` at `(bp, bq)` steps. `toward_b` points from `a` to `b`, and
/// `on_road` is whether the road crosses the edge's middle.
#[allow(clippy::too_many_arguments)]
fn edge_face(
    mesh: &mut TerrainMesh,
    n: &Neighbourhood,
    colours: &TerrainColours,
    (a, b): ((i32, i32), (i32, i32)),
    (p, q): ([f32; 3], [f32; 3]),
    (ap, aq): (f32, f32),
    (bp, bq): (f32, f32),
    toward_b: [f32; 3],
    on_road: bool,
) {
    if ap == bp && aq == bq {
        return;
    }
    let (ca, cb) = (n.cell(a.0, a.1), n.cell(b.0, b.1));
    // The face looks out over the lower side.
    let a_higher = ap + aq > bp + bq;
    let normal = if a_higher {
        toward_b
    } else {
        [-toward_b[0], -toward_b[1], -toward_b[2]]
    };
    let ledge = !cells_join(ca, cb) && ca.0.abs_diff(cb.0) > 1;
    let (colour, surface_id, flags, tex_layer) = if ledge {
        (colours.rock, SURFACE_ID_CLIFF, 0, colours.textures.cliff)
    } else {
        // A small step between ground that joins: the lower cell's colour,
        // shaded one extra step darker in the surface shader.
        let (x, y) = if a_higher { b } else { a };
        let (chunk, lx, ly) = n.locate(x, y);
        let (base, id, _, layer) = colours.top_surface(chunk, lx, ly, on_road, true);
        (base, id, SURFACE_FLAG_SHADE_STEP, layer)
    };
    let up = |base: [f32; 3], steps: f32| [base[0], steps * STEP_HEIGHT, base[2]];
    let (dp, dq) = (ap - bp, aq - bq);
    if dp * dq < 0.0 {
        // The two sides cross: two triangles meeting where they do.
        let t = dp / (dp - dq);
        let x = [
            p[0] + (q[0] - p[0]) * t,
            (ap + (aq - ap) * t) * STEP_HEIGHT,
            p[2] + (q[2] - p[2]) * t,
        ];
        mesh.triangle_textured(
            [up(p, ap), up(p, bp), x],
            normal,
            colour,
            surface_id,
            flags,
            tex_layer,
        );
        mesh.triangle_textured(
            [x, up(q, aq), up(q, bq)],
            normal,
            colour,
            surface_id,
            flags,
            tex_layer,
        );
    } else {
        mesh.triangle_textured(
            [up(p, ap), up(q, aq), up(q, bq)],
            normal,
            colour,
            surface_id,
            flags,
            tex_layer,
        );
        mesh.triangle_textured(
            [up(p, ap), up(q, bq), up(p, bp)],
            normal,
            colour,
            surface_id,
            flags,
            tex_layer,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::view3d::ground::tests::slice_ground;
    use bevy::math::Vec3;
    use varif_core::{RoadTrack, WorldGen};

    /// The triangles of the 2 × 2 chunks whose top-left one is `corner`,
    /// each meshed on its own, in metres from `corner`'s top-left, and how
    /// many of them are faces closing a step.
    fn block(gen: &WorldGen, corner: ChunkCoord) -> (Vec<[[f32; 3]; 3]>, usize) {
        let palette = Palette::bundled();
        let colours = TerrainColours::new(&palette, &gen.maps.table);
        let mut chunks = std::collections::BTreeMap::new();
        let mut triangles = Vec::new();
        let mut ledges = 0;
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let coord = ChunkCoord::new(corner.x + dx, corner.y + dy);
            let n = Neighbourhood::gather(coord, |c| {
                Some(
                    chunks
                        .entry(c)
                        .or_insert_with(|| Arc::new(gen.chunk(c)))
                        .clone(),
                )
            })
            .unwrap();
            let mesh = mesh_chunk(&n, &colours, &RoadBand::near(&gen.roads, coord));
            // Faces are the triangles with a level normal.
            ledges += mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .filter(|t| mesh.normals[t[0] as usize][1] == 0.0)
                .count();
            let offset = [dx as f32 * CHUNK_METRES, 0.0, dy as f32 * CHUNK_METRES];
            triangles.extend(
                mesh.triangles()
                    .map(|t| t.map(|p| [p[0] + offset[0], p[1], p[2] + offset[2]])),
            );
        }
        (triangles, ledges)
    }

    /// How many times the segment from `a` to `b` passes through the
    /// triangles (Möller–Trumbore, flat triangles left out).
    fn crossings(triangles: &[[[f32; 3]; 3]], a: [f32; 3], b: [f32; 3]) -> usize {
        let dir = sub(b, a);
        let dot = |u: [f32; 3], v: [f32; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
        triangles
            .iter()
            .filter(|[p0, p1, p2]| {
                let (e1, e2) = (sub(*p1, *p0), sub(*p2, *p0));
                let h = cross(dir, e2);
                let det = dot(e1, h);
                if det.abs() < 1e-9 {
                    return false;
                }
                let s = sub(a, *p0);
                let u = dot(s, h) / det;
                if !(0.0..=1.0).contains(&u) {
                    return false;
                }
                let q = cross(s, e1);
                let v = dot(dir, q) / det;
                if v < 0.0 || u + v > 1.0 {
                    return false;
                }
                let t = dot(e2, q) / det;
                (0.0..=1.0).contains(&t)
            })
            .count()
    }

    /// Done when (Pixel Vista roadmap step 44), for the mesh half: no
    /// holes at chunk edges. Blocks of 2 × 2 chunks along every shaped road
    /// of the slice, each chunk meshed on its own, are watertight: a line
    /// of sight from above the ground to below it, slanted as a camera's
    /// is, crosses the surface an odd number of times. Through a hole it
    /// would cross it an even number. The lines cluster on the chunk
    /// borders, and the blocks hold faces closing steps (at least round
    /// the towns the roads start from), so those are tested too.
    #[test]
    fn chunks_meshed_apart_meet_with_no_holes() {
        let gen = slice_ground();
        let mut ledges = 0;
        let mut seed: u64 = 0x5EED;
        let mut draw = move |below: f32| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 40) as f32 / (1u64 << 24) as f32 * below
        };
        for line in &gen.roads.lines {
            let track = RoadTrack::of(line);
            for share in [0, 1, 4, 7] {
                let cell = track.cell_at(track.length() * share / 9);
                // The 2 × 2 block whose middle corner is nearest the cell.
                let corner = cell.offset(-CHUNK_SIZE / 2, -CHUNK_SIZE / 2).chunk();
                let (triangles, block_ledges) = block(&gen, corner);
                ledges += block_ledges;
                let (low, high) = triangles
                    .iter()
                    .flatten()
                    .fold((f32::MAX, f32::MIN), |(low, high), p| {
                        (low.min(p[1]), high.max(p[1]))
                    });
                for i in 0..200 {
                    // Half the lines near the border between the columns
                    // of chunks, half near the border between the rows.
                    let across = CHUNK_METRES + draw(12.0) - 6.0;
                    let along = 8.0 + draw(2.0 * CHUNK_METRES - 16.0);
                    let (x, z) = if i % 2 == 0 {
                        (across, along)
                    } else {
                        (along, across)
                    };
                    let (dx, dz) = (draw(10.0) - 5.0, draw(10.0) - 5.0);
                    let a = [x, high + 20.0, z];
                    let b = [x + dx, low - 20.0, z + dz];
                    let count = crossings(&triangles, a, b);
                    assert!(
                        count % 2 == 1,
                        "a line of sight at ({x}, {z}) near chunk ({}, {}) crosses the ground {count} times",
                        corner.x,
                        corner.y
                    );
                }
            }
        }
        assert!(ledges > 0, "the blocks hold faces closing steps");
    }

    #[test]
    fn flat_tops_are_flat_and_smooth_ground_is_shared() {
        let gen = slice_ground();
        let line = &gen.roads.lines[0];
        let coord = line.start().chunk();
        let n = Neighbourhood::gather(coord, |c| Some(Arc::new(gen.chunk(c)))).unwrap();
        let mut roads = 0;
        for y in 0..SIDE {
            for x in 0..SIDE {
                let (height, flags) = n.cell(x, y);
                let here = corners(&n, x, y);
                if flat(flags) {
                    roads += 1;
                    assert_eq!(here, [f32::from(height); 4]);
                }
                // Next-door ground that joins smoothly on both sides of an
                // edge shares its corners there.
                let east = n.cell(x + 1, y);
                if !flat(flags) && !flat(east.1) && height == east.0 {
                    let there = corners(&n, x + 1, y);
                    let (top, bottom) = (n.cell(x, y - 1), n.cell(x + 1, y - 1));
                    if [top, bottom]
                        .iter()
                        .all(|c| !flat(c.1) && c.0 == height)
                    {
                        assert_eq!(here[1], there[0], "({x}, {y})");
                    }
                }
            }
        }
        assert!(roads > 0, "the chunk at the road's start has road cells");
    }

    /// Two chunks meshed apart light the gentle ground on their border alike,
    /// so that no seam shows; flat cells keep one normal.
    #[test]
    fn gentle_ground_is_lit_smoothly_over_a_chunks_border() {
        let palette = Palette::bundled();
        let gen = slice_ground();
        let west = gen.roads.lines[0].start().chunk();
        let east = ChunkCoord {
            x: west.x + 1,
            ..west
        };
        let [(a, near), (b, far)] = [west, east].map(|coord| {
            let n = Neighbourhood::gather(coord, |c| Some(Arc::new(gen.chunk(c)))).unwrap();
            // Without the road, so that a cell is always two triangles.
            let mesh = mesh_chunk(
                &n,
                &TerrainColours::new(&palette, &gen.maps.table),
                &RoadBand::default(),
            );
            (n, mesh)
        });
        // A cell's six vertices are its corners nw, sw, se, nw, se, ne.
        let normal = |mesh: &TerrainMesh, x: i32, y: i32, corner: usize| {
            Vec3::from(mesh.normals[(y * SIDE + x) as usize * 6 + corner])
        };
        let (mut met, mut curved) = (0, 0);
        for y in 0..SIDE {
            let (here, there) = (a.cell(SIDE - 1, y), a.cell(SIDE, y));
            assert_eq!(there, b.cell(0, y));
            if smooth(here, there) && !flat(here.1) && !flat(there.1) {
                met += 1;
                for (e, w) in [(5, 0), (2, 1)] {
                    let gap = normal(&near, SIDE - 1, y, e).distance(normal(&far, 0, y, w));
                    assert!(gap < 1e-4, "row {y}");
                }
            }
            for x in 0..SIDE {
                let corners = [0, 1, 2, 5].map(|corner| normal(&near, x, y, corner));
                assert!(corners.iter().all(|n| (n.length() - 1.0).abs() < 1e-3));
                let is_one = corners.iter().all(|n| *n == corners[0]);
                assert!(is_one || !flat(a.cell(x, y).1), "({x}, {y})");
                curved += i32::from(!is_one);
            }
        }
        assert!(
            met > 0 && curved > 0,
            "{met} rows meet, {curved} cells curve"
        );
    }

    /// Cut into tiles, a mesh has the same triangles, each in one tile.
    #[test]
    fn tiles_hold_every_triangle_once() {
        let palette = Palette::bundled();
        let gen = slice_ground();
        let coord = gen.roads.lines[0].start().chunk();
        let n = Neighbourhood::gather(coord, |c| Some(Arc::new(gen.chunk(c)))).unwrap();
        let mesh = mesh_chunk(
            &n,
            &TerrainColours::new(&palette, &gen.maps.table),
            &RoadBand::near(&gen.roads, coord),
        );
        let tiles = mesh.tiles(16.0);
        assert!(tiles.len() >= 16, "{} tiles", tiles.len());
        let sorted = |mut all: Vec<[[u32; 3]; 3]>| {
            all.sort_unstable();
            all
        };
        let bits = |mesh: &TerrainMesh| -> Vec<[[u32; 3]; 3]> {
            mesh.triangles()
                .map(|t| t.map(|p| p.map(f32::to_bits)))
                .collect()
        };
        assert_eq!(
            sorted(tiles.iter().flat_map(bits).collect()),
            sorted(bits(&mesh))
        );
        for tile in &tiles {
            for axis in [0, 2] {
                let along = || tile.positions.iter().map(|p| p[axis]);
                let wide = along().fold(f32::MIN, f32::max) - along().fold(f32::MAX, f32::min);
                assert!(wide <= 16.0 + 2.0 * CELL_METRES, "{wide} m across");
            }
        }
    }

    /// Walking across gentle ground, the height stood on meets at each
    /// edge it crosses and lands on the corners.
    #[test]
    fn the_height_stood_on_is_smooth_across_gentle_ground() {
        let gen = slice_ground();
        let coord = gen.roads.lines[0].start().chunk();
        let n = Neighbourhood::gather(coord, |c| Some(Arc::new(gen.chunk(c)))).unwrap();
        let mut edges = 0;
        for y in 0..SIDE {
            for x in 0..SIDE {
                let here = corners(&n, x, y);
                assert!((surface_height(&n, x, y, 0.0, 0.0) - here[0]).abs() < 1e-4);
                assert!((surface_height(&n, x, y, 1.0, 1.0) - here[2]).abs() < 1e-4);
                if here[1] == corners(&n, x + 1, y)[0] && here[2] == corners(&n, x + 1, y)[3] {
                    edges += 1;
                    let (a, b) = (
                        surface_height(&n, x, y, 1.0, 0.3),
                        surface_height(&n, x + 1, y, 0.0, 0.3),
                    );
                    assert!((a - b).abs() < 1e-4, "({x}, {y}): {a} and {b}");
                }
            }
        }
        assert!(edges > 0, "the chunk holds shared edges");
    }

    /// A biome is drawn in its colour on the map, or in the ground colour
    /// `biome_grounds` gives it, and both are in the palette.
    #[test]
    fn every_biome_is_drawn_in_its_own_palette_colour() {
        let gen = slice_ground();
        let grounds = bundled_terrain_textures().biome_grounds;
        let palette = Palette::bundled();
        let colours = TerrainColours::new(&palette, &gen.maps.table);
        for (biome, &index) in gen.maps.table.biomes.iter().zip(&colours.biomes) {
            assert_eq!(
                palette.swatches[usize::from(index)].rgb,
                hex_rgb(grounds.get(&biome.key).unwrap_or(&biome.colour))
            );
        }
        for (overlay, &index) in gen.maps.table.overlays.iter().zip(&colours.overlays) {
            assert_eq!(
                palette.swatches[usize::from(index)].rgb,
                hex_rgb(&overlay.colour)
            );
        }
    }

    #[test]
    fn an_overlay_colours_the_ground_in_place_of_its_biome() {
        let table = slice_ground().maps.table;
        let colours = TerrainColours::new(&Palette::bundled(), &table);
        let farmland = table.find_overlay("farmland");
        let maphlia = table.find("maphlia_piedmont");
        let farmed = colours.overlays[farmland.unwrap()];
        assert_eq!(colours.ground(maphlia, farmland), farmed);
        assert_eq!(colours.ground(None, farmland), farmed);
        assert_eq!(
            colours.ground(maphlia, None),
            colours.biomes[maphlia.unwrap()]
        );
        assert_eq!(colours.ground(None, None), colours.unpainted);
    }
}
