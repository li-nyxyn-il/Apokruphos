//! The survey of the world's water: which way the rain runs off every pixel
//! of the height map, and where it gathers into streams, rivers, ponds and
//! lakes. `varif survey-water` runs it and writes `streams.bin`, which the
//! game reads ([`crate::streams`]).
//!
//! 1. **The ground.** Each pixel's height is the painted one with the
//!    mountain relief on it, roughened a little: real slopes are never even,
//!    and on an even one all streams would run side by side and never meet.
//! 2. **Hollows** ([`hollows`]). Every pixel with none lower round it is the
//!    bottom of a hollow. A hollow too deep for a stream to cut its way out
//!    ([`DEEPEST_CUT`]) keeps its water, in a lake at its bottom.
//! 3. **The ways** ([`ways`]). From the sea and those lakes, the ground is
//!    climbed lowest pixel first. Each pixel's water runs to the lowest of its
//!    neighbours that were climbed before it, so it always reaches water.
//! 4. **The streams.** Each pixel's rain runs on down the ways. Where enough
//!    has gathered there is a stream, wider the more there is.
//! 5. **Ponds and lakes** ([`Survey::ponds`]) fill hollows along the streams,
//!    and here and there one off them.
//! 6. **The heights.** A stream lies a step or more below the ground, and
//!    never higher than upstream.
//!
//! The rivers drawn on Casimir's strategic map are a hint: the ground is taken
//! to be lower along them ([`DRAWN`]), so that the big rivers run there
//! wherever the height map lets them.

use std::sync::Mutex;

use crate::chunk::{natural_coarse, natural_ground};
use crate::data::WorldFile;
use crate::knowledge::MapCell;
use crate::edits::height_base;
use crate::maps::{WorldMaps, HEIGHT_PNG, LANDFORMS};
use crate::rng::{derive, DOMAIN_GROUND};
use crate::space::WorldCell;
use crate::streams::{
    low_point, pond_shore, KeepClear, Lies, Node, Streams, REACHES, WAYS, WIDTHS,
};
use crate::water::{edges, inside, SUB};

/// Heights are counted in quarters of a step here, and 0 is water.
const QUARTERS: i64 = 4;
/// How deep a hollow a stream may cut its way out of, in steps. ASSUMPTION.
const DEEPEST_CUT: i64 = 40;
/// How much lower the ground is taken to be along a river drawn on the
/// strategic map, in steps. ASSUMPTION.
const DRAWN: i64 = 40;
/// How much higher it is taken to be under a town.
const TOWN: i64 = 120;
/// The rain of this many green pixels makes a stream: 2.8 square km, so that
/// a walker in green country meets one every couple of km. ASSUMPTION.
const SOURCE: u32 = 20;
/// The rain a lake over 2 km wide needs. ASSUMPTION: 280 square km.
const LARGE: u32 = 2000 * PIXEL;
/// Rain is counted in hundredths of a green pixel's.
const PIXEL: u32 = 100;
/// The macro relief on lattices finer than this many cells is lost between
/// two pixels.
const COARSE: i64 = 512;

const TAG_ROUGH: u64 = 30;
const TAG_POND: u64 = 34;

/// What the survey found, for whoever ran it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Pixels with a stream, and those with a river over 30 m wide.
    pub streams: usize,
    pub rivers: usize,
    /// Ponds and lakes, those that no stream leaves, and hollows that should
    /// have kept their water and could not.
    pub ponds: usize,
    pub closed: usize,
    pub leaks: usize,
}

/// What the streams of a maps folder are worked out from, as a `sha256:`: its
/// height map, and its landforms if it has any. `check-data` compares it with
/// [`Streams::base`].
pub fn survey_base(dir: &std::path::Path) -> std::io::Result<String> {
    let mut bytes = std::fs::read(dir.join(HEIGHT_PNG))?;
    let landforms = dir.join(LANDFORMS);
    if landforms.exists() {
        bytes.extend(std::fs::read(landforms)?);
    }
    Ok(height_base(&bytes))
}

/// Surveys the water of a world, and gives the bytes of its `streams.bin`.
/// `base` is [`survey_base`], and `drawn` says where the
/// strategic map shows a river.
pub fn survey_water(
    file: &WorldFile,
    maps: WorldMaps,
    base: &str,
    drawn: impl Fn(MapCell) -> bool + Sync,
) -> (Vec<u8>, Found) {
    let maps = WorldMaps {
        streams: Streams::default(),
        ..maps
    }
    .with_water(&file.water);
    let survey = Survey {
        wide: maps.height.grid.width as usize,
        tall: maps.height.grid.height as usize,
        seed: file.start.seed,
        clear: KeepClear::of(file),
        maps,
    };
    let (nodes, found) = survey.run(&drawn);
    let bytes = Streams::to_bytes(survey.maps.height.grid, survey.seed, base, &nodes);
    (bytes, found)
}

struct Survey {
    wide: usize,
    tall: usize,
    seed: u64,
    maps: WorldMaps,
    clear: KeepClear,
}

/// A pond, or a lake, as the survey keeps it.
struct Pond {
    /// The pixel its deepest point is in.
    at: u32,
    level: i32,
    deep: i32,
    reach: u8,
    shore: Vec<(i32, i32)>,
}

/// Fills a table row by row on every core.
fn by_rows<T: Send + Clone + Default>(
    wide: usize,
    tall: usize,
    value: impl Fn(usize, usize) -> T + Sync,
) -> Vec<T> {
    let mut table = vec![T::default(); wide * tall];
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    // Small enough that no core is left with the slowest part at the end.
    let rows = tall.div_ceil(64 * cores);
    {
        let parts = Mutex::new(table.chunks_mut(wide * rows).enumerate());
        std::thread::scope(|scope| {
            for _ in 0..cores {
                scope.spawn(|| loop {
                    let next = parts.lock().expect("no lock is poisoned").next();
                    let Some((n, part)) = next else { break };
                    for (i, slot) in part.iter_mut().enumerate() {
                        *slot = value(i % wide, i / wide + n * rows);
                    }
                });
            }
        });
    }
    table
}

/// Works out a value for each of a list on every core, in the list's order.
fn by_items<A: Sync, T: Send + Clone + Default>(
    items: &[A],
    value: impl Fn(&A) -> T + Sync,
) -> Vec<T> {
    match items.is_empty() {
        true => Vec::new(),
        false => by_rows(1, items.len(), |_, n| value(&items[n])),
    }
}

/// The neighbours of a pixel, each with its place in [`WAYS`].
fn around(at: usize, wide: usize, tall: usize) -> impl Iterator<Item = (usize, usize)> {
    let (x, y) = ((at % wide) as i32, (at / wide) as i32);
    WAYS.iter().enumerate().filter_map(move |(way, &(dx, dy))| {
        let (x, y) = (x + dx, y + dy);
        (x >= 0 && y >= 0 && x < wide as i32 && y < tall as i32)
            .then(|| (way, y as usize * wide + x as usize))
    })
}

/// No way: the bottom of a lake no stream leaves.
const STAYS: u8 = 8;

/// Finds the hollows of the ground `high`, where 0 is water. Gives the bottom
/// of each that is over `least` deep, with how deep it is before it would
/// spill into a lower one.
fn hollows(high: &[u16], wide: usize, tall: usize, least: u16) -> Vec<(u32, u16)> {
    // The land pixels in order of their height.
    let mut starts = vec![0u32; usize::from(u16::MAX) + 2];
    for &h in high {
        starts[usize::from(h) + 1] += 1;
    }
    for h in 1..starts.len() {
        starts[h] += starts[h - 1];
    }
    let mut order = vec![0u32; high.len()];
    for (at, &h) in high.iter().enumerate() {
        let slot = &mut starts[usize::from(h)];
        order[*slot as usize] = at as u32;
        *slot += 1;
    }
    // Hollows that have met are one, known by its lowest pixel; the sea and
    // the edge of the map are the lowest of all.
    let sea = high.len() as u32;
    let new = u32::MAX;
    let mut whose = vec![new; high.len() + 1];
    whose[high.len()] = sea;
    fn find(whose: &mut [u32], mut at: u32) -> u32 {
        while whose[at as usize] != at {
            whose[at as usize] = whose[whose[at as usize] as usize];
            at = whose[at as usize];
        }
        at
    }
    let bottom = |at: u32| high.get(at as usize).copied().unwrap_or(0);
    let mut found = Vec::new();
    for at in order {
        let h = high[at as usize];
        let (x, y) = (at as usize % wide, at as usize / wide);
        if h == 0 || x == 0 || y == 0 || x + 1 == wide || y + 1 == tall {
            whose[at as usize] = sea;
            continue;
        }
        whose[at as usize] = at;
        let mut mine = at;
        for (_, next) in around(at as usize, wide, tall) {
            if whose[next] == new {
                continue;
            }
            let other = find(&mut whose, next as u32);
            if other == mine {
                continue;
            }
            // The deeper one goes on; ties go to the first.
            let key = |at: u32| (bottom(at), at != sea, at);
            let (keeps, ends) = match key(other) < key(mine) {
                true => (other, mine),
                false => (mine, other),
            };
            let deep = h - bottom(ends);
            if ends != at && deep >= least {
                found.push((ends, deep));
            }
            whose[ends as usize] = keeps;
            mine = keeps;
        }
    }
    found
}

/// The way each pixel's water runs, from water at `ends` and wherever `high`
/// is 0; and the land pixels, each after the one its water runs to.
fn ways(high: &[u16], wide: usize, tall: usize, ends: &[u32]) -> (Vec<u8>, Vec<u32>) {
    const NEW: u8 = 0;
    const SEEN: u8 = 1;
    const DONE: u8 = 2;
    let mut state = vec![NEW; high.len()];
    let mut way = vec![STAYS; high.len()];
    let mut order = Vec::new();
    // The pixels to climb next, by height, first come first.
    let mut open: Vec<(usize, Vec<u32>)> = vec![(0, Vec::new()); usize::from(u16::MAX) + 1];
    let mut low = open.len();
    for (at, &h) in high.iter().enumerate() {
        if h == 0 {
            state[at] = DONE;
        }
    }
    for &at in ends {
        let h = usize::from(high[at as usize]);
        state[at as usize] = SEEN;
        open[h].1.push(at);
        low = low.min(h);
    }
    for (at, &h) in high.iter().enumerate() {
        let (x, y) = (at % wide, at / wide);
        let edge = x == 0 || y == 0 || x + 1 == wide || y + 1 == tall;
        let shore = || around(at, wide, tall).any(|(_, next)| high[next] == 0);
        if state[at] == NEW && (edge || shore()) {
            state[at] = SEEN;
            open[usize::from(h)].1.push(at as u32);
            low = low.min(usize::from(h));
        }
    }
    let mut keeps = vec![false; high.len()];
    for &at in ends {
        keeps[at as usize] = true;
    }
    while low < open.len() {
        let (next, waiting) = &mut open[low];
        let Some(&at) = waiting.get(*next) else {
            (*next, *waiting) = (0, Vec::new());
            low += 1;
            continue;
        };
        *next += 1;
        let at = at as usize;
        let here = i64::from(high[at]);
        let mut best = i64::MAX;
        for (n, next) in around(at, wide, tall) {
            if state[next] == DONE && !keeps[at] {
                // The steepest way down, or the least steep up. A corner is
                // 10/7 as far.
                let rise = i64::from(high[next]) - here;
                let steep = rise * if n % 2 == 0 || rise > 0 { 10 } else { 7 };
                if steep < best {
                    (best, way[at]) = (steep, n as u8);
                }
            } else if state[next] == NEW {
                state[next] = SEEN;
                let h = usize::from(high[next]);
                open[h].1.push(next as u32);
                low = low.min(h);
            }
        }
        state[at] = DONE;
        order.push(at as u32);
    }
    (way, order)
}

impl Survey {
    fn run(&self, drawn: &(impl Fn(MapCell) -> bool + Sync)) -> (Vec<u16>, Found) {
        let (wide, tall) = (self.wide, self.tall);
        let (bare, high) = self.ground(drawn);
        let hollows = hollows(&bare, wide, tall, (2 * QUARTERS) as u16);
        drop(bare);
        let deepest = (DEEPEST_CUT * QUARTERS) as u16;
        let closed: Vec<u32> = (hollows.iter())
            .filter(|&&(_, deep)| deep > deepest)
            .map(|&(at, _)| at)
            .collect();
        let (way, order) = ways(&high, wide, tall, &closed);
        drop(high);

        // The rain, down the ways.
        let mut rain: Vec<u32> = by_rows(wide, tall, |x, y| self.rain(x, y));
        for &at in order.iter().rev() {
            if let Some(next) = self.next(at, way[at as usize]) {
                rain[next] = rain[next].saturating_add(rain[at as usize]);
            }
        }
        let source = SOURCE * PIXEL;
        let ponds = self.ponds(&hollows, &order, &rain, source);
        // Which pond each pixel's deepest point may be in.
        let mut in_pond: std::collections::BTreeMap<u32, usize> = Default::default();
        for (n, pond) in ponds.iter().enumerate() {
            for at in self.pixels(&pond.shore) {
                in_pond.entry(at).or_insert(n);
            }
        }

        // The heights, from every source down.
        let streams: Vec<u32> = (order.iter().rev().copied())
            .filter(|&at| rain[at as usize] >= source)
            .collect();
        let points = by_items(&streams, |&at| {
            let (cell, low) = self.low(at);
            Some((cell, low))
        });
        let mut level = std::collections::BTreeMap::new();
        let mut nodes = vec![0u16; wide * tall];
        let mut found = Found::default();
        for (&at, point) in streams.iter().zip(&points) {
            let (cell, low) = point.expect("every stream has a point");
            let above = level.remove(&at).unwrap_or(i32::MAX);
            let lake = in_pond
                .get(&at)
                .map(|&n| &ponds[n])
                .filter(|pond| inside(&pond.shore, cell));
            let here = match lake {
                Some(pond) => pond.level,
                None => above.min(low - 1).max(0),
            };
            let size = size_of(rain[at as usize]);
            let mut node = Node {
                way: way[at as usize],
                size,
                lies: Lies::Below(low - here),
            };
            found.streams += 1;
            found.rivers += usize::from(WIDTHS[usize::from(size)] >= 16);
            if node.way == STAYS {
                // The bottom of a hollow: its lake is all there is.
                node = Node::default();
            } else if let Some(next) = self.next(at, node.way) {
                let to: &mut i32 = level.entry(next as u32).or_insert(i32::MAX);
                *to = here.min(*to);
            }
            nodes[at as usize] = node.to_grey();
        }
        for pond in &ponds {
            let at = pond.at as usize;
            let was = Node::from_grey(nodes[at]).unwrap_or_default();
            let lies = Lies::Pond {
                deep: pond.deep,
                reach: pond.reach,
            };
            nodes[at] = Node { lies, ..was }.to_grey();
        }
        found.ponds = ponds.len();
        for &at in closed.iter().filter(|&&at| rain[at as usize] >= source) {
            match nodes[at as usize] {
                0 => found.leaks += 1,
                _ => found.closed += 1,
            }
        }
        (nodes, found)
    }

    fn next(&self, at: u32, way: u8) -> Option<usize> {
        let (dx, dy) = *WAYS.get(usize::from(way))?;
        let (x, y) = (at as i32 % self.wide as i32 + dx, at as i32 / self.wide as i32 + dy);
        let inside = x >= 0 && y >= 0 && x < self.wide as i32 && y < self.tall as i32;
        inside.then(|| y as usize * self.wide + x as usize)
    }

    fn low(&self, at: u32) -> (WorldCell, i32) {
        let at = (at as i32 % self.wide as i32, at as i32 / self.wide as i32);
        low_point(self.seed, &self.maps, &self.clear, at)
    }

    /// How much rain runs off a pixel.
    fn rain(&self, x: usize, y: usize) -> u32 {
        let biome = self.maps.biome.biome(x as u32, y as u32);
        let runoff = biome.and_then(|b| self.maps.table.biomes.get(b)?.runoff);
        runoff.unwrap_or(PIXEL)
    }

    /// The height of every pixel, in [`QUARTERS`], with 0 for the sea and for
    /// water drawn by hand: as it is, and as the water finds its way over it.
    fn ground(&self, drawn: &(impl Fn(MapCell) -> bool + Sync)) -> (Vec<u16>, Vec<u16>) {
        let (wide, tall, maps) = (self.wide, self.tall, &self.maps);
        let grid = maps.height.grid;
        let half = grid.cells_per_pixel() / 2;
        let middle = |x: usize, y: usize| {
            grid.pixel_origin(x as u32, y as u32).offset(half, half)
        };
        let mut bare = by_rows(wide, tall, |x, y| {
            if maps.height.metres(x as u32, y as u32) <= 0 {
                return 0;
            }
            let ground = natural_coarse(self.seed, middle(x, y), maps, COARSE);
            (ground * QUARTERS / SUB).clamp(1, i64::from(u16::MAX)) as u16
        });
        let mut high = by_rows(wide, tall, |x, y| {
            let at = y * wide + x;
            let here = i64::from(bare[at]);
            if here == 0 {
                return 0;
            }
            // As rough as the ground is steep, so that streams stray as much
            // on a mountain as on a plain.
            let side = |by: usize, inside: bool| match inside {
                true => (i64::from(bare[at + by]) - i64::from(bare[at - by])).abs(),
                false => 0,
            };
            let steep = side(1, x > 0 && x + 1 < wide).max(side(wide, y > 0 && y + 1 < tall));
            let rough: i64 = [(1, 3), (3, 3), (9, 2), (27, 2)]
                .into_iter()
                .zip(TAG_ROUGH..)
                .map(|((size, much), tag)| {
                    let fields = [tag, (x / size) as u64, (y / size) as u64];
                    let r = (derive(0, DOMAIN_GROUND, &fields) % 201) as i64 - 100;
                    // On a plain the wide swells send rivers winding.
                    r * much * (steep / 2 + 2 + (size as i64 - 1) / 4)
                })
                .sum();
            let mut high = here + rough / 300;
            let cell = middle(x, y);
            if drawn(cell.map_cell()) {
                high -= DRAWN * QUARTERS;
            }
            let near = |&(lo, hi): &(WorldCell, WorldCell)| {
                cell.x + half >= lo.x
                    && cell.x - half <= hi.x
                    && cell.y + half >= lo.y
                    && cell.y - half <= hi.y
            };
            if self.clear.towns().iter().any(near) {
                high += TOWN * QUARTERS;
            }
            high.clamp(1, i64::from(u16::MAX)) as u16
        });
        // Water drawn by hand is where streams end.
        let data = maps.water.data();
        let mut wet = |cell: WorldCell| {
            if let Some((x, y)) = grid.pixel_of(cell) {
                high[y as usize * wide + x as usize] = 0;
                bare[y as usize * wide + x as usize] = 0;
            }
        };
        let mut along = |a: WorldCell, b: WorldCell| {
            let steps = ((a.x - b.x).abs().max((a.y - b.y).abs()) / half).max(1);
            for n in 0..=steps {
                wet(a.offset((b.x - a.x) * n / steps, (b.y - a.y) * n / steps));
            }
        };
        for river in data.into_iter().flat_map(|data| &data.rivers) {
            for pair in river.course.windows(2) {
                along(pair[0].cell, pair[1].cell);
            }
        }
        for lake in data.into_iter().flat_map(|data| &data.lakes) {
            for (a, b) in edges(&lake.shore) {
                along(a, b);
            }
        }
        for lake in data.into_iter().flat_map(|data| &data.lakes) {
            for at in self.pixels(&lake.shore) {
                let (x, y) = (at as usize % wide, at as usize / wide);
                if inside(&lake.shore, middle(x, y)) {
                    high[at as usize] = 0;
                    bare[at as usize] = 0;
                }
            }
        }
        (bare, high)
    }

    /// The pixels in the rectangle round a shore.
    fn pixels(&self, shore: &[(i32, i32)]) -> Vec<u32> {
        let grid = self.maps.height.grid;
        let per = grid.cells_per_pixel();
        let span = |of: fn(&(i32, i32)) -> i32, offset: u32, size: usize| {
            let pixel = |c: i32| (c.div_euclid(per) - offset as i32).clamp(0, size as i32 - 1);
            let least = shore.iter().map(of).min().unwrap_or(0);
            let most = shore.iter().map(of).max().unwrap_or(-1);
            pixel(least)..=pixel(most)
        };
        let rows = span(|c| c.1, grid.offset.1, self.tall);
        rows.flat_map(|y| {
            span(|c| c.0, grid.offset.0, self.wide).map(move |x| (x, y))
        })
        .map(|(x, y)| y as u32 * self.wide as u32 + x as u32)
        .collect()
    }

    /// The ponds and lakes, none touching another.
    fn ponds(
        &self,
        hollows: &[(u32, u16)],
        order: &[u32],
        rain: &[u32],
        source: u32,
    ) -> Vec<Pond> {
        // Where one may lie, and how deep at most.
        let mut spots: Vec<(u32, i32)> = Vec::new();
        for &(at, deep) in hollows {
            let wet = rain[at as usize];
            let deep = i32::from(deep) / QUARTERS as i32;
            if i64::from(deep) > DEEPEST_CUT {
                // The more runs in, the higher it stands.
                if wet >= source {
                    let most = 4 + (wet / PIXEL).isqrt() as i32 / 2;
                    spots.push((at, most.min(deep).min(40)));
                }
            } else if wet >= source / 4 {
                spots.push((at, deep));
            }
        }
        for &at in order {
            // Dry country has fewer.
            let fields = [TAG_POND, u64::from(at)];
            let one_in = 160 * u64::from(PIXEL);
            let (x, y) = (at as usize % self.wide, at as usize / self.wide);
            if derive(0, DOMAIN_GROUND, &fields) % one_in < u64::from(self.rain(x, y)) {
                spots.push((at, 2));
            }
        }
        let mut ponds: Vec<Pond> = by_items(&spots, |&(at, deep)| self.pond(at, deep, rain[at as usize]))
            .into_iter()
            .flatten()
            .collect();
        // The widest first, and no other where one lies.
        ponds.sort_by_key(|pond| (std::cmp::Reverse(pond.reach), pond.at));
        let mut taken = vec![false; rain.len()];
        ponds.retain(|pond| {
            let pixels = self.pixels(&pond.shore);
            let free = pixels.iter().all(|&at| !taken[at as usize]);
            for at in pixels.into_iter().filter(|_| free) {
                taken[at as usize] = true;
            }
            free
        });
        ponds
    }

    /// Whether the ground stands above `level` in eight places round a cell: a
    /// quick look that spares most of the slopes a flood.
    fn bowl(&self, from: WorldCell, away: i32, level: i32) -> bool {
        WAYS.iter().enumerate().all(|(n, &(dx, dy))| {
            let away = if n % 2 == 0 { away } else { away * 7 / 10 };
            let cell = from.offset(dx * away, dy * away);
            natural_ground(self.seed, cell, &self.maps) > i64::from(level) * SUB
        })
    }

    /// The pond at the lowest point of a pixel, as deep as it can stand
    /// without spilling, up to `deep`.
    fn pond(&self, at: u32, deep: i32, wet: u32) -> Option<Pond> {
        let (from, low) = self.low(at);
        if self.clear.towns().iter().any(|&(lo, hi)| {
            let by = REACHES[0];
            from.x + by >= lo.x && from.x - by <= hi.x && from.y + by >= lo.y && from.y - by <= hi.y
        }) {
            return None;
        }
        let small = i64::from(deep) <= DEEPEST_CUT;
        let large = wet >= LARGE;
        let mut deep = deep.min(63);
        while deep >= 1 {
            for (reach, &cells) in REACHES.iter().enumerate() {
                // Only a great deal of rain fills a lake over 2 km wide.
                if small && reach > 1 || reach > 2 && !large {
                    break;
                }
                let level = low + deep;
                if small && !self.bowl(from, cells * 3 / 4, level) {
                    continue;
                }
                if let Some(shore) = pond_shore(self.seed, &self.maps, from, level, cells) {
                    return Some(Pond {
                        at,
                        level,
                        deep,
                        reach: reach as u8,
                        shore,
                    });
                }
            }
            deep = deep * 2 / 3;
        }
        None
    }
}

impl Clone for Pond {
    fn clone(&self) -> Pond {
        Pond {
            shore: self.shore.clone(),
            ..*self
        }
    }
}

/// How wide a stream so much rain makes, as a place in [`WIDTHS`]: the width
/// grows with the root of the land it drains.
fn size_of(rain: u32) -> u8 {
    let pixels = u64::from(rain / PIXEL);
    let wide = |size: usize| match size {
        1 => u64::from(SOURCE),
        _ => (u64::from(SOURCE) * (WIDTHS[size] as u64).pow(2)).max(1),
    };
    (1..WIDTHS.len())
        .rev()
        .find(|&size| pixels >= wide(size))
        .unwrap_or(1) as u8
}
