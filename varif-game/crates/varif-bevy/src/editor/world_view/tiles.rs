//! The world view's ground, in tiles: which are drawn from where, and the
//! mesh of each.
//!
//! A tile is always [`QUADS`] squares a side. At level 0 a square is one
//! world cell, 2 m; each level up doubles it, and the one tile of
//! [`TOP_LEVEL`] holds the whole map. [`choose`] starts from that tile and
//! splits the ones that look coarsest until every square is about as small
//! on the screen as the [`Detail`] asks, or its budget of tiles is spent. So
//! what is drawn stays the same size whether the view holds the whole map or
//! one street, and only what is in view is ever made.
//!
//! The heights and biomes are the generator's own, with the edits, roads and
//! towns on them: what the game stands on.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use bevy::asset::RenderAssetUsages;
use bevy::math::{DVec2, DVec3};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::{Color, Mesh};
use varif_core::chunk::BLOCKED;
use varif_core::town::TownCell;
use varif_core::{
    biome_of, cell_walkable, far_width, generate_chunk_stamped, is_ford, is_water, overlay_of,
    ChunkCoord, WorldCell, CELLS_PER_MAP_CELL, CHUNK_SIZE, CLIFF, MAP_HEIGHT, MAP_WIDTH, RAMP,
    STAIRS,
};

use super::camera::{ViewCamera, CELL};
use super::painted::painted;
use crate::editor::terrain_mode::GroundNow;

/// Squares along each side of a tile.
pub const QUADS: i32 = 64;

/// The level whose one tile holds the whole map.
pub const TOP_LEVEL: u8 = 15;

/// The coarsest level that shows single cells' work: the small relief,
/// roads, town cells and buildings.
pub const CLOSE_LEVEL: u8 = 3;

/// One tile: its level, and its place in the grid of that level's tiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TileKey {
    pub level: u8,
    pub x: i32,
    pub y: i32,
}

impl TileKey {
    pub const TOP: TileKey = TileKey {
        level: TOP_LEVEL,
        x: 0,
        y: 0,
    };

    /// World cells along each side.
    pub fn side(self) -> i32 {
        QUADS << self.level
    }

    /// The tile's north-west cell.
    pub fn origin(self) -> WorldCell {
        WorldCell::new(self.x * self.side(), self.y * self.side())
    }

    /// The four tiles of the level below, less any off the map.
    pub fn children(self) -> impl Iterator<Item = TileKey> {
        let split = self.level > 0;
        (0..4)
            .filter(move |_| split)
            .map(move |i| TileKey {
                level: self.level - 1,
                x: self.x * 2 + i % 2,
                y: self.y * 2 + i / 2,
            })
            .filter(|key| {
                let at = key.origin();
                at.x < map_cells().0 && at.y < map_cells().1
            })
    }

    /// True when a change to `chunk` shows in the tile: it holds the chunk,
    /// or the chunk is at its edge, where its slopes are read across.
    pub fn shows(self, chunk: ChunkCoord) -> bool {
        let (at, cell, margin) = (self.origin(), chunk.origin(), 1 << self.level);
        let near = |tile: i32, chunk: i32| {
            chunk + CHUNK_SIZE > tile - margin && chunk < tile + self.side() + margin * 2
        };
        near(at.x, cell.x) && near(at.y, cell.y)
    }
}

/// The map's size in world cells.
pub fn map_cells() -> (i32, i32) {
    (
        MAP_WIDTH as i32 * CELLS_PER_MAP_CELL,
        MAP_HEIGHT as i32 * CELLS_PER_MAP_CELL,
    )
}

/// How finely the ground is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Detail {
    Low,
    #[default]
    Medium,
    High,
    Highest,
}

impl Detail {
    pub const ALL: [Detail; 4] = [Detail::Low, Detail::Medium, Detail::High, Detail::Highest];

    pub fn label(self) -> &'static str {
        match self {
            Detail::Low => "Low",
            Detail::Medium => "Medium",
            Detail::High => "High",
            Detail::Highest => "Highest",
        }
    }

    /// The width on the screen, in pixels, a square of ground is split past.
    fn square(self) -> f64 {
        match self {
            Detail::Low => 8.0,
            Detail::Medium => 4.0,
            Detail::High => 2.5,
            Detail::Highest => 1.6,
        }
    }

    /// The most tiles drawn at once, each about 8,400 triangles.
    pub fn budget(self) -> usize {
        match self {
            Detail::Low => 50,
            Detail::Medium => 160,
            Detail::High => 350,
            Detail::Highest => 800,
        }
    }
}

/// What the ground's colours show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    /// Each biome's colour on the map.
    #[default]
    Biomes,
    /// Bands of height.
    Height,
    /// The map drawn by hand, to trace.
    Painted,
    /// Where a person can walk: ramps yellow, cliffs red, blocked black.
    Walking,
    /// The edits, over a dimmed ground.
    Edits,
}

impl Look {
    pub const ALL: [Look; 5] = [
        Look::Biomes,
        Look::Height,
        Look::Painted,
        Look::Walking,
        Look::Edits,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Look::Biomes => "Biomes",
            Look::Height => "Height",
            Look::Painted => "Painted map",
            Look::Walking => "Walking",
            Look::Edits => "Edits",
        }
    }
}

/// The tiles to draw, and the ones to make first so that finer ones can be.
#[derive(Debug, Default, PartialEq)]
pub struct Choice {
    pub draw: Vec<TileKey>,
    /// Most wanted first.
    pub make: Vec<TileKey>,
}

struct Candidate {
    /// The width of the tile's squares on the screen, in pixels.
    square: f64,
    key: TileKey,
}

impl PartialEq for Candidate {
    fn eq(&self, other: &Candidate) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Candidate {}
impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Candidate) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Candidate {
    fn cmp(&self, other: &Candidate) -> Ordering {
        self.square
            .total_cmp(&other.square)
            .then_with(|| other.key.cmp(&self.key))
    }
}

/// The tiles to draw from `camera` in a picture `height` pixels high, with
/// heights drawn `tall` times over. `made` gives a finished tile's lowest and
/// highest ground, in metres. A tile is only split once every part of it in
/// view is made, so there is never a hole in the ground.
pub fn choose(
    camera: &ViewCamera,
    height: f64,
    tall: f64,
    detail: Detail,
    made: impl Fn(TileKey) -> Option<(f32, f32)>,
) -> Choice {
    let mut choice = Choice::default();
    if made(TileKey::TOP).is_none() {
        choice.make.push(TileKey::TOP);
        return choice;
    }
    let eye = camera.eye();
    let candidate = |key: TileKey, range: (f32, f32)| {
        let (low, high) = tile_box(key, range, tall);
        let depth = eye.distance(eye.clamp(low, high)).max(1.0);
        Candidate {
            square: CELL * f64::from(1 << key.level) / camera.metres_per_pixel(depth, height),
            key,
        }
    };
    // A tile not made yet is taken to reach as high and low as its parent.
    let mut heap = BinaryHeap::new();
    let top = made(TileKey::TOP).unwrap_or_default();
    heap.push(candidate(TileKey::TOP, top));
    while let Some(next) = heap.pop() {
        let full = choice.draw.len() + heap.len() + 4 > detail.budget();
        if next.key.level == 0 || next.square <= detail.square() || full {
            choice.draw.push(next.key);
            continue;
        }
        let range = made(next.key).unwrap_or_default();
        let parts: Vec<(TileKey, Option<(f32, f32)>)> = next
            .key
            .children()
            .map(|key| (key, made(key)))
            .filter(|&(key, own)| in_view(camera, tile_box(key, own.unwrap_or(range), tall)))
            .collect();
        if parts.iter().all(|(_, own)| own.is_some()) {
            for (key, own) in parts {
                heap.push(candidate(key, own.unwrap_or(range)));
            }
        } else {
            let missing = parts.iter().filter(|(_, own)| own.is_none());
            choice.make.extend(missing.map(|(key, _)| *key));
            choice.draw.push(next.key);
        }
    }
    choice
}

/// The box a tile's ground fits in, in world metres as drawn.
fn tile_box(key: TileKey, (low, high): (f32, f32), tall: f64) -> (DVec3, DVec3) {
    let at = key.origin();
    let side = f64::from(key.side()) * CELL;
    let corner = DVec2::new(f64::from(at.x), f64::from(at.y)) * CELL;
    (
        DVec3::new(corner.x, f64::from(low) * tall, corner.y),
        DVec3::new(corner.x + side, f64::from(high) * tall, corner.y + side),
    )
}

/// False when the whole box is off one side of the picture or behind the eye.
fn in_view(camera: &ViewCamera, (low, high): (DVec3, DVec3)) -> bool {
    let eye = camera.eye();
    // Inward sides of the picture, each through the eye.
    let corner = |x: f64, y: f64| camera.ray(DVec2::new(x, y));
    let (a, b, c, d) = (
        corner(0.0, 0.0),
        corner(1.0, 0.0),
        corner(1.0, 1.0),
        corner(0.0, 1.0),
    );
    let middle = corner(0.5, 0.5);
    let sides = [a.cross(b), b.cross(c), c.cross(d), d.cross(a), middle];
    sides.iter().all(|side| {
        let inward = if side.dot(middle) < 0.0 {
            -*side
        } else {
            *side
        };
        // The box's corner farthest inward.
        let far = DVec3::new(
            if inward.x > 0.0 { high.x } else { low.x },
            if inward.y > 0.0 { high.y } else { low.y },
            if inward.z > 0.0 { high.z } else { low.z },
        );
        (far - eye).dot(inward) >= 0.0
    })
}

/// A tile's finished mesh, in metres from its north-west corner, and the
/// lowest and highest ground in it.
pub struct TileMesh {
    pub mesh: Mesh,
    pub range: (f32, f32),
}

/// One corner of the tile's squares.
#[derive(Clone, Copy)]
struct Sample {
    height: f32,
    colour: [f32; 3],
    /// How far a building or a wall rises over it, in metres.
    rises: f32,
}

/// Samples along each side: the corners of the squares, and one more all
/// round for the slopes at the edge.
const ACROSS: usize = QUADS as usize + 3;

/// Metres to a storey, as the game's own houses have.
const STOREY: f32 = 3.0;

/// Makes one tile.
pub fn build(key: TileKey, look: Look, ground: &GroundNow) -> TileMesh {
    let origin = key.origin();
    let spacing = 1i32 << key.level;
    let cell_of =
        |i: usize, j: usize| origin.offset((i as i32 - 1) * spacing, (j as i32 - 1) * spacing);
    let close = key.level <= CLOSE_LEVEL;
    let roads = if close {
        road_samples(key, ground)
    } else {
        Vec::new()
    };
    let walking = (look == Look::Walking && key.level == 0).then(|| walk_flags(key, ground));
    let paint = Paint::new(ground);

    let heights: Vec<f32> = (0..ACROSS * ACROSS)
        .map(|n| ground.metres(cell_of(n % ACROSS, n / ACROSS), key.level))
        .collect();
    let wide = spacing as f32 * CELL as f32;
    // Far ground is flatter to the eye than it is, so it is shaded as if
    // steeper, or a mountain range would not show from across the map.
    let relief = 1.0 + 0.45 * f32::from(key.level.saturating_sub(4));

    let mut samples = Vec::with_capacity(ACROSS * ACROSS);
    for j in 0..ACROSS {
        for i in 0..ACROSS {
            let n = j * ACROSS + i;
            let cell = cell_of(i, j);
            let height = heights[n];
            let at = |i: usize, j: usize| heights[j.min(ACROSS - 1) * ACROSS + i.min(ACROSS - 1)];
            let (west, east) = (at(i.saturating_sub(1), j), at(i + 1, j));
            let (north, south) = (at(i, j.saturating_sub(1)), at(i, j + 1));
            let slope = [(east - west) / (2.0 * wide), (south - north) / (2.0 * wide)];
            let town = if close {
                town_cell_of(ground, cell)
            } else {
                None
            };
            // From far off a river is drawn wide enough to be seen.
            let river = town.is_none() && ground.maps.wet(cell, far_width(key.level.into()));
            let sea = !river && town.is_none() && is_water(cell, &ground.maps);
            let water = sea || river || matches!(town, Some((TownCell::Water, _)));
            let light = if sea || river {
                1.0
            } else {
                shade([slope[0] * relief, slope[1] * relief])
            };
            let steep = slope[0].abs().max(slope[1].abs());
            let road = close && roads[n];
            let base = match look {
                Look::Biomes | Look::Edits if water => paint.water(height),
                Look::Biomes | Look::Edits => match town {
                    Some((TownCell::Paved, _)) => paint.paved,
                    Some((TownCell::Blocked, _)) => paint.wall,
                    _ if road => paint.road,
                    town => paint.land(cell, town.map(|(kind, _)| kind), height, ground),
                },
                Look::Height if water => paint.water(height),
                Look::Height => band(height),
                Look::Painted if river => paint.water(height),
                Look::Painted => painted(cell, spacing).unwrap_or(paint.water(height)),
                Look::Walking => match &walking {
                    Some(flags) => walk_colour(flags[n], paint.water(height)),
                    None if water => paint.water(height),
                    None if matches!(town, Some((TownCell::Blocked, _))) => [0.01; 3],
                    // A step of more than a metre to a cell is a ledge.
                    None => mix([0.12, 0.22, 0.1], [0.6, 0.05, 0.03], (steep * 2.0).min(1.0)),
                },
            };
            let mut colour = base.map(|c| c * light);
            if look == Look::Edits {
                colour = edit_colour(cell, spacing, ground, colour);
            }
            samples.push(Sample {
                height: if sea { 0.0 } else { height },
                colour,
                rises: rise_of(town),
            });
        }
    }
    mesh_of(key, &samples, wide)
}

/// The mesh over a tile's samples.
fn mesh_of(key: TileKey, samples: &[Sample], wide: f32) -> TileMesh {
    let at = |i: usize, j: usize| samples[(j + 1) * ACROSS + i + 1];
    let side = QUADS as usize + 1;
    let mut out = Triangles::default();
    let mut range = (f32::MAX, f32::MIN);
    for j in 0..side {
        for i in 0..side {
            let s = at(i, j);
            range = (range.0.min(s.height), range.1.max(s.height));
            out.point([i as f32 * wide, s.height, j as f32 * wide], s.colour);
        }
    }
    // The far side of the biggest tiles is off the map.
    let on_map = |i: usize, j: usize| {
        let cell = key
            .origin()
            .offset((i as i32) << key.level, (j as i32) << key.level);
        cell.x < map_cells().0 && cell.y < map_cells().1
    };
    let quads = QUADS as usize;
    let (columns, rows) = (
        (0..quads).filter(|&i| on_map(i, 0)).count(),
        (0..quads).filter(|&j| on_map(0, j)).count(),
    );
    for j in 0..rows {
        for i in 0..columns {
            let n = (j * side + i) as u32;
            let s = side as u32;
            out.quad([n, n + 1, n + s + 1, n + s]);
        }
    }
    // A hem all round, hiding the cracks where a finer tile meets a coarser.
    let drop = wide * 2.0 + 8.0;
    let edges = [
        (0..columns + 1).map(|i| (i, 0)).collect::<Vec<_>>(),
        (0..columns + 1).map(|i| (i, rows)).collect(),
        (0..rows + 1).map(|j| (0, j)).collect(),
        (0..rows + 1).map(|j| (columns, j)).collect(),
    ];
    for edge in edges {
        let first = out.positions.len() as u32;
        for &(i, j) in &edge {
            let s = at(i, j);
            let (x, z) = (i as f32 * wide, j as f32 * wide);
            out.point([x, s.height, z], s.colour);
            out.point([x, s.height - drop, z], s.colour);
        }
        for n in 0..edge.len() as u32 - 1 {
            let a = first + n * 2;
            out.quad([a, a + 2, a + 3, a + 1]);
        }
    }
    // Buildings and walls, a block a square, with only their outer faces.
    for j in 0..rows {
        for i in 0..columns {
            let s = at(i, j);
            if s.rises <= 0.0 {
                continue;
            }
            let top = s.height + s.rises;
            range.1 = range.1.max(top);
            let half = wide / 2.0;
            let (x, z) = (i as f32 * wide, j as f32 * wide);
            let (x0, x1, z0, z1) = (x - half, x + half, z - half, z + half);
            out.face(
                [[x0, top, z0], [x1, top, z0], [x1, top, z1], [x0, top, z1]],
                ROOF,
            );
            for (di, dj, a, b, light) in [
                (0, -1, (x0, z0), (x1, z0), 0.75),
                (0, 1, (x0, z1), (x1, z1), 0.55),
                (-1, 0, (x0, z0), (x0, z1), 0.9),
                (1, 0, (x1, z0), (x1, z1), 0.45),
            ] {
                let next =
                    samples[((j as i32 + 1 + dj) as usize) * ACROSS + (i as i32 + 1 + di) as usize];
                let foot = if next.rises > 0.0 {
                    next.height + next.rises
                } else {
                    next.height.min(s.height)
                };
                if foot < top {
                    out.face(
                        [
                            [a.0, top, a.1],
                            [b.0, top, b.1],
                            [b.0, foot, b.1],
                            [a.0, foot, a.1],
                        ],
                        WALLS.map(|c| c * light),
                    );
                }
            }
        }
    }
    TileMesh {
        mesh: out.mesh(),
        range,
    }
}

const ROOF: [f32; 3] = [0.35, 0.12, 0.07];
const WALLS: [f32; 3] = [0.62, 0.52, 0.38];

#[derive(Default)]
struct Triangles {
    positions: Vec<[f32; 3]>,
    colours: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl Triangles {
    fn point(&mut self, at: [f32; 3], [r, g, b]: [f32; 3]) {
        self.positions.push(at);
        self.colours.push([r, g, b, 1.0]);
    }

    fn quad(&mut self, [a, b, c, d]: [u32; 4]) {
        self.indices.extend([a, d, b, b, d, c]);
    }

    fn face(&mut self, corners: [[f32; 3]; 4], colour: [f32; 3]) {
        let n = self.positions.len() as u32;
        for corner in corners {
            self.point(corner, colour);
        }
        self.quad([n, n + 1, n + 2, n + 3]);
    }

    fn mesh(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            // Not kept in memory once the graphics card has it.
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colours)
        .with_inserted_indices(Indices::U32(self.indices))
    }
}

/// For each sample of a close tile, whether a road runs through its square.
fn road_samples(key: TileKey, ground: &GroundNow) -> Vec<bool> {
    let mut on = vec![false; ACROSS * ACROSS];
    let origin = key.origin().offset(-(1 << key.level), -(1 << key.level));
    let end = origin.offset(
        ((ACROSS as i32) << key.level) - 1,
        ((ACROSS as i32) << key.level) - 1,
    );
    let (lo, hi) = (origin.chunk(), end.chunk());
    for cy in lo.y..=hi.y {
        for cx in lo.x..=hi.x {
            let chunk = ChunkCoord::new(cx, cy);
            let mask = ground.roads.road_mask(chunk);
            for (n, _) in mask.iter().enumerate().filter(|(_, road)| **road) {
                let n = n as i32;
                let cell = chunk.origin().offset(n % CHUNK_SIZE, n / CHUNK_SIZE);
                let i = (cell.x - origin.x) >> key.level;
                let j = (cell.y - origin.y) >> key.level;
                let across = 0..ACROSS as i32;
                if across.contains(&i) && across.contains(&j) {
                    on[j as usize * ACROSS + i as usize] = true;
                }
            }
        }
    }
    on
}

/// Each sample's flags in a tile of single cells, from the chunks the game
/// walks on.
fn walk_flags(key: TileKey, ground: &GroundNow) -> Vec<u8> {
    let first = key.origin().offset(-1, -1);
    let mut flags = vec![0; ACROSS * ACROSS];
    let (lo, hi) = (
        first.chunk(),
        first.offset(ACROSS as i32 - 1, ACROSS as i32 - 1).chunk(),
    );
    for cy in lo.y..=hi.y {
        for cx in lo.x..=hi.x {
            let coord = ChunkCoord::new(cx, cy);
            let chunk = generate_chunk_stamped(coord, &ground.maps, &ground.roads, &ground.stamps);
            for y in 0..CHUNK_SIZE as u32 {
                for x in 0..CHUNK_SIZE as u32 {
                    let cell = coord.cell(x, y);
                    let (i, j) = (cell.x - first.x, cell.y - first.y);
                    let across = 0..ACROSS as i32;
                    if across.contains(&i) && across.contains(&j) {
                        flags[j as usize * ACROSS + i as usize] = chunk.flags(x, y);
                    }
                }
            }
        }
    }
    flags
}

fn walk_colour(flags: u8, water: [f32; 3]) -> [f32; 3] {
    if flags & BLOCKED != 0 {
        [0.01, 0.01, 0.01]
    } else if flags & varif_core::WATER != 0 && (!cell_walkable(flags) || is_ford(flags)) {
        water
    } else if flags & CLIFF != 0 {
        [0.6, 0.05, 0.03]
    } else if flags & (RAMP | STAIRS) != 0 {
        [0.7, 0.55, 0.06]
    } else {
        [0.12, 0.22, 0.1]
    }
}

/// The ground's light at a slope, lit from the north-west.
fn shade([east, south]: [f32; 2]) -> f32 {
    let long = (east * east + south * south + 1.0).sqrt();
    // A light at 45 degrees: the level is lit at about 0.85.
    let lit = (0.5 * east + 0.5 * south + 0.707) / long;
    0.25 + 0.85 * lit.max(0.0)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// The colour of a height, in metres: green low ground, through tan and
/// brown, to white.
fn band(height: f32) -> [f32; 3] {
    const BANDS: [(f32, [f32; 3]); 7] = [
        (0.0, [0.10, 0.28, 0.10]),
        (300.0, [0.28, 0.42, 0.14]),
        (900.0, [0.62, 0.52, 0.22]),
        (1800.0, [0.45, 0.24, 0.10]),
        (3200.0, [0.30, 0.17, 0.12]),
        (5000.0, [0.55, 0.52, 0.52]),
        (8000.0, [0.95, 0.95, 1.00]),
    ];
    let above = BANDS.partition_point(|(from, _)| *from <= height);
    match (above.checked_sub(1).map(|i| BANDS[i]), BANDS.get(above)) {
        (Some((from, a)), Some(&(to, b))) => mix(a, b, (height - from) / (to - from)),
        (Some((_, a)), None) => a,
        (None, _) => BANDS[0].1,
    }
}

/// An edited sample: red where raised, blue where lowered, green where only
/// painted, over the ground's own colour dimmed.
fn edit_colour(cell: WorldCell, spacing: i32, ground: &GroundNow, under: [f32; 3]) -> [f32; 3] {
    let edits = &ground.maps.edits;
    let dim = under.map(|c| c * 0.45);
    // Far off, a square is marked if its chunk is, or the work of an
    // afternoon would be lost between the samples.
    let (dh, painted) = if spacing > 8 {
        let chunks = (spacing / CHUNK_SIZE).clamp(1, 8);
        let at = cell.chunk();
        let found = (0..chunks)
            .flat_map(|y| (0..chunks).map(move |x| ChunkCoord::new(at.x + x, at.y + y)))
            .find_map(|chunk| edits.chunk(chunk));
        (
            found
                .and_then(|edits| edits.cells.first())
                .map_or(0, |edit| edit.dh),
            found.is_some(),
        )
    } else {
        (edits.height_delta(cell), edits.biome(cell).is_some())
    };
    let strength = 0.35 + (f32::from(dh.unsigned_abs()) / 20.0).min(0.65);
    match dh.cmp(&0) {
        Ordering::Greater => mix(dim, [0.9, 0.05, 0.03], strength),
        Ordering::Less => mix(dim, [0.03, 0.12, 0.95], strength),
        Ordering::Equal if painted => mix(dim, [0.05, 0.8, 0.2], 0.6),
        Ordering::Equal => dim,
    }
}

/// The colours of the ground, ready to light.
struct Paint {
    biomes: Vec<[f32; 3]>,
    overlays: Vec<[f32; 3]>,
    unpainted: [f32; 3],
    farmland: Option<usize>,
    road: [f32; 3],
    paved: [f32; 3],
    wall: [f32; 3],
}

impl Paint {
    fn new(ground: &GroundNow) -> Paint {
        let table = &ground.maps.table;
        let linear = |hex: &String| {
            let colour = bevy::color::Srgba::hex(hex).unwrap_or(bevy::color::Srgba::WHITE);
            let colour = Color::from(colour).to_linear();
            [colour.red, colour.green, colour.blue]
        };
        Paint {
            biomes: table.biomes.iter().map(|b| linear(&b.colour)).collect(),
            overlays: table.overlays.iter().map(|o| linear(&o.colour)).collect(),
            unpainted: [0.3, 0.3, 0.28],
            farmland: table.find_overlay("farmland"),
            road: [0.68, 0.45, 0.20],
            paved: [0.42, 0.38, 0.33],
            wall: [0.20, 0.17, 0.15],
        }
    }

    /// Open country's: its overlay's, or its biome's.
    fn land(
        &self,
        cell: WorldCell,
        town: Option<TownCell>,
        height: f32,
        ground: &GroundNow,
    ) -> [f32; 3] {
        let overlay = match town {
            Some(TownCell::Field) => self.farmland,
            Some(_) => None,
            None => overlay_of(ground.seed, cell, &ground.maps),
        };
        let biome = || biome_of(ground.seed, cell, &ground.maps);
        let own = overlay
            .and_then(|at| self.overlays.get(at))
            .or_else(|| biome().and_then(|at| self.biomes.get(at)))
            .copied()
            .unwrap_or(self.unpainted);
        // The high peaks pale, as snow would have them.
        mix(
            own,
            [0.85, 0.87, 0.92],
            ((height - 3800.0) / 2500.0).clamp(0.0, 0.7),
        )
    }

    /// The sea, darker with depth.
    fn water(&self, height: f32) -> [f32; 3] {
        let deep = (-height / 400.0).clamp(0.0, 1.0);
        mix([0.05, 0.20, 0.32], [0.01, 0.05, 0.13], deep)
    }
}

fn rise_of(town: Option<(TownCell, u32)>) -> f32 {
    match town {
        Some((TownCell::Blocked, storeys)) => storeys as f32 * STOREY,
        _ => 0.0,
    }
}

/// How far a building or a wall rises over a cell, in metres.
pub fn rises(ground: &GroundNow, cell: WorldCell) -> f32 {
    rise_of(town_cell_of(ground, cell))
}

/// What a town makes of a cell, and how many storeys stand on it.
fn town_cell_of(ground: &GroundNow, cell: WorldCell) -> Option<(TownCell, u32)> {
    let stamp = ground.stamps.footprint(cell)?;
    let kind = stamp.town_cell(cell)?;
    let storeys = match stamp.house_lot(cell) {
        // Two where the town does not say, as the game's houses have.
        Some(lot) => stamp.building(lot).and_then(|b| b.storeys).unwrap_or(2),
        None => 1,
    };
    Some((kind, storeys))
}
