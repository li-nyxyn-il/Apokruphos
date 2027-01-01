//! Streams, rivers and ponds worked out from the height map (Casimir, 31 Dec
//! 2026), on top of those drawn by hand ([`crate::water`]).
//!
//! `varif survey-water` works out which way the rain runs off every pixel of
//! the height map, over the whole world at once ([`crate::drainage`]), and
//! writes what it finds to `data/world/maps/streams.bin`: one pixel for one of
//! the height map's. So every stream has a source, runs down to the sea, a
//! lake or a bigger river, and never ends at the edge of a chunk.
//!
//! Between one pixel and the next, some 370 m, a stream's bends are worked
//! out where they are needed, from the ground and the two pixels alone
//! ([`Streams::course`]): each piece is halved again and again, and each new
//! point is moved to where the ground suits it best. Every chunk that sees a
//! piece of a stream finds the same bends.
//!
//! A stream's height is kept as how far it lies below the ground it runs
//! through, so streams stay in their beds if the ground is moved a little. On
//! a new height map they must be surveyed again: `varif check-data` says so.
//!
//! Everything is whole numbers, so every machine makes the same streams.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
#[cfg(not(target_arch = "wasm32"))]
use std::io::Write;
use std::sync::{Arc, RwLock};

use flate2::bufread::ZlibDecoder;
#[cfg(not(target_arch = "wasm32"))]
use flate2::{write::ZlibEncoder, Compression};

use crate::chunk::natural_ground;
use crate::data::WorldFile;
use crate::maps::{MapError, MapGrid, WorldMaps, HEIGHT_PNG};
use crate::rng::{derive, DOMAIN_GROUND};
use crate::road_raster::RoadNet;
use crate::space::{WorldCell, CHUNK_SIZE};
use crate::stamp::APRON;
use crate::water::{edges, far_width, flood_where, inside, off_line, Banks, Near, BANK, SUB, WIDEN};

/// The ways a stream may run from a pixel, round from the east by the south.
pub(crate) const WAYS: [(i32, i32); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

/// How wide a stream of each size is, in cells. Size 0 is no stream.
pub(crate) const WIDTHS: [i32; 16] = [
    0, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64, 96, 128, 192, 256,
];

/// A stream no wider than this is shallow all along. ASSUMPTION: 32 m.
const WADED: i32 = 16;
/// A river up to this wide has fords. ASSUMPTION: 130 m.
const FORDED: i32 = 64;

/// The widest a stream may be that is only drawn near by, and the first level
/// of the far view that draws a stream straight from pixel to pixel.
const STRAIGHT: u32 = 5;

/// How often the way between two pixels is halved for its bends, and how many
/// pieces that makes.
const HALVINGS: u32 = 4;
const BENDS: usize = 1 << HALVINGS;

/// How far a pond may reach from its deepest point, in cells.
pub(crate) const REACHES: [i32; 4] = [128, 512, 2048, 4096];

/// The side of the blocks the pixels are kept in.
const BLOCK: u32 = 64;

/// How many tiles, courses and ponds are kept, of each.
const KEPT: usize = 8192;

/// How `streams.bin` begins.
const NOTE: &str = "varif-survey";
/// Stands for a turn where a stream meets water that is no stream.
const MOUTH: u8 = 8;

const TAG_NODE: u64 = 20;
const TAG_FORD: u64 = 21;

/// What the survey found at one pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Node {
    /// Which of [`WAYS`] the water runs.
    pub way: u8,
    /// How wide the stream is, a place in [`WIDTHS`]. 0 for none.
    pub size: u8,
    pub lies: Lies,
}

/// How the water of a pixel lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lies {
    /// So many steps below the ground of the pixel's lowest point; above it
    /// in a lake.
    Below(i32),
    /// In a pond so many steps deep, no further across than one of
    /// [`REACHES`].
    Pond { deep: i32, reach: u8 },
}

impl Default for Lies {
    fn default() -> Lies {
        Lies::Below(0)
    }
}

/// How far above the ground a stream may be kept: under a lake.
const ABOVE: i32 = 64;

impl Node {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn to_grey(self) -> u16 {
        let (pond, high) = match self.lies {
            Lies::Below(cut) => (0, (cut + ABOVE).clamp(0, 255) as u16),
            Lies::Pond { deep, reach } => {
                (1, deep.clamp(1, 63) as u16 | u16::from(reach.min(3)) << 6)
            }
        };
        if self.size == 0 && pond == 0 {
            return 0;
        }
        high << 8 | pond << 7 | u16::from(self.size & 15) << 3 | u16::from(self.way & 7)
    }

    pub(crate) fn from_grey(grey: u16) -> Option<Node> {
        let high = i32::from(grey >> 8);
        let node = Node {
            way: (grey & 7) as u8,
            size: (grey >> 3 & 15) as u8,
            lies: match grey & 128 != 0 {
                true => Lies::Pond {
                    deep: high & 63,
                    reach: (high >> 6) as u8,
                },
                false => Lies::Below(high - ABOVE),
            },
        };
        (node.size > 0 || grey & 128 != 0).then_some(node)
    }
}

/// The streams of a maps folder, laid out to be looked up by cell. Cheap to
/// copy.
#[derive(Clone, Debug, Default)]
pub struct Streams(Option<Laid>);

#[derive(Clone, Debug)]
struct Laid {
    survey: Arc<Survey>,
    clear: Arc<KeepClear>,
    kept: Arc<Kept>,
}

impl PartialEq for Streams {
    fn eq(&self, other: &Streams) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => a.survey == b.survey && a.clear == b.clear,
            (None, None) => true,
            _ => false,
        }
    }
}

impl Eq for Streams {}

/// What `streams.bin` says.
#[derive(Debug, PartialEq, Eq)]
struct Survey {
    grid: MapGrid,
    seed: u64,
    /// The `sha256:` of the height map it was made from.
    base: String,
    /// The pixels with water, block by block, each in order of its place.
    /// Each is a pixel's [`Node`], as [`Node::to_grey`] gives it.
    blocks: Vec<Vec<(u16, u16)>>,
}

type PondCache = RwLock<BTreeMap<(u32, u32), Option<Arc<Pond>>>>;
type CourseCache = RwLock<BTreeMap<(i32, i32), Arc<[Bend]>>>;

/// What was laid out so far.
#[derive(Debug, Default)]
struct Kept {
    tiles: RwLock<BTreeMap<(u32, i32, i32), Arc<Tile>>>,
    ponds: PondCache,
    /// Those with all their bends, by the pixel they run from.
    courses: CourseCache,
}

/// The water near one tile of the world.
#[derive(Debug, Default)]
struct Tile {
    pieces: Vec<Piece>,
    ponds: Vec<Arc<Pond>>,
    /// The towns streams keep out of.
    towns: Vec<(WorldCell, WorldCell)>,
}

/// One straight piece of a stream.
#[derive(Clone, Copy, Debug)]
struct Piece {
    a: Bend,
    b: Bend,
    shallow: bool,
}

/// One point of a stream's course.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bend {
    pub cell: WorldCell,
    /// The height of the water, in steps.
    pub level: i32,
    /// The width of the water, in cells.
    pub width: i32,
}

/// The point `n` parts of `of` on the way from `a` to `b`.
fn mix(a: Bend, b: Bend, n: i32, of: i32) -> Bend {
    let mix = |a: i32, b: i32| (a * (of - n) + b * n).div_euclid(of);
    Bend {
        cell: WorldCell::new(mix(a.cell.x, b.cell.x), mix(a.cell.y, b.cell.y)),
        level: mix(a.level, b.level),
        width: mix(a.width, b.width),
    }
}

/// A pond's shore and the height of its water, in steps.
#[derive(Debug)]
struct Pond {
    level: i32,
    shore: Vec<(i32, i32)>,
    /// The corners of the rectangle round it.
    lo: WorldCell,
    hi: WorldCell,
}

/// What streams go round: the towns, and the roads, which they cross as
/// seldom as they can.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeepClear {
    towns: Vec<(WorldCell, WorldCell)>,
    /// The pieces of road near each block of [`ROAD_BLOCK`] cells.
    roads: BTreeMap<(i32, i32), Vec<(WorldCell, WorldCell)>>,
}

const ROAD_BLOCK: i32 = 128;
/// How near a road a stream does not like to come, in cells.
const BY_ROAD: i32 = 10;

impl KeepClear {
    pub fn of(file: &WorldFile) -> KeepClear {
        let towns = file.towns.iter().map(|grid| {
            let origin = grid.origin_cell();
            let far = origin.offset(grid.width() as i32 - 1, grid.depth() as i32 - 1);
            (origin.offset(-APRON, -APRON), far.offset(APRON, APRON))
        });
        let mut roads: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for line in &RoadNet::of(file).lines {
            for pair in line.points.windows(2) {
                for block in crate::water::near_blocks(pair[0], pair[1], BY_ROAD, ROAD_BLOCK) {
                    roads.entry(block).or_default().push((pair[0], pair[1]));
                }
            }
        }
        KeepClear {
            towns: towns.collect(),
            roads,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn towns(&self) -> &[(WorldCell, WorldCell)] {
        &self.towns
    }

    fn roads_at(&self, cell: WorldCell) -> &[(WorldCell, WorldCell)] {
        let block = (cell.x.div_euclid(ROAD_BLOCK), cell.y.div_euclid(ROAD_BLOCK));
        self.roads.get(&block).map_or(&[], Vec::as_slice)
    }

    fn by_road(&self, cell: WorldCell) -> bool {
        let near = i64::from(BY_ROAD) * SUB;
        (self.roads_at(cell).iter()).any(|&(a, b)| off_line(cell, a, b).0 <= near)
    }

    fn in_town(&self, cell: WorldCell) -> bool {
        self.towns.iter().any(|&town| holds(town, cell))
    }

    /// How often the way from `a` to `b` crosses a road.
    fn crossings(&self, a: WorldCell, b: WorldCell) -> i64 {
        if self.roads.is_empty() {
            return 0;
        }
        let middle = WorldCell::new((a.x + b.x) / 2, (a.y + b.y) / 2);
        let mut met: Vec<(WorldCell, WorldCell)> = Vec::new();
        for cell in [a, middle, b] {
            for &road in self.roads_at(cell) {
                if crosses((a, b), road) && !met.contains(&road) {
                    met.push(road);
                }
            }
        }
        met.len() as i64
    }
}

fn holds((lo, hi): (WorldCell, WorldCell), cell: WorldCell) -> bool {
    (lo.x..=hi.x).contains(&cell.x) && (lo.y..=hi.y).contains(&cell.y)
}

/// Whether two lines cross.
fn crosses((a, b): (WorldCell, WorldCell), (c, d): (WorldCell, WorldCell)) -> bool {
    let side = |p: WorldCell, q: WorldCell, r: WorldCell| {
        i64::from(q.x - p.x) * i64::from(r.y - p.y) - i64::from(q.y - p.y) * i64::from(r.x - p.x)
            > 0
    };
    side(a, b, c) != side(a, b, d) && side(c, d, a) != side(c, d, b)
}

/// The far view's level that asks for rivers at least `least` wide either
/// side ([`far_width`]).
fn level_of(least: i32) -> u32 {
    (0..8)
        .find(|&lod| far_width(lod) >= least)
        .unwrap_or_default()
}

impl Survey {
    fn node(&self, x: i32, y: i32) -> Option<Node> {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        if x >= self.grid.width || y >= self.grid.height {
            return None;
        }
        let block = &self.blocks[self.block(x / BLOCK, y / BLOCK)];
        let place = (y % BLOCK * BLOCK + x % BLOCK) as u16;
        let at = block.binary_search_by_key(&place, |&(p, _)| p).ok()?;
        Node::from_grey(block[at].1)
    }

    fn block(&self, x: u32, y: u32) -> usize {
        (y * self.grid.width.div_ceil(BLOCK) + x) as usize
    }

    /// The pixel some way from another, both by their place in the map.
    fn next(&self, place: usize, way: u8) -> Option<usize> {
        let (wide, tall) = (self.grid.width as i32, self.grid.height as i32);
        let (dx, dy) = WAYS[usize::from(way)];
        let (x, y) = (place as i32 % wide + dx, place as i32 / wide + dy);
        let holds = x >= 0 && y >= 0 && x < wide && y < tall;
        holds.then(|| (y * wide + x) as usize)
    }

    fn put(&mut self, place: usize, grey: u16) {
        let wide = self.grid.width as usize;
        let (x, y) = ((place % wide) as u32, (place / wide) as u32);
        let block = self.block(x / BLOCK, y / BLOCK);
        self.blocks[block].push(((y % BLOCK * BLOCK + x % BLOCK) as u16, grey));
    }

    /// Lays a pond at a pixel, over the stream there if there is one.
    fn put_pond(&mut self, place: usize, grey: u16) {
        let wide = self.grid.width as usize;
        let (x, y) = ((place % wide) as u32, (place / wide) as u32);
        let block = self.block(x / BLOCK, y / BLOCK);
        let within = (y % BLOCK * BLOCK + x % BLOCK) as u16;
        match (self.blocks[block].iter_mut()).find(|(at, _)| *at == within) {
            Some((_, was)) => *was = *was & 127 | grey,
            None => self.put(place, grey),
        }
    }
}

/// The lowest point of a pixel, of a few tried, and its height in steps: where
/// a stream through the pixel runs.
pub(crate) fn low_point(
    seed: u64,
    maps: &WorldMaps,
    clear: &KeepClear,
    (x, y): (i32, i32),
) -> (WorldCell, i32) {
    let per = maps.height.grid.cells_per_pixel();
    let h = derive(0, DOMAIN_GROUND, &[TAG_NODE, x as u64, y as u64]);
    let corner = maps.height.grid.pixel_origin(x as u32, y as u32);
    (0..5)
        .map(|n| {
            // One near the middle and one in each quarter of the pixel.
            let r = |shift: u32| (h >> (shift + 6 * n) & 63) as i32;
            let (dx, dy) = match n {
                0 => (0, 0),
                1 => (-1, -1),
                2 => (1, -1),
                3 => (-1, 1),
                _ => (1, 1),
            };
            let along = |d: i32, r: i32| per / 2 + (d * per * 5 + (r - 32) * per / 5) / 24;
            let cell = corner.offset(along(dx, r(0)), along(dy, r(30)));
            let ground = natural_ground(seed, cell, maps);
            let mut cost = ground;
            if clear.by_road(cell) {
                cost += 40 * SUB;
            }
            if clear.in_town(cell) {
                cost += 400 * SUB;
            }
            (cost, n, cell, ground)
        })
        .min_by_key(|&(cost, n, ..)| (cost, n))
        .map(|(_, _, cell, ground)| (cell, ground.div_euclid(SUB) as i32))
        .expect("five were tried")
}

/// The shore of the water that would stand `deep` steps deep at `from`, where
/// the ground is `low`, if it spreads no further than `reach`.
pub(crate) fn pond_shore(
    seed: u64,
    maps: &WorldMaps,
    from: WorldCell,
    level: i32,
    reach: i32,
) -> Option<Vec<(i32, i32)>> {
    let top = i64::from(level) * SUB;
    flood_where(from, reach, |cell| {
        maps.height.grid.pixel_of(cell).is_some() && natural_ground(seed, cell, maps) <= top
    })
}

/// What is kept under `key`, made first if it is not. When too much is kept it
/// is all forgotten: it can be made again, the same.
fn remember<K: Ord, V: Clone>(
    kept: &RwLock<BTreeMap<K, V>>,
    key: K,
    make: impl FnOnce() -> V,
) -> V {
    let known = (kept.read().expect("no lock is poisoned").get(&key)).cloned();
    known.unwrap_or_else(|| {
        let made = make();
        let mut kept = kept.write().expect("no lock is poisoned");
        if kept.len() >= KEPT {
            kept.clear();
        }
        kept.insert(key, made.clone());
        made
    })
}

/// Writes a whole number, seven bits to a byte.
#[cfg(not(target_arch = "wasm32"))]
fn write_number(out: &mut Vec<u8>, mut number: usize) {
    while number > 127 {
        out.push(number as u8 & 127 | 128);
        number >>= 7;
    }
    out.push(number as u8);
}

fn read_number(bytes: &mut impl Iterator<Item = u8>) -> Option<usize> {
    let mut number = 0;
    for shift in (0..56).step_by(7) {
        let byte = bytes.next()?;
        number |= usize::from(byte & 127) << shift.min(usize::BITS - 8);
        if byte < 128 {
            return Some(number);
        }
    }
    None
}

impl Streams {
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// The `sha256:` of the height map they were worked out from.
    pub fn base(&self) -> Option<&str> {
        self.0.as_ref().map(|laid| laid.survey.base.as_str())
    }

    /// The same streams, to be laid out again.
    pub(crate) fn afresh(&self) -> Streams {
        Streams(self.0.as_ref().map(|laid| Laid {
            kept: Arc::default(),
            ..laid.clone()
        }))
    }

    /// The same streams, going round what is in `clear`.
    pub(crate) fn keeping(&self, clear: KeepClear) -> Streams {
        Streams(self.0.as_ref().map(|laid| Laid {
            clear: Arc::new(clear),
            kept: Arc::default(),
            survey: laid.survey.clone(),
        }))
    }

    /// Streams with no pixel of water yet.
    fn dry(grid: MapGrid, seed: u64, base: String) -> Survey {
        let count = grid.width.div_ceil(BLOCK) * grid.height.div_ceil(BLOCK);
        Survey {
            grid,
            seed,
            base,
            blocks: vec![Vec::new(); count as usize],
        }
    }

    fn laid(mut survey: Survey) -> Streams {
        for block in &mut survey.blocks {
            block.sort_unstable();
            block.shrink_to_fit();
        }
        Streams(Some(Laid {
            survey: Arc::new(survey),
            clear: Arc::default(),
            kept: Arc::default(),
        }))
    }

    /// Reads a [`crate::maps::STREAMS_FILE`], made for a height map on `grid`.
    pub(crate) fn from_bytes(bytes: &[u8], grid: MapGrid) -> Result<Streams, MapError> {
        let bad = |message: &str| MapError::BadStreams {
            message: format!("{message}; run `cargo run --release -- survey-water`"),
        };
        let end = bytes.iter().position(|&b| b == b'\n').unwrap_or(0);
        let note = std::str::from_utf8(&bytes[..end]).unwrap_or_default();
        let words: Vec<&str> = note.split(' ').collect();
        let [NOTE, seed, base, wide, tall] = words[..] else {
            return Err(bad("it is not a file of streams"));
        };
        let seed = seed.parse().map_err(|_| bad("it has no seed"))?;
        if [wide, tall] != [grid.width.to_string(), grid.height.to_string()] {
            return Err(bad(&format!(
                "it is for a map of {wide} x {tall}, and {HEIGHT_PNG} is {} x {}",
                grid.width, grid.height
            )));
        }
        let mut rest = &bytes[end + 1..];
        let mut parts = Vec::new();
        for _ in 0..5 {
            // Reading from a slice leaves it at the start of the next part.
            let mut part = Vec::new();
            let limit = 8 * u64::from(grid.width) * u64::from(grid.height);
            (ZlibDecoder::new(&mut rest).take(limit).read_to_end(&mut part))
                .map_err(|_| bad("it is damaged"))?;
            parts.push(part.into_iter());
        }
        let short = || bad("it is cut short");
        let [mut sources, mut turns, mut wider, mut lies, mut ponds] =
            <[_; 5]>::try_from(parts).expect("there are five");

        let mut survey = Streams::dry(grid, seed, base.to_string());
        let area = grid.width as usize * grid.height as usize;
        let mut known = vec![0u64; area.div_ceil(64)];
        let mut at = 0;
        while let Some(step) = read_number(&mut sources) {
            at += step;
            let mut place = at;
            let (mut way, mut size) = (0, 1);
            loop {
                if place >= area {
                    return Err(bad("a stream leaves the map"));
                }
                if known[place / 64] >> (place % 64) & 1 == 1 {
                    break;
                }
                let turn = turns.next().ok_or_else(short)?;
                if turn == MOUTH {
                    break;
                }
                known[place / 64] |= 1 << (place % 64);
                way = (way + turn) & 7;
                size = (size + wider.next().ok_or_else(short)?) & 15;
                let high = u16::from(lies.next().ok_or_else(short)?);
                let grey = high << 8 | u16::from(size) << 3 | u16::from(way);
                survey.put(place, grey);
                place = survey.next(place, way).unwrap_or(area);
                if place == area {
                    break;
                }
            }
        }
        let mut at = 0;
        while let Some(step) = read_number(&mut ponds) {
            at += step;
            if at >= area {
                return Err(bad("a pond is off the map"));
            }
            let high = u16::from(ponds.next().ok_or_else(short)?);
            survey.put_pond(at, high << 8 | 128);
        }
        Ok(Streams::laid(survey))
    }

    /// The bytes of a [`crate::maps::STREAMS_FILE`] for what the survey found.
    ///
    /// After a line that says what it was made from, it has five parts, each
    /// packed with zlib. The streams are followed one by one from their
    /// sources down to water, or to a stream already followed: the first part
    /// has the way from each source to the next, the second the turns, the
    /// third how much wider each pixel is than the one before, and the fourth
    /// how the water lies. The last has the ponds. So it takes a third of
    /// what a picture would.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn to_bytes(grid: MapGrid, seed: u64, base: &str, nodes: &[u16]) -> Vec<u8> {
        let survey = Streams::dry(grid, seed, base.to_string());
        let streams = |place: usize| nodes[place] >> 3 & 15 != 0;
        let mut fed = vec![false; nodes.len()];
        for place in (0..nodes.len()).filter(|&place| streams(place)) {
            if let Some(next) = survey.next(place, (nodes[place] & 7) as u8) {
                fed[next] = true;
            }
        }
        let mut parts: [Vec<u8>; 5] = Default::default();
        let mut known = vec![false; nodes.len()];
        let (mut last, mut last_pond) = (0, 0);
        for source in 0..nodes.len() {
            if nodes[source] & 128 != 0 {
                write_number(&mut parts[4], source - last_pond);
                parts[4].push((nodes[source] >> 8) as u8);
                last_pond = source;
            }
            if !streams(source) || fed[source] {
                continue;
            }
            write_number(&mut parts[0], source - last);
            last = source;
            let mut place = source;
            let (mut way, mut size) = (0, 1);
            while !known[place] {
                if !streams(place) {
                    parts[1].push(MOUTH);
                    break;
                }
                known[place] = true;
                let grey = nodes[place];
                let (to, wide) = ((grey & 7) as u8, (grey >> 3 & 15) as u8);
                parts[1].push(to.wrapping_sub(way) & 7);
                parts[2].push(wide.wrapping_sub(size) & 15);
                parts[3].push(match grey & 128 {
                    0 => (grey >> 8) as u8,
                    // The pond says it.
                    _ => (ABOVE + 1) as u8,
                });
                (way, size) = (to, wide);
                match survey.next(place, way) {
                    Some(next) => place = next,
                    None => break,
                }
            }
        }
        let mut out = format!("{NOTE} {seed} {base} {} {}\n", grid.width, grid.height).into_bytes();
        for part in parts {
            let mut packer = ZlibEncoder::new(out, Compression::best());
            packer.write_all(&part).expect("writing to memory");
            out = packer.finish().expect("writing to memory");
        }
        out
    }

    /// True when a cell is in a stream or a pond.
    pub fn wet(&self, cell: WorldCell, least: i32, maps: &WorldMaps) -> bool {
        let mut wet = false;
        self.near(cell, least, maps, |at, _| wet |= at.off <= 0);
        wet
    }

    /// True when a cell is in a stream shallow enough to wade, and in nothing
    /// deeper.
    pub(crate) fn shallow(&self, cell: WorldCell, maps: &WorldMaps) -> bool {
        let (mut shallow, mut deep) = (false, false);
        self.near(cell, 0, maps, |at, waded| {
            if at.off <= 0 {
                *(if waded { &mut shallow } else { &mut deep }) = true;
            }
        });
        shallow && !deep
    }

    /// Takes in the streams and ponds near a cell.
    pub(crate) fn bank(&self, cell: WorldCell, least: i32, maps: &WorldMaps, banks: &mut Banks) {
        self.near(cell, least, maps, |at, _| banks.add(at));
    }

    /// Calls `with` for each piece of a stream and each pond within a bank's
    /// reach, and whether it is shallow.
    fn near(
        &self,
        cell: WorldCell,
        least: i32,
        maps: &WorldMaps,
        mut with: impl FnMut(Near, bool),
    ) {
        let Some(laid) = &self.0 else { return };
        let lod = level_of(least);
        let side = CHUNK_SIZE << lod;
        let at = (lod, cell.x.div_euclid(side), cell.y.div_euclid(side));
        let tile = remember(&laid.kept.tiles, at, || Arc::new(laid.tile(at, maps)));
        if tile.pieces.is_empty() && tile.ponds.is_empty()
            || tile.towns.iter().any(|&town| holds(town, cell))
        {
            return;
        }
        let bank = i64::from(BANK) * SUB;
        let mut noise = None;
        let mut wander = || *noise.get_or_insert_with(|| crate::chunk::shore_noise(cell));
        let widened = least.min(WIDEN);
        let least = i64::from(widened) * SUB;
        for Piece { a, b, shallow } in &tile.pieces {
            // Most pieces of a tile are nowhere near.
            let reach = (a.width.max(b.width) / 2).max(widened) + BANK + 4;
            let past = |c: i32, a: i32, b: i32| c < a.min(b) - reach || c > a.max(b) + reach;
            if past(cell.x, a.cell.x, b.cell.x) || past(cell.y, a.cell.y, b.cell.y) {
                continue;
            }
            let (off, along, whole) = off_line(cell, a.cell, b.cell);
            let mix = |a: i64, b: i64| a + ((b - a) * along).div_euclid(whole);
            let wide = mix(i64::from(a.width) * SUB, i64::from(b.width) * SUB);
            let half = (wide / 2).max(least);
            if off > half + bank + 2 * SUB {
                continue;
            }
            // As a river drawn by hand strays, but never so far that a narrow
            // stream breaks up.
            let stray = half.min(8 * SUB) / 4;
            let off = off - half - wander() * stray / crate::chunk::SHORE_NOISE;
            if off <= bank {
                let level = mix(i64::from(a.level) * SUB, i64::from(b.level) * SUB);
                with(Near { level, off }, *shallow);
            }
        }
        for pond in &tile.ponds {
            if !pond.reaches(cell, cell, BANK + 2) {
                continue;
            }
            let edge = edges(&pond.shore)
                .map(|(a, b)| off_line(cell, a, b).0)
                .min()
                .unwrap_or(i64::MAX);
            let off = match inside(&pond.shore, cell) {
                true => -edge,
                false => edge,
            };
            let off = off - wander() * SUB / crate::chunk::SHORE_NOISE;
            if off <= bank {
                let level = i64::from(pond.level) * SUB;
                with(Near { level, off }, false);
            }
        }
    }

    /// The rivers at least `least` cells wide, each piece from one of the
    /// height map's pixels to the next, for drawing them on a map.
    pub fn rivers(&self, least: i32, maps: &WorldMaps) -> Vec<Vec<WorldCell>> {
        let Some(laid) = &self.0 else {
            return Vec::new();
        };
        let survey = &laid.survey;
        let wide = |x: i32, y: i32| {
            (survey.node(x, y)).filter(|node| WIDTHS[usize::from(node.size)] >= least)
        };
        let middle = |x: i32, y: i32| {
            let half = survey.grid.cells_per_pixel() / 2;
            (survey.grid.pixel_origin(x as u32, y as u32)).offset(half, half)
        };
        // The pixels with one, by row and column.
        let mut places: Vec<(i32, i32)> = Vec::new();
        for (n, block) in survey.blocks.iter().enumerate() {
            let across = survey.grid.width.div_ceil(BLOCK) as usize;
            let corner = (n % across * BLOCK as usize, n / across * BLOCK as usize);
            for &(place, grey) in block {
                if WIDTHS[usize::from(grey >> 3 & 15)] >= least.max(1) {
                    let (x, y) = (u32::from(place) % BLOCK, u32::from(place) / BLOCK);
                    places.push((corner.0 as i32 + x as i32, corner.1 as i32 + y as i32));
                }
            }
        }
        let mut rivers = Vec::new();
        let mut drawn: BTreeSet<(i32, i32)> = BTreeSet::new();
        for (x, y) in places {
            let runs_here = |&(dx, dy): &(i32, i32)| {
                wide(x + dx, y + dy).is_some_and(|n| WAYS[usize::from(n.way)] == (-dx, -dy))
            };
            // From each source down to water already drawn.
            if WAYS.iter().any(runs_here) {
                continue;
            }
            let mut line = Vec::new();
            let (mut x, mut y) = (x, y);
            while let Some(node) = wide(x, y) {
                line.push(middle(x, y));
                if !drawn.insert((x, y)) {
                    break;
                }
                let (dx, dy) = WAYS[usize::from(node.way)];
                (x, y) = (x + dx, y + dy);
            }
            rivers.push(line);
        }
        // A river that ends in a hand-drawn one is as good as at its middle.
        rivers.retain(|line| line.len() >= 2 && !maps.water.wet(line[0], 0));
        rivers
    }
}

impl Laid {
    /// The water near a tile.
    fn tile(&self, (lod, x, y): (u32, i32, i32), maps: &WorldMaps) -> Tile {
        let grid = self.survey.grid;
        let side = CHUNK_SIZE << lod;
        let lo = WorldCell::new(x * side, y * side);
        let hi = lo.offset(side - 1, side - 1);
        // The pixels a stream that comes near may run from.
        let per = grid.cells_per_pixel();
        let widest = WIDTHS[WIDTHS.len() - 1] / 2 + BANK + WIDEN;
        let pixel = |c: i32, offset: u32| c.div_euclid(per) - offset as i32;
        let around = |a: i32, b: i32, offset: u32, by: i32| {
            pixel(a - by, offset)..=pixel(b + by, offset)
        };
        let mut tile = Tile::default();
        let reach = widest + 3 * per;
        for py in around(lo.y, hi.y, grid.offset.1, reach) {
            for px in around(lo.x, hi.x, grid.offset.0, reach) {
                let Some(node) = self.survey.node(px, py) else {
                    continue;
                };
                let width = WIDTHS[usize::from(node.size)];
                if width == 0 || width * 2 < 1 << lod {
                    continue;
                }
                // It ends half way through the next pixel but one at most, and
                // strays no further than half a pixel.
                let square = grid.pixel_origin(px as u32, py as u32);
                let by = 2 * per + widest;
                if square.x - by > hi.x
                    || square.x + per + by < lo.x
                    || square.y - by > hi.y
                    || square.y + per + by < lo.y
                {
                    continue;
                }
                let course = match lod < STRAIGHT {
                    true => remember(&self.kept.courses, (px, py), || {
                        self.smooth((px, py), node, maps).into()
                    }),
                    false => self.course((px, py), node, false, maps).into(),
                };
                let count = course.len().saturating_sub(1);
                let ford = width <= FORDED
                    && derive(0, DOMAIN_GROUND, &[TAG_FORD, px as u64, py as u64])
                        .is_multiple_of(2);
                for (n, pair) in course.windows(2).enumerate() {
                    let by = (pair[0].width.max(pair[1].width) / 2).max(far_width(lod)) + BANK + 4;
                    let meets = |a: i32, b: i32, lo: i32, hi: i32| {
                        a.max(b) + by >= lo && a.min(b) - by <= hi
                    };
                    let (a, b) = (pair[0], pair[1]);
                    if meets(a.cell.x, b.cell.x, lo.x, hi.x)
                        && meets(a.cell.y, b.cell.y, lo.y, hi.y)
                    {
                        let shallow = a.width.max(b.width) <= WADED
                            || ford && (count / 3..count / 3 + 8).contains(&n);
                        tile.pieces.push(Piece { a, b, shallow });
                    }
                }
            }
        }
        if side <= 4 * REACHES[REACHES.len() - 1] {
            self.ponds_near(&mut tile, (lo, hi), side / CHUNK_SIZE, maps);
        }
        let near = |&(a, b): &(WorldCell, WorldCell)| {
            a.x <= hi.x && b.x >= lo.x && a.y <= hi.y && b.y >= lo.y
        };
        tile.towns = self.clear.towns.iter().copied().filter(near).collect();
        tile
    }

    /// The ponds that reach a tile, leaving out the smaller ones from far
    /// off: `grain` is the cells between two samples.
    fn ponds_near(
        &self,
        tile: &mut Tile,
        (lo, hi): (WorldCell, WorldCell),
        grain: i32,
        maps: &WorldMaps,
    ) {
        let grid = self.survey.grid;
        let block = grid.cells_per_pixel() * BLOCK as i32;
        let far = REACHES[REACHES.len() - 1] + BANK;
        let blocks = |lo: i32, hi: i32, offset: u32, size: u32| {
            let shift = offset as i32 * grid.cells_per_pixel();
            let first = (lo - far - shift).div_euclid(block).max(0);
            let last = (hi + far - shift).div_euclid(block);
            first..=last.min(size.div_ceil(BLOCK) as i32 - 1)
        };
        for by in blocks(lo.y, hi.y, grid.offset.1, grid.height) {
            for bx in blocks(lo.x, hi.x, grid.offset.0, grid.width) {
                for &(place, grey) in &self.survey.blocks[self.survey.block(bx as u32, by as u32)] {
                    let Some(Lies::Pond { deep, reach }) = Node::from_grey(grey).map(|n| n.lies)
                    else {
                        continue;
                    };
                    let reach = REACHES[usize::from(reach)];
                    if reach <= 8 * grain {
                        continue;
                    }
                    let place = u32::from(place);
                    let (px, py) = (
                        bx as u32 * BLOCK + place % BLOCK,
                        by as u32 * BLOCK + place / BLOCK,
                    );
                    let corner = grid.pixel_origin(px, py);
                    let by = reach + grid.cells_per_pixel() + BANK;
                    let square = (corner.offset(-by, -by), corner.offset(by, by));
                    if square.0.x > hi.x
                        || square.1.x < lo.x
                        || square.0.y > hi.y
                        || square.1.y < lo.y
                    {
                        continue;
                    }
                    tile.ponds
                        .extend(self.pond((px, py), deep, reach, maps).filter(|pond| {
                            pond.reaches(lo, hi, BANK + 2)
                        }));
                }
            }
        }
    }

    fn pond(
        &self,
        (px, py): (u32, u32),
        deep: i32,
        reach: i32,
        maps: &WorldMaps,
    ) -> Option<Arc<Pond>> {
        remember(&self.kept.ponds, (px, py), || {
            let seed = self.survey.seed;
            let (from, low) = low_point(seed, maps, &self.clear, (px as i32, py as i32));
            let level = low + deep;
            (!maps.water.wet(from, 0))
                .then(|| pond_shore(seed, maps, from, level, reach))
                .flatten()
                .map(|shore| Arc::new(Pond::new(level, shore)))
        })
    }

    /// The course of the stream through a pixel, rounded: from half way to the
    /// next pixel, through that one, and half way on from there. So whatever
    /// runs into a pixel leaves it by the same curve, and two streams that
    /// meet run together. One with nothing upstream begins at its source.
    fn smooth(&self, (x, y): (i32, i32), node: Node, maps: &WorldMaps) -> Vec<Bend> {
        let on = |(x, y): (i32, i32), way: u8| {
            let (dx, dy) = WAYS[usize::from(way)];
            (x + dx, y + dy)
        };
        let fed = (0..8).any(|way| {
            let from = on((x, y), way);
            let above = self.survey.node(from.0, from.1);
            above.is_some_and(|n| n.size > 0 && on(from, n.way) == (x, y))
        });
        let mut line = self.course((x, y), node, true, maps);
        // Halves meet in the middle of a piece, so that they meet straight.
        let middle = |a: Bend, b: Bend| mix(a, b, 1, 2);
        let half = BENDS / 2;
        let whole = line.len() == BENDS + 1;
        if fed {
            if line.len() < half + 2 {
                return Vec::new();
            }
            let start = middle(line[half], line[half + 1]);
            line.splice(..=half, [start]);
        }
        let next = on((x, y), node.way);
        if let Some(after) = self.survey.node(next.0, next.1).filter(|n| whole && n.size > 0) {
            let on = self.course(next, after, true, maps);
            line.extend(on.iter().take(half + 1).skip(1));
            if let (Some(&a), Some(&b)) = (on.get(half), on.get(half + 1)) {
                line.push(middle(a, b));
            }
        }
        // Cutting the corners off twice (Chaikin) leaves a curve.
        for _ in 0..2 {
            let (Some(&first), Some(&last)) = (line.first(), line.last()) else {
                break;
            };
            let cut = line.windows(2).flat_map(|pair| {
                [mix(pair[0], pair[1], 1, 4), mix(pair[0], pair[1], 3, 4)]
            });
            line = std::iter::once(first).chain(cut).chain([last]).collect();
        }
        line
    }

    /// The course of the stream from one pixel to the next: straight, or with
    /// its bends. It ends early where it meets water drawn by hand.
    fn course(&self, (x, y): (i32, i32), node: Node, bends: bool, maps: &WorldMaps) -> Vec<Bend> {
        let survey = &self.survey;
        let place = |x: i32, y: i32| low_point(survey.seed, maps, &self.clear, (x, y));
        let level = |node: Node, low: i32| match node.lies {
            Lies::Below(cut) => low - cut,
            Lies::Pond { deep, .. } => low + deep,
        };
        let (from, low) = place(x, y);
        let width = WIDTHS[usize::from(node.size)];
        let start = Bend {
            cell: from,
            level: level(node, low),
            width,
        };
        if maps.water.wet(from, 0) {
            return Vec::new();
        }
        let (dx, dy) = WAYS[usize::from(node.way)];
        let (x, y) = (x + dx, y + dy);
        let grid = survey.grid;
        if x < 0 || y < 0 || x >= grid.width as i32 || y >= grid.height as i32 {
            return Vec::new();
        }
        let end = match survey.node(x, y) {
            Some(next) => {
                let (cell, low) = place(x, y);
                Bend {
                    cell,
                    level: level(next, low).min(start.level),
                    width: WIDTHS[usize::from(next.size)].max(width),
                }
            }
            // The sea, or a river or lake drawn by hand.
            None => {
                let half = grid.cells_per_pixel() / 2;
                let middle = grid.pixel_origin(x as u32, y as u32).offset(half, half);
                let (cell, level) = match maps.water.nearest(from, 4 * half) {
                    Some(mouth) => mouth,
                    None => {
                        let ground = natural_ground(survey.seed, middle, maps);
                        (middle, (ground.div_euclid(SUB) as i32 - 1).max(0))
                    }
                };
                Bend {
                    cell,
                    level: level.min(start.level),
                    width,
                }
            }
        };
        if !bends {
            return vec![start, end];
        }
        let mut course = vec![start];
        self.bend(start, end, HALVINGS, maps, &mut course);
        // The water falls with the ground, and never below where it is going.
        for n in 1..course.len() - 1 {
            let ground = natural_ground(survey.seed, course[n].cell, maps).div_euclid(SUB) as i32;
            let above = course[n - 1].level;
            course[n].level = (ground - 1).clamp(end.level, above);
        }
        if let Some(met) = course.iter().position(|bend| maps.water.wet(bend.cell, 0)) {
            course.truncate(met + 1);
        }
        course
    }

    /// Puts the bends between `a` and `b` after `course`, and `b` last.
    fn bend(&self, a: Bend, b: Bend, halvings: u32, maps: &WorldMaps, course: &mut Vec<Bend>) {
        let (dx, dy) = (b.cell.x - a.cell.x, b.cell.y - a.cell.y);
        if halvings == 0 {
            course.push(b);
            return;
        }
        let level = (a.level + b.level) / 2;
        let wants = i64::from(level) * SUB + SUB;
        let middle = a.cell.offset(dx / 2, dy / 2);
        let cell = [0, -1, 1, -2, 2]
            .into_iter()
            .map(|n: i32| {
                let cell = middle.offset(-dy * n / 8, dx * n / 8);
                let ground = natural_ground(self.survey.seed, cell, maps);
                // Ground below the water would need a dam, and ground above
                // it a cutting.
                let mut cost = match ground - wants {
                    below if below < 0 => -2 * below,
                    above => above,
                };
                cost += self.clear.crossings(a.cell, cell) * 60 * SUB;
                cost += self.clear.crossings(cell, b.cell) * 60 * SUB;
                if self.clear.by_road(cell) {
                    cost += 20 * SUB;
                }
                if self.clear.in_town(cell) {
                    cost += 400 * SUB;
                }
                (cost, cell)
            })
            .min_by_key(|&(cost, _)| cost)
            .map(|(_, cell)| cell)
            .expect("five were tried");
        let half = Bend {
            cell,
            level,
            width: (a.width + b.width) / 2,
        };
        self.bend(a, half, halvings - 1, maps, course);
        self.bend(half, b, halvings - 1, maps, course);
    }
}

impl Pond {
    fn new(level: i32, shore: Vec<(i32, i32)>) -> Pond {
        let xs = || shore.iter().map(|c| c.0);
        let ys = || shore.iter().map(|c| c.1);
        let corner = |x: Option<i32>, y: Option<i32>| {
            WorldCell::new(x.unwrap_or_default(), y.unwrap_or_default())
        };
        Pond {
            level,
            lo: corner(xs().min(), ys().min()),
            hi: corner(xs().max(), ys().max()),
            shore,
        }
    }

    /// Whether it comes within `by` of the cells from `lo` to `hi`.
    fn reaches(&self, lo: WorldCell, hi: WorldCell, by: i32) -> bool {
        self.lo.x - by <= hi.x
            && self.hi.x + by >= lo.x
            && self.lo.y - by <= hi.y
            && self.hi.y + by >= lo.y
    }
}
