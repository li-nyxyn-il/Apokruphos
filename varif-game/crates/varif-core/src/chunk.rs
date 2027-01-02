//! The chunk generator (C2 step 29): the rule layers of one 32 x 32 chunk of
//! the generated world, height and biome, from the authored maps and a seed.
//!
//! The micro world is a pure function of small authored data plus a seed
//! (Bevy world page, 5b). Nobody stores the ground: [`generate_chunk`] works a
//! chunk out whenever it is needed, from `(seed, chunk, maps)`, and gives the
//! same bytes every time, on every machine and on `wasm32`. It never touches
//! `World.rng`, so building a chunk can never change history.
//!
//! - **Height.** The height map is sampled between the centres of its
//!   pixels (bilinear, in sixteenths of a step), seeded value noise adds the
//!   local relief, and the sum is rounded to an absolute height step, an
//!   `i16`: one step is [`STEP_METRES`] above sea level, the same everywhere.
//!   There is no 0 to 7 range here; that is only for hand-made town stamps.
//! - **Ramps and cliffs.** Where two next-door cells (sharing an edge)
//!   differ by exactly one step, both are marked [`RAMP`]: the slope is
//!   walkable and is drawn as a ramp. Where they differ by more, both are
//!   marked [`CLIFF`], and a person cannot step between them. This is the
//!   town rule for heights ([`crate::TownGrid::connects`]); a generated ramp
//!   is only a slope, never the town's stairs that join any step.
//! - **Water.** A cell is [`WATER`] where its painted height is at or below
//!   sea level, and in the rivers and lakes of [`crate::water`] and the
//!   streams and ponds of [`crate::streams`]. The ground is cut to hold them.
//! - **Biome.** Each cell reads the biome map at a point moved a little from
//!   itself: a smooth seeded warp and a per-cell seeded jitter. Borders
//!   between biomes then wander and dither instead of following the map's
//!   pixel edges, with no transition art for each pair of biomes.
//! - **Terrain edits.** Hand-made corrections in whole steps, and painted
//!   biomes, from `data/world/edits/heights` ([`crate::edits`], step 67),
//!   are added last, before rounding; ramps, cliffs and water follow them.
//!   With no edits the ground is exactly the maps' and the seed's.
//!
//! Every value is worked out from the cell's world coordinates alone, never
//! from its place inside a chunk, so two chunks agree along the edge they
//! share and chunks can be built in any order. Only whole numbers are used.
//!
//! Every tuning number here is an `ASSUMPTION` (marked where it stands), to
//! be retuned on the real Blender sculpt.

use crate::maps::{MapGrid, WorldMaps, STEP_METRES};
use crate::rng::{derive, DOMAIN_GROUND};
use crate::space::{ChunkCoord, WorldCell, CHUNK_SIZE};
use crate::water::{far_width, BANK};

/// Sixteenths of a height step: the fixed-point unit heights are blended in
/// before they are rounded to whole steps.
const SUB: i64 = 16;

/// A layer of value noise: corner values on a square lattice, blended
/// between them.
#[derive(Clone, Copy, Debug)]
struct Octave {
    /// The lattice spacing, in cells.
    spacing: i32,
    /// The largest corner value either way, in sixteenths of a step (for
    /// height) or in cells (for the biome warp).
    amplitude: i64,
}

/// The local relief the generator adds to the painted height.
/// ASSUMPTION: a broad swell of up to 3 steps (about 3 m) on a 64-cell
/// lattice and a ripple of up to 1 step on a 16-cell lattice. Their slopes
/// stay well under a step a cell, so the noise alone never makes a cliff:
/// cliffs come only from steep painted ground.
const RELIEF: [Octave; 2] = [
    Octave {
        spacing: 64,
        amplitude: 3 * SUB,
    },
    Octave {
        spacing: 16,
        amplitude: SUB,
    },
];

/// The macro relief (Pixel Vista spec D2, roadmap step 56): the mountain
/// detail the painted map is too coarse to hold, as ridged value noise on
/// lattices of 64 to 1,024 cells. Amplitudes are in sixteenths of a step,
/// and each octave is in [`ground_height`] and in [`ground_height_coarse`]
/// at the far levels whose samples are close enough to show it.
/// PLACEHOLDER: about 160 m of ridge on the 2 km lattice, falling off by
/// about 0.4 an octave, up to about 260 m in all; each octave's slope stays
/// under a step a cell, so cliffs come where several ridges meet.
const MACRO: [Octave; 5] = [
    Octave {
        spacing: 1024,
        amplitude: 160 * SUB,
    },
    Octave {
        spacing: 512,
        amplitude: 64 * SUB,
    },
    Octave {
        spacing: 256,
        amplitude: 24 * SUB,
    },
    Octave {
        spacing: 128,
        amplitude: 8 * SUB,
    },
    Octave {
        spacing: 64,
        amplitude: 3 * SUB,
    },
];

/// The macro relief's mask, from the painted map: none at all below these,
/// and full at or above the second (Pixel Vista spec §2.4: "masked by
/// painted slope, elevation and the mountain biomes"). The strongest of the
/// three wins. PLACEHOLDER: elevation from 1,500 m to 3,000 m, and slope
/// from a grade of 20% to 40% across a map pixel. A mountain biome is full.
const MACRO_HEIGHT: (i64, i64) = (1500, 3000);
const MACRO_GRADE_PERMILLE: (i64, i64) = (200, 400);
/// Full strength of the mask.
const MASK_FULL: i64 = 256;
/// The side of a cell, in metres.
const CELL_METRES: i64 = 2;

/// How far a biome border wanders from the map's pixel edge.
/// ASSUMPTION: up to 24 cells (about 48 m) either way, on a 32-cell lattice.
const BIOME_WARP: Octave = Octave {
    spacing: 32,
    amplitude: 24,
};

/// How far each cell's biome sample is jittered, so a border dithers.
/// ASSUMPTION: up to 4 cells either way.
const BIOME_DITHER: i64 = 4;

/// The tags that keep the generator's draws apart inside [`DOMAIN_GROUND`].
const TAG_RELIEF: u64 = 1;
const TAG_WARP_X: u64 = 2;
const TAG_WARP_Y: u64 = 3;
const TAG_DITHER: u64 = 4;
const TAG_MACRO: u64 = 5;
const TAG_SHORE: u64 = 6;
const TAG_EDGE: u64 = 7;

/// The flag of a cell that is one step from a next-door cell: a walkable
/// slope, drawn as a ramp.
pub const RAMP: u8 = 1;
/// The flag of a cell that is more than one step from a next-door cell: a
/// cliff edge, which a person cannot step across.
pub const CLIFF: u8 = 2;
/// The flag of a cell of water, which a person cannot stand on: the sea
/// (ground whose painted height is at or below sea level), or a river or lake
/// ([`crate::water`]).
pub const WATER: u8 = 4;
/// The flag of a road cell (step 30, [`crate::road_raster`]): always
/// walkable.
pub const ROAD: u8 = 8;
/// The flag of water a person can cross. With [`ROAD`] it is a bridge, the
/// default crossing; without it the water is shallow and is waded
/// ([`is_ford`]).
pub const BRIDGE: u8 = 16;
/// The flag of a road cell graded as stairs or a switchback, where the road
/// climbs more than a step between two of its cells: it joins its next-door
/// cells whatever the step, as a town's ramp cell does. A town stamp's ramp
/// cells (step 31) are marked the same way.
pub const STAIRS: u8 = 32;
/// The flag of a cell a person cannot stand on although it is dry ground: a
/// town stamp's blocked cell (a wall, a building), or, from step 32, a
/// blocking prop.
pub const BLOCKED: u8 = 64;
/// The flag of a cell inside a town stamp's footprint (step 31,
/// [`crate::stamp`]): the stamp replaced the generated ground there.
pub const STAMP: u8 = 128;

/// The cells along one side of a chunk.
const SIDE: usize = CHUNK_SIZE as usize;
/// The cells of a chunk.
const CELLS: usize = SIDE * SIDE;

/// The rule layers of one generated 32 x 32 chunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub coord: ChunkCoord,
    /// Absolute height steps above sea level, row by row from the top left.
    height: Vec<i16>,
    /// The biome of each cell: 0 for none (sea, unpainted land or off the
    /// maps), otherwise its place in the biome table plus one.
    biome: Vec<u8>,
    /// The overlay of each cell, farmland or marsh: 0 for none, otherwise
    /// its place in the biome table's overlays plus one. Not part of
    /// [`Chunk::to_bytes`]: it changes no ground, and what it grows shows in
    /// the props.
    overlay: Vec<u8>,
    /// [`RAMP`] and [`CLIFF`] for each cell.
    flags: Vec<u8>,
    /// The prop scattered on each cell (step 32, [`crate::scatter`]): 0 for
    /// none, otherwise its place in the scatter table's props plus one. Not
    /// part of [`Chunk::to_bytes`]: a blocking prop already shows there as
    /// [`BLOCKED`], and [`Chunk::props_digest`] pins the rest.
    props: Vec<u8>,
    /// The cells inside a town stamp's footprint that are open country or a
    /// field, for a view to draw as the land round the town. Not part of
    /// [`Chunk::to_bytes`]: they are walked like any other of the stamp's.
    country: Vec<bool>,
}

impl Chunk {
    fn index(x: u32, y: u32) -> usize {
        assert!(x < CHUNK_SIZE as u32 && y < CHUNK_SIZE as u32);
        y as usize * SIDE + x as usize
    }

    /// The height of cell `(x, y)` of the chunk, in steps above sea level.
    pub fn height(&self, x: u32, y: u32) -> i16 {
        self.height[Self::index(x, y)]
    }

    /// The biome of cell `(x, y)`, by its place in the biome table, or
    /// `None` for sea, unpainted land or a cell off the maps.
    pub fn biome(&self, x: u32, y: u32) -> Option<usize> {
        self.biome[Self::index(x, y)]
            .checked_sub(1)
            .map(usize::from)
    }

    /// The overlay lying on cell `(x, y)`, by its place in the biome table's
    /// overlays.
    pub fn overlay(&self, x: u32, y: u32) -> Option<usize> {
        self.overlay[Self::index(x, y)]
            .checked_sub(1)
            .map(usize::from)
    }

    /// The [`RAMP`] and [`CLIFF`] flags of cell `(x, y)`.
    pub fn flags(&self, x: u32, y: u32) -> u8 {
        self.flags[Self::index(x, y)]
    }

    /// True when cell `(x, y)` is one step from a next-door cell.
    pub fn ramp(&self, x: u32, y: u32) -> bool {
        self.flags(x, y) & RAMP != 0
    }

    /// True when cell `(x, y)` is more than one step from a next-door cell.
    pub fn cliff(&self, x: u32, y: u32) -> bool {
        self.flags(x, y) & CLIFF != 0
    }

    /// True when cell `(x, y)` is water.
    pub fn water(&self, x: u32, y: u32) -> bool {
        self.flags(x, y) & WATER != 0
    }

    /// True when cell `(x, y)` is a road cell.
    pub fn road(&self, x: u32, y: u32) -> bool {
        self.flags(x, y) & ROAD != 0
    }

    /// True when cell `(x, y)` is a road cell on water.
    pub fn bridge(&self, x: u32, y: u32) -> bool {
        self.flags(x, y) & (BRIDGE | ROAD) == BRIDGE | ROAD
    }

    /// True when cell `(x, y)` is a road cell graded as stairs, or a town
    /// stamp's ramp cell.
    pub fn stairs(&self, x: u32, y: u32) -> bool {
        self.flags(x, y) & STAIRS != 0
    }

    /// True when cell `(x, y)` is blocked dry ground.
    pub fn blocked(&self, x: u32, y: u32) -> bool {
        self.flags(x, y) & BLOCKED != 0
    }

    /// True when cell `(x, y)` is inside a town stamp's footprint.
    pub fn stamped(&self, x: u32, y: u32) -> bool {
        self.flags(x, y) & STAMP != 0
    }

    /// True when cell `(x, y)` is open country or a field inside a town
    /// stamp's footprint.
    pub fn country(&self, x: u32, y: u32) -> bool {
        self.country[Self::index(x, y)]
    }

    /// Leaves a cell of a town stamp as open country, with this overlay on it
    /// by its place in the biome table's overlays.
    pub(crate) fn leave_open(&mut self, x: u32, y: u32, overlay: Option<usize>) {
        let i = Self::index(x, y);
        self.country[i] = true;
        self.overlay[i] = overlay.map_or(0, |o| u8::try_from(o + 1).expect("at most 255 overlays"));
    }

    /// The prop scattered on cell `(x, y)`, by its place in the scatter
    /// table's props, or `None`.
    pub fn prop(&self, x: u32, y: u32) -> Option<usize> {
        self.props[Self::index(x, y)]
            .checked_sub(1)
            .map(usize::from)
    }

    /// Puts a prop on cell `(x, y)`, by its place in the scatter table.
    pub(crate) fn set_prop(&mut self, x: u32, y: u32, prop: usize) {
        self.props[Self::index(x, y)] = u8::try_from(prop + 1).expect("at most 255 props");
    }

    /// Takes the prop off cell `(x, y)`, and lets people walk there if it
    /// was in their way.
    pub(crate) fn clear_prop(&mut self, x: u32, y: u32) {
        if std::mem::take(&mut self.props[Self::index(x, y)]) != 0 {
            self.clear_flags(x, y, BLOCKED);
        }
    }

    /// A 64-bit digest of the chunk's coordinates and its props, row by row
    /// (FNV-1a), for pinning scatter in tests.
    pub fn props_digest(&self) -> u64 {
        let mut bytes = Vec::with_capacity(8 + CELLS);
        bytes.extend_from_slice(&self.coord.x.to_le_bytes());
        bytes.extend_from_slice(&self.coord.y.to_le_bytes());
        bytes.extend_from_slice(&self.props);
        fnv1a(&bytes)
    }

    /// True when a person can stand on cell `(x, y)`: it is dry ground that
    /// is not blocked, or a road cell (a bridge included).
    pub fn walkable(&self, x: u32, y: u32) -> bool {
        cell_walkable(self.flags(x, y))
    }

    /// True when `a` and `b` are next-door cells of this chunk that a person
    /// can step between: both are walkable, and their heights differ by at
    /// most one step or either is a road's stairs.
    pub fn joins(&self, a: (u32, u32), b: (u32, u32)) -> bool {
        a.0.abs_diff(b.0) + a.1.abs_diff(b.1) == 1
            && cells_join(
                (self.height(a.0, a.1), self.flags(a.0, a.1)),
                (self.height(b.0, b.1), self.flags(b.0, b.1)),
            )
    }

    /// A chunk with these heights and flags, row by row from the top
    /// left, and no biome or props: for tests that need exact ground.
    #[cfg(test)]
    pub(crate) fn from_layers(coord: ChunkCoord, height: Vec<i16>, flags: Vec<u8>) -> Chunk {
        assert_eq!(height.len(), CELLS);
        assert_eq!(flags.len(), CELLS);
        Chunk {
            coord,
            height,
            biome: vec![0; CELLS],
            overlay: vec![0; CELLS],
            flags,
            props: vec![0; CELLS],
            country: vec![false; CELLS],
        }
    }

    /// Adds flags to cell `(x, y)`.
    pub(crate) fn add_flags(&mut self, x: u32, y: u32, flags: u8) {
        self.flags[Self::index(x, y)] |= flags;
    }

    /// Takes flags off cell `(x, y)`.
    pub(crate) fn clear_flags(&mut self, x: u32, y: u32, flags: u8) {
        self.flags[Self::index(x, y)] &= !flags;
    }

    /// The chunk's layers as bytes, for comparing chunks across runs and
    /// machines: its coordinates, then each cell's height (little-endian),
    /// biome and flags, row by row.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(8 + CELLS * 4);
        bytes.extend_from_slice(&self.coord.x.to_le_bytes());
        bytes.extend_from_slice(&self.coord.y.to_le_bytes());
        for i in 0..CELLS {
            bytes.extend_from_slice(&self.height[i].to_le_bytes());
            bytes.push(self.biome[i]);
            bytes.push(self.flags[i]);
        }
        bytes
    }

    /// A 64-bit digest of [`Chunk::to_bytes`] (FNV-1a), for pinning chunks
    /// in tests.
    pub fn digest(&self) -> u64 {
        fnv1a(&self.to_bytes())
    }
}

/// FNV-1a over bytes: a fixed, well-known digest that no library upgrade
/// can change.
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

/// True when two next-door cells of generated ground at these heights join:
/// they differ by at most one step (the town rule, with no stairs).
pub fn ground_joins(a: i16, b: i16) -> bool {
    a.abs_diff(b) <= 1
}

/// True when a cell with these flags can be stood on: dry ground that is not
/// [`BLOCKED`], a road cell (a bridge over water included), or a ford.
pub fn cell_walkable(flags: u8) -> bool {
    flags & BLOCKED == 0 && (flags & WATER == 0 || flags & (ROAD | BRIDGE) != 0)
}

/// True when a cell with these flags is shallow water, which is waded.
pub fn is_ford(flags: u8) -> bool {
    flags & (WATER | BRIDGE | ROAD) == WATER | BRIDGE
}

/// True when two next-door cells, each given as its height and flags, join:
/// both are walkable, and they differ by at most a step or either is a
/// road's stairs (the town rule, where stairs are its ramp cells).
pub fn cells_join(a: (i16, u8), b: (i16, u8)) -> bool {
    cell_walkable(a.1)
        && cell_walkable(b.1)
        && (ground_joins(a.0, b.0) || (a.1 | b.1) & STAIRS != 0)
}

/// True when a world cell is water: its painted height, blended between
/// pixel centres, plus its terrain edit (step 67), is at or below sea
/// level. So an edit can raise a shore out of the sea or sink a cell into
/// it. Rivers and lakes are water whatever the ground.
pub fn is_water(cell: WorldCell, maps: &WorldMaps) -> bool {
    is_sea(cell, maps) || maps.wet(cell, 0)
}

/// True when a cell of water is shallow enough to wade: a stream or a small
/// river, or a ford of a bigger one, and no deeper water.
fn is_shallow(cell: WorldCell, maps: &WorldMaps) -> bool {
    !is_sea(cell, maps) && !maps.water.wet(cell, 0) && maps.streams.shallow(cell, maps)
}

pub(crate) fn is_sea(cell: WorldCell, maps: &WorldMaps) -> bool {
    painted_sub_steps(cell, maps) + edit_sub_steps(cell, maps) <= 0
}

/// The ground at a cell with the rivers, the lakes and their banks on it
/// ([`crate::water`]), in sixteenths of a step. They stop at the sea.
fn with_water(cell: WorldCell, maps: &WorldMaps, ground: i64, least: i32) -> i64 {
    if maps.water.is_empty() && maps.streams.is_empty() || is_sea(cell, maps) {
        return ground;
    }
    let laid_back = match maps.landforms.in_gorge(cell) {
        true => GORGE_BANK,
        false => BANK,
    };
    maps.shape_water(cell, ground, least, laid_back)
}

/// How many cells from a river in a gorge the ground is let down to it.
const GORGE_BANK: i32 = 6;

/// The most [`edge_noise`] is, either way.
pub(crate) const EDGE_NOISE: i64 = 256;

/// How far a landform's edge strays at a cell ([`crate::landforms`]), the
/// same in every world, on a lattice of `spacing` cells. Each `kind` strays
/// its own way.
pub(crate) fn edge_noise(cell: WorldCell, kind: u64, spacing: i32, amplitude: i64) -> i64 {
    let octave = Octave { spacing, amplitude };
    value_noise(0, TAG_EDGE, kind, octave, cell)
}

/// The most [`shore_noise`] is, either way.
pub(crate) const SHORE_NOISE: i64 = 256;

/// How far a shore strays at a cell, the same in every world: a river is
/// drawn on the map by hand, not made from the seed.
pub(crate) fn shore_noise(cell: WorldCell) -> i64 {
    let octave = Octave {
        spacing: 12,
        amplitude: SHORE_NOISE,
    };
    value_noise(0, TAG_SHORE, 0, octave, cell)
}

/// How hard the ground is for a river to cut at a cell, from 1 to 5 times
/// [`EASY_CUT`], in patches from 100 m to 60 miles wide. It is what makes a
/// river wander where the land is flat. At a `size` in cells only patches as
/// big as that count.
pub(crate) fn hard_to_cut(cell: WorldCell, size: i32) -> i64 {
    let patches = [48, 480, 4800, 48_000].into_iter().zip(1..);
    let hard = patches.map(|(spacing, octave)| {
        let amplitude = EASY_CUT;
        let patch = Octave { spacing, amplitude };
        match spacing < size {
            true => EASY_CUT,
            false => EASY_CUT + value_noise(0, TAG_SHORE, octave, patch, cell),
        }
    });
    EASY_CUT + hard.sum::<i64>() / 2
}

pub(crate) const EASY_CUT: i64 = 64;

/// A cell's terrain edit (roadmap step 67), in sixteenths of a step: 0
/// where the cell is unedited.
fn edit_sub_steps(cell: WorldCell, maps: &WorldMaps) -> i64 {
    i64::from(maps.edits.height_delta(cell)) * SUB
}

/// The rule layers of one chunk: its height and biome, and its ramps and
/// cliffs. The same seed, chunk and maps give the same chunk every time.
pub fn generate_chunk(seed: u64, coord: ChunkCoord, maps: &WorldMaps) -> Chunk {
    generate_chunk_with_heights(seed, coord, maps, |cell| ground_height(seed, cell, maps))
}

/// [`generate_chunk`] with each cell's height from `height` in place of the
/// generated ground's: the ramps and cliffs follow those heights. Town
/// stamps (step 31) use it.
pub(crate) fn generate_chunk_with_heights(
    seed: u64,
    coord: ChunkCoord,
    maps: &WorldMaps,
    height_of: impl Fn(WorldCell) -> i16,
) -> Chunk {
    let origin = coord.origin();
    // The chunk's heights with a one-cell apron from each neighbour, so the
    // edge cells' ramps and cliffs see the cells across the border.
    let apron = SIDE + 2;
    let mut heights = Vec::with_capacity(apron * apron);
    for y in -1..=CHUNK_SIZE {
        for x in -1..=CHUNK_SIZE {
            heights.push(height_of(origin.offset(x, y)));
        }
    }
    // (x, y) in apron coordinates, where the chunk's own cells are 1..=32.
    let at = |x: usize, y: usize| heights[y * apron + x];
    let mut height = Vec::with_capacity(CELLS);
    let mut biome = Vec::with_capacity(CELLS);
    let mut overlay = Vec::with_capacity(CELLS);
    let mut flags = Vec::with_capacity(CELLS);
    for y in 1..=SIDE {
        for x in 1..=SIDE {
            let here = at(x, y);
            let mut flag = 0;
            for (nx, ny) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                match here.abs_diff(at(nx, ny)) {
                    0 => {}
                    1 => flag |= RAMP,
                    _ => flag |= CLIFF,
                }
            }
            height.push(here);
            let cell = origin.offset(x as i32 - 1, y as i32 - 1);
            if is_water(cell, maps) {
                flag |= WATER;
                if is_shallow(cell, maps) {
                    flag |= BRIDGE;
                }
            }
            biome.push(ground_biome(seed, cell, maps));
            overlay.push(ground_overlay(seed, cell, maps));
            flags.push(flag);
        }
    }
    Chunk {
        coord,
        height,
        biome,
        overlay,
        flags,
        props: vec![0; CELLS],
        country: vec![false; CELLS],
    }
}

/// The generated height of one world cell, in absolute steps above sea
/// level: the painted height blended between pixel centres, plus the macro
/// relief where the map is high, steep or mountain (spec D2), with the
/// gorges and buttes on it ([`crate::landforms`]), plus the
/// seeded local relief, plus the cell's terrain edit in whole steps (step
/// 67, spec §10.3), with the rivers and lakes in it ([`crate::water`]),
/// rounded to the nearest step. A cell off the maps
/// takes the height of the nearest edge of the maps.
pub fn ground_height(seed: u64, cell: WorldCell, maps: &WorldMaps) -> i16 {
    let ground = natural_ground(seed, cell, maps) + edit_sub_steps(cell, maps);
    let ground = with_water(cell, maps, ground, 0);
    let steps = (ground + SUB / 2).div_euclid(SUB);
    steps.clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16
}

/// Sixteenths of a height step: the unit of [`ground_height_coarse`].
pub const SUB_STEPS: i32 = SUB as i32;

/// The coarse height of the ground at a world cell, for drawing distant
/// ground (Pixel Vista spec §2.1, roadmap step 45), in sixteenths of a step
/// ([`SUB_STEPS`]) above sea level: the painted height blended between pixel
/// centres and the macro relief (spec D2, roadmap step 56), the same as
/// [`ground_height`] without the seeded local relief of up to 4 steps and
/// without rounding to a step. A cell's terrain edit (step 67) is in at
/// every level, as it is in the near ground. So are rivers and lakes, with a
/// river no narrower than the level can show ([`crate::water::far_width`]).
///
/// `lod` is the far terrain's level: its samples are 2^`lod` cells apart,
/// and a macro octave is left out once its lattice is less than twice that,
/// so a level never shows detail finer than its samples. At level 0 every
/// octave is in, so the near and far ground agree. Only whole numbers are
/// used, so every machine and `wasm32` agree.
pub fn ground_height_coarse(seed: u64, maps: &WorldMaps, cell: WorldCell, lod: u32) -> i32 {
    let spacing = 1i64 << (lod + 1).min(40);
    let height = natural_coarse(seed, cell, maps, spacing) + edit_sub_steps(cell, maps);
    let height = with_water(cell, maps, height, far_width(lod));
    height.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// The ground at a cell as the maps and the seed alone make it, in sixteenths
/// of a step: no terrain edits and no water. The streams find their way over
/// it ([`crate::streams`]).
pub(crate) fn natural_ground(seed: u64, cell: WorldCell, maps: &WorldMaps) -> i64 {
    let relief: i64 = RELIEF
        .iter()
        .enumerate()
        .map(|(i, octave)| value_noise(seed, TAG_RELIEF, i as u64, *octave, cell))
        .sum();
    natural_coarse(seed, cell, maps, 1) + relief
}

/// [`natural_ground`] as it looks from far off: no local relief, and only the
/// macro relief on lattices of at least `spacing` cells.
pub(crate) fn natural_coarse(seed: u64, cell: WorldCell, maps: &WorldMaps, spacing: i64) -> i64 {
    let land = painted_sub_steps(cell, maps) + macro_sub_steps(seed, cell, maps, spacing);
    let lod = spacing.max(1).ilog2().saturating_sub(1);
    maps.landforms.shape(cell, land, lod)
}

/// The macro relief at a cell, in sixteenths of a step: the octaves of
/// [`MACRO`] on lattices of at least `min_spacing` cells, ridged, scaled by
/// the painted map's mask at the cell. Each octave is ridged as
/// `(A - |n|)² / A` for value noise `n` of amplitude `A`, which folds the
/// noise's zero line into a sharp crest, and less `A / 3`, about its mean,
/// so the relief carves as much as it raises and the painted height stays
/// the ground's average.
fn macro_sub_steps(seed: u64, cell: WorldCell, maps: &WorldMaps, min_spacing: i64) -> i64 {
    let mask = macro_mask(cell, maps);
    if mask == 0 {
        return 0;
    }
    let ridges: i64 = MACRO
        .iter()
        .enumerate()
        .filter(|(_, octave)| i64::from(octave.spacing) >= min_spacing)
        .map(|(i, octave)| {
            let a = octave.amplitude;
            let r = a - value_noise(seed, TAG_MACRO, i as u64, *octave, cell).abs();
            (r * r).div_euclid(a) - a / 3
        })
        .sum();
    (ridges * mask).div_euclid(MASK_FULL)
}

/// The macro relief's strength at a cell, 0 to [`MASK_FULL`]: each map
/// pixel's strongest of its height, its slope and its biome, blended between
/// pixel centres as the painted height is, so the relief fades in and out
/// with no seam at a pixel's edge.
fn macro_mask(cell: WorldCell, maps: &WorldMaps) -> i64 {
    let height = &maps.height;
    let grid = height.grid;
    let per = i64::from(grid.cells_per_pixel());
    let ramp = |value: i64, (lo, hi): (i64, i64)| {
        ((value - lo) * MASK_FULL / (hi - lo)).clamp(0, MASK_FULL)
    };
    let pixel = |x: u32, y: u32| -> i64 {
        if maps.biome.grid == grid
            && maps
                .biome
                .biome(x, y)
                .and_then(|b| maps.table.biomes.get(b))
                .is_some_and(|b| b.mountain)
        {
            return MASK_FULL;
        }
        let metres = |x: u32, y: u32| i64::from(height.metres(x, y));
        let elevation = ramp(metres(x, y), MACRO_HEIGHT);
        // The steeper way across the pixel, from its neighbours either side
        // (or itself at the map's edge), as a grade in thousandths.
        let (xl, xr) = (x.saturating_sub(1), (x + 1).min(grid.width - 1));
        let (yt, yb) = (y.saturating_sub(1), (y + 1).min(grid.height - 1));
        let permille = |rise: i64, a: u32, b: u32| {
            rise.abs() * 1000 / (i64::from(b - a).max(1) * per * CELL_METRES)
        };
        let across = permille(metres(xr, y) - metres(xl, y), xl, xr);
        let down = permille(metres(x, yb) - metres(x, yt), yt, yb);
        let grade = ramp(across.max(down), MACRO_GRADE_PERMILLE);
        elevation.max(grade)
    };
    blend_pixels(cell, grid, pixel)
}

/// The generated biome of one world cell: 0 for none, otherwise its place
/// in the biome table plus one.
fn ground_biome(seed: u64, cell: WorldCell, maps: &WorldMaps) -> u8 {
    if let Some(painted) = maps.edits.biome(cell) {
        return painted as u8 + 1;
    }
    match border_sample(seed, cell, maps.biome.grid) {
        Some((x, y)) => maps.biome.biome(x, y).map_or(0, |b| b as u8 + 1),
        None => 0,
    }
}

/// The overlay of one world cell: 0 for none, otherwise its place in the
/// biome table's overlays plus one. Its borders wander as the biomes' do, so
/// an overlay painted to a biome's edge keeps to it.
fn ground_overlay(seed: u64, cell: WorldCell, maps: &WorldMaps) -> u8 {
    let Some(map) = &maps.overlay else {
        return 0;
    };
    match border_sample(seed, cell, map.grid) {
        Some((x, y)) => map.overlay(x, y).map_or(0, |o| o as u8 + 1),
        None => 0,
    }
}

/// The map pixel a cell takes its biome from: the pixel at a point moved a
/// little from the cell, so that borders wander and dither. `None` off the
/// map.
fn border_sample(seed: u64, cell: WorldCell, grid: MapGrid) -> Option<(u32, u32)> {
    let warp = |tag| value_noise(seed, tag, 0, BIOME_WARP, cell);
    let dither = |axis: u64| {
        let span = 2 * BIOME_DITHER as u64 + 1;
        let h = derive(
            seed,
            DOMAIN_GROUND,
            &[TAG_DITHER, axis, key(cell.x), key(cell.y)],
        );
        (h % span) as i64 - BIOME_DITHER
    };
    grid.pixel_of(cell)?;
    // The moved sample stays on the maps, so the maps' own edge does not
    // dither into "no biome".
    let per = i64::from(grid.cells_per_pixel());
    let bounds = |offset: u32, size: u32| {
        let lo = i64::from(offset) * per;
        (lo, lo + i64::from(size) * per - 1)
    };
    let (x_lo, x_hi) = bounds(grid.offset.0, grid.width);
    let (y_lo, y_hi) = bounds(grid.offset.1, grid.height);
    let dx = warp(TAG_WARP_X) + dither(0);
    let dy = warp(TAG_WARP_Y) + dither(1);
    let sample = WorldCell::new(
        (i64::from(cell.x) + dx).clamp(x_lo, x_hi) as i32,
        (i64::from(cell.y) + dy).clamp(y_lo, y_hi) as i32,
    );
    grid.pixel_of(sample)
}

/// The generated biome of one world cell, by its place in the biome table,
/// or `None` for sea, unpainted land or a cell off the maps.
pub fn biome_of(seed: u64, cell: WorldCell, maps: &WorldMaps) -> Option<usize> {
    ground_biome(seed, cell, maps)
        .checked_sub(1)
        .map(usize::from)
}

/// The overlay lying on one world cell, farmland or marsh, by its place in the
/// biome table's overlays.
pub fn overlay_of(seed: u64, cell: WorldCell, maps: &WorldMaps) -> Option<usize> {
    ground_overlay(seed, cell, maps)
        .checked_sub(1)
        .map(usize::from)
}

/// The painted height at a cell's centre, blended between the centres of the
/// height map's pixels, in sixteenths of a step.
fn painted_sub_steps(cell: WorldCell, maps: &WorldMaps) -> i64 {
    let map = &maps.height;
    blend_pixels(cell, map.grid, |x, y| {
        i64::from(map.metres(x, y)) * SUB / i64::from(STEP_METRES)
    })
}

/// A value of each map pixel, blended between pixel centres at a cell's
/// centre and rounded to a whole number. A cell off the map takes the value
/// of the nearest edge.
fn blend_pixels(cell: WorldCell, grid: MapGrid, value: impl Fn(u32, u32) -> i64) -> i64 {
    let per = i64::from(grid.cells_per_pixel());
    // Half-cell units, so a cell's centre and a pixel's centre are both
    // whole numbers: the cell's centre is 2x + 1, and pixel i's centre is
    // 2 (i + offset) per + per.
    let along = |c: i32, offset: u32, size: u32| {
        let u = 2 * i64::from(c) + 1 - (2 * i64::from(offset) * per + per);
        let i = u.div_euclid(2 * per);
        let t = u.rem_euclid(2 * per);
        let last = i64::from(size) - 1;
        let lo = i.clamp(0, last) as u32;
        let hi = (i + 1).clamp(0, last) as u32;
        (lo, hi, t)
    };
    let (x0, x1, tx) = along(cell.x, grid.offset.0, grid.width);
    let (y0, y1, ty) = along(cell.y, grid.offset.1, grid.height);
    let span = 2 * per;
    let top = value(x0, y0) * (span - tx) + value(x1, y0) * tx;
    let bottom = value(x0, y1) * (span - tx) + value(x1, y1) * tx;
    let blended = top * (span - ty) + bottom * ty;
    let den = span * span;
    (2 * blended + den).div_euclid(2 * den)
}

/// Seeded value noise at a cell: corner values on the octave's lattice,
/// each from `-amplitude` to `amplitude`, blended between the four corners
/// around the cell.
fn value_noise(seed: u64, tag: u64, octave: u64, o: Octave, cell: WorldCell) -> i64 {
    let s = o.spacing;
    let (lx, tx) = (cell.x.div_euclid(s), i64::from(cell.x.rem_euclid(s)));
    let (ly, ty) = (cell.y.div_euclid(s), i64::from(cell.y.rem_euclid(s)));
    let span = 2 * o.amplitude as u64 + 1;
    let corner = |x: i32, y: i32| {
        let h = derive(seed, DOMAIN_GROUND, &[tag, octave, key(x), key(y)]);
        (h % span) as i64 - o.amplitude
    };
    let s = i64::from(s);
    let top = corner(lx, ly) * (s - tx) + corner(lx + 1, ly) * tx;
    let bottom = corner(lx, ly + 1) * (s - tx) + corner(lx + 1, ly + 1) * tx;
    let blended = top * (s - ty) + bottom * ty;
    let den = s * s;
    (2 * blended + den).div_euclid(2 * den)
}

/// A signed coordinate as a key field for [`derive`].
fn key(v: i32) -> u64 {
    u64::from(v as u32)
}

/// One chunk with its roads laid on it (step 30): [`generate_chunk`], then
/// [`RoadNet::lay`](crate::road_raster::RoadNet::lay).
pub fn generate_chunk_with_roads(
    seed: u64,
    coord: ChunkCoord,
    maps: &WorldMaps,
    roads: &crate::road_raster::RoadNet,
) -> Chunk {
    let mut chunk = generate_chunk(seed, coord, maps);
    roads.lay(&mut chunk, seed, maps);
    chunk
}
