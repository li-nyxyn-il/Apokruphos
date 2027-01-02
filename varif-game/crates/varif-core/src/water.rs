//! Rivers and lakes: water drawn by hand over the world, in
//! `data/world/water.ron`, for the world editor's Rivers and Lakes tools.
//!
//! A river is a line of points, each with the height its water stands at and
//! its width; a lake is an outline and one height. Neither changes the maps
//! or the terrain edits. Both are laid over the ground as it is made
//! ([`crate::chunk::ground_height`]): the water stands level, and the ground
//! beside it is let down to the water where it is higher and built up where
//! it is lower, no steeper than a person can walk. So the water always lies
//! in a bed, whatever the ground was, and moving it leaves no scar.
//!
//! A river's heights are worked out once, when it is drawn ([`lay_river`]),
//! and saved with it. They never rise on the way down.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::chunk::{ground_height_coarse, is_water, shore_noise, SHORE_NOISE, SUB_STEPS};
use crate::maps::WorldMaps;
use crate::road_path::RoadGround;
use crate::space::{ChunkCoord, WorldCell, CHUNK_SIZE};

/// The rivers and lakes of a world file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaterData {
    #[serde(default)]
    pub rivers: Vec<RiverData>,
    #[serde(default)]
    pub lakes: Vec<LakeData>,
}

impl WaterData {
    pub fn is_empty(&self) -> bool {
        self.rivers.is_empty() && self.lakes.is_empty()
    }
}

/// One river, from its source to its mouth.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiverData {
    pub key: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// The nodes planted in the world editor, source and mouth included:
    /// the cell (x, y), and how wide the river is there, in cells.
    pub nodes: Vec<(i32, i32, i32)>,
    /// The river itself, through its nodes.
    #[serde(with = "course_text")]
    pub course: Vec<RiverPoint>,
}

/// One point of a river's course.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RiverPoint {
    pub cell: WorldCell,
    /// The height of the water, in steps above the sea.
    pub level: i16,
    /// The width of the water, in cells.
    pub width: i32,
}

/// One lake.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LakeData {
    pub key: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// The height of the water, in steps above the sea.
    pub level: i16,
    /// The corners of its shore, in world cells, in order round it.
    pub shore: Vec<(i32, i32)>,
}

impl LakeData {
    /// True when a cell is within its shore.
    pub fn holds(&self, cell: WorldCell) -> bool {
        inside(&self.shore, cell)
    }
}

/// Writes a course as text: its first point, then how far each next one is
/// from the last, as x, y, height and width (`"831150,969620,212,8 3,-9,-1,0"`).
mod course_text {
    use super::RiverPoint;
    use crate::space::WorldCell;
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(course: &[RiverPoint], s: S) -> Result<S::Ok, S::Error> {
        let mut last = [0i32; 4];
        let parts: Vec<String> = course
            .iter()
            .map(|p| {
                let now = [p.cell.x, p.cell.y, i32::from(p.level), p.width];
                let by: Vec<String> = now
                    .iter()
                    .zip(last)
                    .map(|(now, last)| (now - last).to_string())
                    .collect();
                last = now;
                by.join(",")
            })
            .collect();
        s.serialize_str(&parts.join(" "))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<RiverPoint>, D::Error> {
        let text = String::deserialize(d)?;
        let mut last = [0i32; 4];
        text.split_whitespace()
            .map(|part| {
                let bad = || D::Error::custom(format!("\"{part}\" is not a point of a river"));
                let by: Vec<i32> = part
                    .split(',')
                    .map(|n| n.parse().map_err(|_| bad()))
                    .collect::<Result<_, _>>()?;
                if by.len() != 4 {
                    return Err(bad());
                }
                for (last, by) in last.iter_mut().zip(by) {
                    *last = last.checked_add(by).ok_or_else(bad)?;
                }
                Ok(RiverPoint {
                    cell: WorldCell::new(last[0], last[1]),
                    level: last[2].try_into().map_err(|_| bad())?,
                    width: last[3],
                })
            })
            .collect()
    }
}

/// The widest a river may be, in cells: 800 m.
pub const MAX_RIVER_WIDTH: i32 = 400;

/// What is wrong with the rivers and lakes, if anything. `holds` says whether
/// a cell is on the map.
pub fn check_water(water: &WaterData, holds: impl Fn(WorldCell) -> bool) -> Result<(), String> {
    let mut keys: Vec<&str> = Vec::new();
    for key in (water.rivers.iter().map(|r| r.key.as_str()))
        .chain(water.lakes.iter().map(|l| l.key.as_str()))
    {
        if key.is_empty() || keys.contains(&key) {
            return Err(format!(
                "\"{key}\": every river and lake needs a key of its own"
            ));
        }
        keys.push(key);
    }
    for river in &water.rivers {
        let course = &river.course;
        let bad = if course.len() < 2 {
            "its course needs at least two points"
        } else if course.iter().any(|p| !holds(p.cell)) {
            "its course leaves the map"
        } else if course.windows(2).any(|p| p[1].level > p[0].level) {
            "its water runs uphill"
        } else if course.iter().any(|p| p.level < 0) {
            "its water is below the sea"
        } else if (course.iter()).any(|p| !(1..=MAX_RIVER_WIDTH).contains(&p.width)) {
            "its width must be 1 to 400 cells"
        } else {
            continue;
        };
        return Err(format!("river \"{}\": {bad}", river.key));
    }
    for lake in &water.lakes {
        let bad = if lake.shore.len() < 3 {
            "its shore needs at least three corners"
        } else if (lake.shore.iter()).any(|&(x, y)| !holds(WorldCell::new(x, y))) {
            "its shore leaves the map"
        } else if lake.level < 0 {
            "its water is below the sea"
        } else {
            continue;
        };
        return Err(format!("lake \"{}\": {bad}", lake.key));
    }
    Ok(())
}

/// Lengths are counted in sixteenths of a cell, and heights in sixteenths of
/// a step.
pub(crate) const SUB: i64 = SUB_STEPS as i64;
/// How far from the water its banks reach, in cells. Past it the ground is as
/// it was, with a cliff where the water lies deep.
pub const BANK: i32 = 48;
/// The most a far view may widen a river to, either side, in cells.
pub(crate) const WIDEN: i32 = 48;
/// The side of the blocks lakes are looked up in, in cells.
const BLOCK: i32 = 256;

/// The rivers and lakes laid out to be looked up by cell. Cheap to copy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Water(Option<Arc<Laid>>);

type Block = (i32, i32);

#[derive(Debug, PartialEq, Eq)]
struct Laid {
    data: WaterData,
    /// The stretches near each chunk: a river, and a point of its course.
    rivers: BTreeMap<Block, Vec<(u32, u32)>>,
    /// The lakes near each block, and what of the shore is near it, if any.
    lakes: BTreeMap<Block, Vec<(u32, Option<Shore>)>>,
}

/// The sides of a lake's outline that matter in one block: a long shore has
/// hundreds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Shore {
    /// Those a bank's reach from it, or nearer.
    near: Vec<(WorldCell, WorldCell)>,
    /// Those that a line to the east from one of its cells may cross.
    east: Vec<(WorldCell, WorldCell)>,
}

/// A river or a lake, by its place in the data.
#[derive(Clone, Copy)]
enum Whose {
    River(u32),
    Lake(u32),
}

/// Water near a cell.
#[derive(Clone, Copy)]
struct Hold {
    whose: Whose,
    at: Near,
}

/// How near a cell is to some water.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Near {
    /// The height of the water, in sixteenths of a step.
    pub level: i64,
    /// How far the water is, in sixteenths of a cell; 0 or less is in it.
    pub off: i64,
}

/// What the water near a cell makes of the ground there.
pub(crate) struct Banks {
    water: Option<i64>,
    floor: i64,
    roof: i64,
    /// How far from the water higher ground is let down to it.
    laid_back: i64,
}

impl Banks {
    pub fn new(laid_back: i32) -> Banks {
        Banks {
            laid_back: i64::from(laid_back) * SUB,
            water: None,
            floor: i64::MIN,
            roof: i64::MAX,
        }
    }

    pub fn add(&mut self, Near { level, off }: Near) {
        if off <= 0 {
            self.water = Some(self.water.map_or(level, |w| w.min(level)));
        } else {
            // The bank stands a step over the water for two cells, to hold it
            // in; past that it may rise or fall a step a cell.
            let bank = level + SUB - (off - 2 * SUB).max(0);
            self.floor = self.floor.max(bank);
            if off <= self.laid_back {
                self.roof = self.roof.min(level + off.max(SUB));
            }
        }
    }

    /// The ground's height, in sixteenths of a step: `natural` where no water
    /// is near.
    pub fn shape(self, natural: i64) -> i64 {
        // The floor last: at a bend of a steep river the bank has water above
        // and below it, and holds in the higher.
        self.water.unwrap_or(natural.min(self.roof).max(self.floor))
    }
}

impl Water {
    pub fn of(data: &WaterData) -> Water {
        if data.is_empty() {
            return Water(None);
        }
        let mut rivers: BTreeMap<Block, Vec<(u32, u32)>> = BTreeMap::new();
        for (r, river) in data.rivers.iter().enumerate() {
            for (s, pair) in river.course.windows(2).enumerate() {
                let half = pair[0].width.max(pair[1].width) / 2 + 1;
                let reach = half.max(WIDEN) + BANK + 4;
                for block in near_blocks(pair[0].cell, pair[1].cell, reach, CHUNK_SIZE) {
                    rivers.entry(block).or_default().push((r as u32, s as u32));
                }
            }
        }
        let mut lakes: BTreeMap<Block, Vec<(u32, Option<Shore>)>> = BTreeMap::new();
        for (l, lake) in data.lakes.iter().enumerate() {
            for (block, shore) in lake_blocks(&lake.shore) {
                lakes.entry(block).or_default().push((l as u32, shore));
            }
        }
        Water(Some(Arc::new(Laid {
            data: data.clone(),
            rivers,
            lakes,
        })))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// What it was laid out from.
    pub fn data(&self) -> Option<&WaterData> {
        self.0.as_ref().map(|laid| &laid.data)
    }

    /// True when a cell is in a river or a lake. `least` widens every river
    /// to at least that many cells either side of its middle, for views too
    /// far off to see it otherwise ([`far_width`]).
    pub fn wet(&self, cell: WorldCell, least: i32) -> bool {
        let mut wet = false;
        self.near(cell, least, |hold| wet |= hold.at.off <= 0);
        wet
    }

    /// True when a cell is in a lake.
    pub(crate) fn still(&self, cell: WorldCell) -> bool {
        let mut still = false;
        self.near(cell, 0, |hold| {
            still |= hold.at.off <= 0 && matches!(hold.whose, Whose::Lake(_));
        });
        still
    }

    /// The nearest point of a river's course or a lake's shore within `reach`
    /// cells of a cell, and the height of the water there, in steps.
    pub(crate) fn nearest(&self, cell: WorldCell, reach: i32) -> Option<(WorldCell, i32)> {
        let data = &self.0.as_ref()?.data;
        let near = |a: WorldCell, b: WorldCell| {
            let outside = |c: i32, a: i32, b: i32| c < a.min(b) - reach || c > a.max(b) + reach;
            (!outside(cell.x, a.x, b.x) && !outside(cell.y, a.y, b.y)).then(|| {
                let (off, along, whole) = off_line(cell, a, b);
                let on = |a: i32, b: i32| a + (i64::from(b - a) * along / whole) as i32;
                (off, WorldCell::new(on(a.x, b.x), on(a.y, b.y)))
            })
        };
        let rivers = (data.rivers.iter()).flat_map(|river| {
            (river.course.windows(2)).filter_map(|pair| {
                let (off, at) = near(pair[0].cell, pair[1].cell)?;
                Some((off, at, i32::from(pair[1].level)))
            })
        });
        let lakes = (data.lakes.iter()).flat_map(|lake| {
            edges(&lake.shore).filter_map(|(a, b)| {
                let (off, at) = near(a, b)?;
                Some((off, at, i32::from(lake.level)))
            })
        });
        rivers
            .chain(lakes)
            .min_by_key(|&(off, at, _)| (off, at.x, at.y))
            .filter(|&(off, ..)| off <= i64::from(reach) * SUB)
            .map(|(_, at, level)| (at, level))
    }

    /// The name of the river or lake a cell is in, for people: its key where
    /// it has none.
    pub fn name_at(&self, cell: WorldCell) -> Option<&str> {
        let mut found = None;
        self.near(cell, 0, |hold| {
            if hold.at.off <= 0 {
                found = Some(hold.whose);
            }
        });
        let data = &self.0.as_ref()?.data;
        let (name, key) = match found? {
            Whose::River(r) => (&data.rivers[r as usize].name, &data.rivers[r as usize].key),
            Whose::Lake(l) => (&data.lakes[l as usize].name, &data.lakes[l as usize].key),
        };
        Some(if name.is_empty() { key } else { name })
    }

    /// Takes in the rivers and lakes near a cell.
    pub(crate) fn bank(&self, cell: WorldCell, least: i32, banks: &mut Banks) {
        self.near(cell, least, |hold| banks.add(hold.at));
    }

    /// Calls `with` for each river stretch and lake within a bank's reach.
    fn near(&self, cell: WorldCell, least: i32, mut with: impl FnMut(Hold)) {
        let Some(laid) = &self.0 else { return };
        let bank = i64::from(BANK) * SUB;
        let block = |size: i32| (cell.x.div_euclid(size), cell.y.div_euclid(size));
        // The shore wanders a little, so that no water has ruled edges.
        let mut noise = None;
        let mut wander = || *noise.get_or_insert_with(|| shore_noise(cell));
        let least = i64::from(least.min(WIDEN)) * SUB;
        for &(r, s) in laid.rivers.get(&block(CHUNK_SIZE)).into_iter().flatten() {
            let course = &laid.data.rivers[r as usize].course;
            let (a, b) = (course[s as usize], course[s as usize + 1]);
            let (off, along, whole) = off_line(cell, a.cell, b.cell);
            let mix = |a: i64, b: i64| a + ((b - a) * along).div_euclid(whole);
            let wide = mix(i64::from(a.width) * SUB, i64::from(b.width) * SUB);
            let half = (wide / 2).max(least);
            if off > half + bank + 2 * SUB {
                continue;
            }
            // By up to a quarter of the way to the shore, and two cells.
            let off = off - half - wander() * half.min(8 * SUB) / (4 * SHORE_NOISE);
            if off <= bank {
                let level = mix(i64::from(a.level), i64::from(b.level)) * SUB;
                let whose = Whose::River(r);
                let at = Near { level, off };
                with(Hold { whose, at });
            }
        }
        for (l, shore) in laid.lakes.get(&block(BLOCK)).into_iter().flatten() {
            let lake = &laid.data.lakes[*l as usize];
            let level = i64::from(lake.level) * SUB;
            let whose = Whose::Lake(*l);
            let Some(shore) = shore else {
                let off = -bank;
                let at = Near { level, off };
                with(Hold { whose, at });
                continue;
            };
            let edge = (shore.near.iter())
                .map(|&(a, b)| off_line(cell, a, b).0)
                .min()
                .unwrap_or(4 * bank);
            let off = match crossed(shore.east.iter().copied(), cell) {
                true => -edge,
                false => edge,
            };
            let off = off - wander() * 2 * SUB / SHORE_NOISE;
            if off <= bank {
                let at = Near { level, off };
                with(Hold { whose, at });
            }
        }
    }
}

/// The blocks a lake or its banks reach, and what of its shore is near each.
fn lake_blocks(outline: &[(i32, i32)]) -> BTreeMap<Block, Option<Shore>> {
    let mut rows: BTreeMap<i32, BTreeMap<i32, Shore>> = BTreeMap::new();
    for (a, b) in edges(outline) {
        for (x, y) in near_blocks(a, b, BANK + 4, BLOCK) {
            let shore = rows.entry(y).or_default().entry(x).or_default();
            shore.near.push((a, b));
        }
    }
    let mut blocks = BTreeMap::new();
    for (y, mut row) in rows {
        let top = y * BLOCK;
        let beside: Vec<(WorldCell, WorldCell)> = edges(outline)
            .filter(|(a, b)| a.y.min(b.y) < top + BLOCK && a.y.max(b.y) >= top)
            .collect();
        for (x, shore) in &mut row {
            let east = beside.iter().filter(|(a, b)| a.x.max(b.x) >= x * BLOCK);
            shore.east = east.copied().collect();
        }
        // The open water between one shore and the next.
        let shores: Vec<i32> = row.keys().copied().collect();
        for pair in shores.windows(2) {
            let between = pair[0] + 1..pair[1];
            let first = WorldCell::new(between.start * BLOCK, top + BLOCK / 2);
            if !between.is_empty() && crossed(beside.iter().copied(), first) {
                blocks.extend(between.map(|x| ((x, y), None)));
            }
        }
        blocks.extend(row.into_iter().map(|(x, shore)| ((x, y), Some(shore))));
    }
    blocks
}

/// The sides of a closed outline.
pub(crate) fn edges(shore: &[(i32, i32)]) -> impl Iterator<Item = (WorldCell, WorldCell)> + '_ {
    let next = shore.iter().cycle().skip(1);
    let cell = |&(x, y): &(i32, i32)| WorldCell::new(x, y);
    shore.iter().zip(next).map(move |(a, b)| (cell(a), cell(b)))
}

/// Whether a cell is inside an outline.
pub(crate) fn inside(shore: &[(i32, i32)], cell: WorldCell) -> bool {
    crossed(edges(shore), cell)
}

/// Whether a line to the east from a cell crosses an odd number of `sides`.
fn crossed(sides: impl Iterator<Item = (WorldCell, WorldCell)>, cell: WorldCell) -> bool {
    let mut inside = false;
    for (a, b) in sides {
        if (a.y > cell.y) == (b.y > cell.y) {
            continue;
        }
        // Whether the side passes to the right of the cell, in whole numbers.
        let (dx, dy) = (i64::from(b.x - a.x), i64::from(b.y - a.y));
        let side = dx * i64::from(cell.y - a.y) - i64::from(cell.x - a.x) * dy;
        inside ^= side != 0 && (side > 0) == (dy > 0);
    }
    inside
}

/// How far a cell is from a line, in sixteenths of a cell; and how far along
/// the line the nearest point is, out of its whole length.
pub(crate) fn off_line(cell: WorldCell, a: WorldCell, b: WorldCell) -> (i64, i64, i64) {
    let (dx, dy) = (i64::from(b.x - a.x), i64::from(b.y - a.y));
    let (px, py) = (i64::from(cell.x - a.x), i64::from(cell.y - a.y));
    let whole = dx * dx + dy * dy;
    if whole == 0 {
        return (((px * px + py * py) * SUB * SUB).isqrt(), 0, 1);
    }
    let along = (px * dx + py * dy).clamp(0, whole);
    let (x, y) = (
        px * SUB - (dx * SUB * along).div_euclid(whole),
        py * SUB - (dy * SUB * along).div_euclid(whole),
    );
    ((x * x + y * y).isqrt(), along, whole)
}

/// The blocks of `size` cells within `reach` cells of a line.
pub(crate) fn near_blocks(
    a: WorldCell,
    b: WorldCell,
    reach: i32,
    size: i32,
) -> impl Iterator<Item = Block> {
    let span =
        |a: i32, b: i32| (a.min(b) - reach).div_euclid(size)..=(a.max(b) + reach).div_euclid(size);
    // From a block's middle to its corner is under three quarters its side.
    let far = i64::from(reach + size * 3 / 4) * SUB;
    let (xs, ys) = (span(a.x, b.x), span(a.y, b.y));
    xs.flat_map(move |x| ys.clone().map(move |y| (x, y)))
        .filter(move |&(x, y)| {
            let middle = WorldCell::new(x * size + size / 2, y * size + size / 2);
            off_line(middle, a, b).0 <= far
        })
}

/// The chunks a change from one set of water to another touches: those near
/// every river and lake that is new, gone or changed.
pub fn water_changed(before: &WaterData, after: &WaterData) -> Vec<ChunkCoord> {
    let only = |these: &WaterData, others: &WaterData| WaterData {
        rivers: (these.rivers.iter())
            .filter(|r| !others.rivers.contains(r))
            .cloned()
            .collect(),
        lakes: (these.lakes.iter())
            .filter(|l| !others.lakes.contains(l))
            .cloned()
            .collect(),
    };
    let mut chunks = BTreeSet::new();
    for changed in [only(before, after), only(after, before)] {
        let Some(laid) = Water::of(&changed).0 else {
            continue;
        };
        chunks.extend(laid.rivers.keys().copied());
        let per = BLOCK / CHUNK_SIZE;
        for &(x, y) in laid.lakes.keys() {
            chunks.extend((0..per * per).map(|n| (x * per + n % per, y * per + n / per)));
        }
    }
    chunks
        .into_iter()
        .map(|(x, y)| ChunkCoord::new(x, y))
        .collect()
}

/// How far apart a river's heights are measured, in cells.
const SOUND: i64 = 8;

/// What a river was like to lay, for its author.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bed {
    /// The river's length, in cells.
    pub cells: u32,
    /// How far its water falls from source to mouth, in steps.
    pub falls: u32,
    /// The deepest it is cut below the ground it crosses, in steps, and
    /// where.
    pub cut: u32,
    pub cut_at: Option<WorldCell>,
}

/// Lays a river along `line`, which goes through its `nodes` (each with its
/// width) from source to mouth. The water stands a step below the lowest
/// ground so far, so that it never runs uphill: where the line climbs, the
/// river is cut into the ground. Where it leaves or meets other water it
/// stands as high as that. The ground must not have this river on it.
pub fn lay_river(
    ground: &RoadGround,
    nodes: &[(i32, i32, i32)],
    line: &[WorldCell],
) -> (Vec<RiverPoint>, Bed) {
    let widths = widths_along(nodes, line);
    let mut bed = Bed::default();
    // Where the river is measured, how wide it is there, and whether its
    // line turns there.
    let mut spots: Vec<(WorldCell, i32, bool)> = Vec::new();
    for (i, pair) in line.windows(2).enumerate() {
        let long = length(pair[0], pair[1]);
        bed.cells += long as u32;
        let steps = (long / SOUND).max(1);
        for n in 0..steps {
            let at = |d: i32| (i64::from(d) * n / steps) as i32;
            let cell = pair[0].offset(at(pair[1].x - pair[0].x), at(pair[1].y - pair[0].y));
            spots.push((cell, widths[i] + at(widths[i + 1] - widths[i]), n == 0));
        }
    }
    if let (Some(&last), Some(&width)) = (line.last(), widths.last()) {
        spots.push((last, width, true));
    }
    let mut low = i16::MAX;
    let soundings: Vec<(RiverPoint, bool)> = spots
        .into_iter()
        .map(|(cell, width, turn)| {
            let height = ground.stamps.height(cell, ground.maps);
            let sunk = i16::from(!is_water(cell, ground.maps));
            low = low.min((height - sunk).max(0));
            let cut = u32::try_from(height - low).unwrap_or(0);
            if cut > bed.cut {
                (bed.cut, bed.cut_at) = (cut, Some(cell));
            }
            let level = low;
            (RiverPoint { cell, level, width }, turn)
        })
        .collect();
    // Only the points that matter: the turns, and where the fall changes.
    let mut course: Vec<RiverPoint> = Vec::new();
    let mut at = 0;
    while at < soundings.len() {
        let here = soundings[at].0;
        course.push(here);
        let mut next = at + 1;
        while next < soundings.len() && !soundings[next].1 {
            let there = soundings[next + 1].0;
            let whole = (next + 1 - at) as i64;
            let fits = (at + 1..=next).all(|i| {
                let fall = i64::from(there.level - here.level) * (i - at) as i64;
                let level = i64::from(here.level) + fall.div_euclid(whole);
                (level - i64::from(soundings[i].0.level)).abs() <= 1
            });
            if !fits {
                break;
            }
            next += 1;
        }
        at = next;
    }
    if let (Some(first), Some(last)) = (course.first(), course.last()) {
        bed.falls = u32::from(first.level.abs_diff(last.level));
    }
    (course, bed)
}

fn length(a: WorldCell, b: WorldCell) -> i64 {
    let (dx, dy) = (i64::from(b.x - a.x), i64::from(b.y - a.y));
    (dx * dx + dy * dy).isqrt()
}

/// The width at each point of a line: a node's own at the node, and between
/// two nodes by how far along it is.
fn widths_along(nodes: &[(i32, i32, i32)], line: &[WorldCell]) -> Vec<i32> {
    let mut long = 0;
    let along: Vec<i64> = std::iter::once(0)
        .chain(line.windows(2).map(|pair| {
            long += length(pair[0], pair[1]).max(1);
            long
        }))
        .collect();
    // How far along the line each node is met, in order.
    let mut met: Vec<(i64, i32)> = Vec::new();
    let mut from = 0;
    for &(x, y, width) in nodes {
        if let Some(i) = (from..line.len()).find(|&i| line[i] == WorldCell::new(x, y)) {
            met.push((along[i], width));
            from = i;
        }
    }
    line.iter()
        .zip(&along)
        .map(|(_, &at)| {
            let next = met.partition_point(|&(there, _)| there < at);
            let before = next.checked_sub(1).map(|i| met[i]);
            let width = match (before, met.get(next)) {
                (Some((a, wa)), Some(&(b, wb))) => {
                    i64::from(wa) + i64::from(wb - wa) * (at - a) / (b - a).max(1)
                }
                (None, Some(&(_, w))) | (Some((_, w)), None) => i64::from(w),
                (None, None) => 1,
            };
            (width as i32).clamp(1, MAX_RIVER_WIDTH)
        })
        .collect()
}

/// The height a lake drawn round `shore` stands at if nobody says otherwise:
/// a step below the lowest ground along its shore, so that it spills nowhere.
pub fn lake_level(ground: &RoadGround, shore: &[(i32, i32)]) -> i16 {
    let mut low = i16::MAX;
    for (a, b) in edges(shore) {
        let steps = (length(a, b) / SOUND).max(1);
        for n in 0..steps {
            let at = |d: i32| (i64::from(d) * n / steps) as i32;
            let cell = a.offset(at(b.x - a.x), at(b.y - a.y));
            low = low.min(ground.stamps.height(cell, ground.maps));
        }
    }
    (low - 1).max(0)
}

/// How many lattice nodes either way a flooded lake is looked for on.
pub(crate) const FLOOD: i32 = 128;

/// The shore of the water that would gather round `from` if it stood at
/// `level` steps: over all the ground no higher that it can spread to. `None`
/// when it would run on past `reach` cells either way, or the ground at
/// `from` stands higher.
pub fn flood(
    ground: &RoadGround,
    from: WorldCell,
    level: i16,
    reach: i32,
) -> Option<Vec<(i32, i32)>> {
    let lod = (reach / FLOOD).max(1).ilog2();
    let top = i32::from(level) * SUB_STEPS;
    flood_where(from, reach, |cell| {
        ground.holds(cell) && ground_height_coarse(ground.seed, ground.maps, cell, lod) <= top
    })
}

/// [`flood`] over the cells `under` says are low enough.
pub(crate) fn flood_where(
    from: WorldCell,
    reach: i32,
    under: impl Fn(WorldCell) -> bool,
) -> Option<Vec<(i32, i32)>> {
    let size = (reach / FLOOD).max(1);
    let side = 2 * FLOOD + 3;
    let index = |x: i32, y: i32| ((y + FLOOD + 1) * side + x + FLOOD + 1) as usize;
    let cell = |x: i32, y: i32| from.offset(x * size, y * size);
    if !under(from) {
        return None;
    }
    let mut wet = vec![false; (side * side) as usize];
    wet[index(0, 0)] = true;
    let mut queue = vec![(0, 0)];
    while let Some((x, y)) = queue.pop() {
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (x, y) = (x + dx, y + dy);
            if wet[index(x, y)] || !under(cell(x, y)) {
                continue;
            }
            if x.abs() >= FLOOD || y.abs() >= FLOOD {
                return None;
            }
            wet[index(x, y)] = true;
            queue.push((x, y));
        }
    }
    let corners = outline(|x, y| wet[index(x, y)])?;
    // A square's corner is half a square off its middle.
    let half = size / 2;
    let line: Vec<(i32, i32)> = corners
        .iter()
        .map(|&(x, y)| {
            let corner = cell(x, y).offset(-half, -half);
            (corner.x, corner.y)
        })
        .collect();
    let shore = simple_ring(&line, i64::from(size));
    (shore.len() >= 3).then_some(shore)
}

/// The outer edge of the wet squares, from corner to corner, keeping the water
/// on the right. Corner (x, y) is the top left one of square (x, y).
fn outline(wet: impl Fn(i32, i32) -> bool) -> Option<Vec<(i32, i32)>> {
    let start = (-FLOOD..=FLOOD)
        .flat_map(|y| (-FLOOD..=FLOOD).map(move |x| (x, y)))
        .find(|&(x, y)| wet(x, y))?;
    let mut corners = vec![start];
    let (mut at, mut way) = (start, (1, 0));
    loop {
        at = (at.0 + way.0, at.1 + way.1);
        if at == start {
            return Some(corners);
        }
        corners.push(at);
        let (left, right) = ((way.1, -way.0), (-way.1, way.0));
        // The square ahead on one side of the way: a corner's four squares
        // lie one back or none along each axis.
        let ahead = |side: (i32, i32)| {
            let square = |d: i32| if d > 0 { 0 } else { -1 };
            wet(at.0 + square(way.0 + side.0), at.1 + square(way.1 + side.1))
        };
        if ahead(left) {
            way = left;
        } else if !ahead(right) {
            way = right;
        }
    }
}

/// A ring with only the corners that matter: none left out is further than
/// `slack` cells from the ring that is left.
fn simple_ring(ring: &[(i32, i32)], slack: i64) -> Vec<(i32, i32)> {
    let at = |i: usize| {
        let (x, y) = ring[i % ring.len()];
        WorldCell::new(x, y)
    };
    let far = (0..ring.len())
        .max_by_key(|&i| length(at(0), at(i)))
        .unwrap_or(0);
    let mut keep = vec![false; ring.len() + 1];
    (keep[0], keep[far]) = (true, true);
    let mut spans = vec![(0, far), (far, ring.len())];
    while let Some((a, b)) = spans.pop() {
        let worst = (a + 1..b)
            .map(|i| (off_line(at(i), at(a), at(b)).0, i))
            .max();
        if let Some((_, i)) = worst.filter(|&(off, _)| off > slack * SUB) {
            keep[i] = true;
            spans.extend([(a, i), (i, b)]);
        }
    }
    (0..ring.len())
        .filter(|&i| keep[i])
        .map(|i| ring[i])
        .collect()
}

/// How many cells either side of its middle a river is drawn at least by a
/// view with a sample every 2^`lod` cells: enough that it never falls between
/// two samples.
pub fn far_width(lod: u32) -> i32 {
    match lod {
        0 => 0,
        _ => ((3 << lod.min(8)) / 4).min(WIDEN),
    }
}

/// True when a view with a sample every 2^`lod` cells should draw water at a
/// cell: the sea, a river or a lake.
pub fn far_water(seed: u64, maps: &WorldMaps, cell: WorldCell, lod: u32) -> bool {
    maps.wet(cell, far_width(lod)) || ground_height_coarse(seed, maps, cell, lod) <= 0
}
