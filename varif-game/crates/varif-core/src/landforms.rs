//! Landforms too fine for the height map, whose pixel is hundreds of metres
//! across: gorges cut into the ground and buttes raised on it, from
//! `data/world/maps/landforms.ron`.
//!
//! They are laid over the painted ground as it is made
//! ([`crate::chunk::ground_height`]), before the terrain edits, the rivers
//! and the roads. The height map does not change, so a new one from Blender
//! keeps them, and one taken out leaves no scar.
//!
//! - A **gorge** follows a course and only ever cuts: its floor is a few
//!   dozen cells wide, and its walls go up by scree, cliff and ledge until
//!   they meet the ground that was there.
//! - A **butte** stands a height over the ground round it: a level top, a
//!   cliff below its rim, and a skirt of scree a person can climb.
//!
//! Both wander in and out with a noise that is the same in every world,
//! as a river's shore does: they are drawn by hand, not made from the seed.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::chunk::{edge_noise, EDGE_NOISE, SUB_STEPS};
use crate::space::WorldCell;
use crate::water::{near_blocks, off_line};

/// The landforms file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LandformData {
    #[serde(default)]
    pub gorges: Vec<GorgeData>,
    /// Each butte's middle (x, y), the radius of its top in cells, and its
    /// height over the ground round it in steps.
    #[serde(default)]
    pub buttes: Vec<(i32, i32, i32, i32)>,
}

/// One gorge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GorgeData {
    pub key: String,
    #[serde(default)]
    pub notes: String,
    /// Points along the middle of its floor: the cell (x, y), the floor's
    /// height in steps above the sea, and half its width in cells.
    pub course: Vec<(i32, i32, i32, i32)>,
}

/// Lengths are counted in sixteenths of a cell, and heights in sixteenths of
/// a step.
const SUB: i64 = SUB_STEPS as i64;
/// The side of the blocks landforms are looked up in, in cells.
const BLOCK: i32 = 128;
/// The coarsest far level (samples 2^level cells apart) that shows a gorge,
/// and a butte. Past them one sample in several would fall in, as a pit or
/// a spike.
const GORGE_LEVEL: u32 = 8;
const BUTTE_LEVEL: u32 = 7;
/// The widest a gorge's floor and a butte's top may be, from the middle.
const MAX_HALF: i32 = 1024;
/// The tallest a butte may be, in steps.
const MAX_BUTTE: i32 = 1000;

/// A gorge's wall: how high it stands (steps) at a distance (cells) from the
/// edge of the floor. PLACEHOLDER: scree, a cliff of 120 m, a ledge, a cliff
/// of 190 m, a ledge, then steep mountainside.
const WALL: [(i64, i64); 8] = [
    (0, 0),
    (9, 9),
    (26, 129),
    (42, 141),
    (68, 330),
    (90, 350),
    (240, 720),
    (420, 1500),
];
/// How far a gorge's walls reach past its floor, in cells.
const WALL_REACH: i32 = WALL[WALL.len() - 1].0 as i32;

/// The landforms laid out to be looked up by cell. Cheap to copy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Landforms(Option<Arc<Laid>>);

#[derive(Debug, PartialEq, Eq)]
struct Laid {
    data: LandformData,
    /// The stretches near each block: a gorge, and a point of its course.
    gorges: BTreeMap<(i32, i32), Vec<(u32, u32)>>,
    /// The buttes near each block.
    buttes: BTreeMap<(i32, i32), Vec<u32>>,
}

impl Landforms {
    /// Reads a landforms file.
    pub fn from_text(text: &str) -> Result<Landforms, String> {
        let data: LandformData = ron::from_str(text).map_err(|e| e.to_string())?;
        check(&data)?;
        Ok(Landforms::of(data))
    }

    fn of(data: LandformData) -> Landforms {
        if data.gorges.is_empty() && data.buttes.is_empty() {
            return Landforms(None);
        }
        let mut gorges: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (g, gorge) in data.gorges.iter().enumerate() {
            for (s, pair) in gorge.course.windows(2).enumerate() {
                let reach = pair[0].3.max(pair[1].3) + WALL_REACH + 32;
                let ends = (cell(pair[0].0, pair[0].1), cell(pair[1].0, pair[1].1));
                for block in near_blocks(ends.0, ends.1, reach, BLOCK) {
                    gorges.entry(block).or_default().push((g as u32, s as u32));
                }
            }
        }
        let mut buttes: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (b, &(x, y, radius, height)) in data.buttes.iter().enumerate() {
            let at = cell(x, y);
            for block in near_blocks(at, at, butte_reach(radius, height), BLOCK) {
                buttes.entry(block).or_default().push(b as u32);
            }
        }
        Landforms(Some(Arc::new(Laid {
            data,
            gorges,
            buttes,
        })))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// What it was laid out from.
    pub fn data(&self) -> Option<&LandformData> {
        self.0.as_ref().map(|laid| &laid.data)
    }

    /// How high a gorge's wall stands over its floor at a cell, in
    /// sixteenths of a step, and the floor's own height: `None` away from
    /// every gorge. `least` widens the floor to at least that many cells
    /// either side, for views too far off to see it otherwise.
    fn wall(&self, at: WorldCell, least: i32) -> Option<(i64, i64)> {
        let laid = self.0.as_ref()?;
        let near = laid.gorges.get(&block(at))?;
        let mut lowest: Option<(i64, i64)> = None;
        let mut wander = None;
        for &(g, s) in near {
            let course = &laid.data.gorges[g as usize].course;
            let (a, b) = (course[s as usize], course[s as usize + 1]);
            let (off, along, whole) = off_line(at, cell(a.0, a.1), cell(b.0, b.1));
            let mix = |a: i32, b: i32| {
                i64::from(a) * SUB + (i64::from(b - a) * SUB * along).div_euclid(whole)
            };
            let half = mix(a.3, b.3).max(i64::from(least) * SUB);
            let off = off - half;
            if off > i64::from(WALL_REACH + 32) * SUB {
                continue;
            }
            // The walls stand in and out by up to 24 cells higher up, and by
            // less at the foot, so that the floor keeps its width.
            let (coarse, fine) = *wander.get_or_insert_with(|| {
                (
                    edge_noise(at, 0, 96, EDGE_NOISE),
                    edge_noise(at, 1, 14, EDGE_NOISE),
                )
            });
            let give = (off / 2).clamp(3 * SUB, 24 * SUB);
            let off = off + (coarse * give + fine * give / 3) / EDGE_NOISE;
            let floor = mix(a.2, b.2);
            let rise = wall_height(off, coarse);
            if lowest.is_none_or(|(rise_, floor_)| rise + floor < rise_ + floor_) {
                lowest = Some((rise, floor));
            }
        }
        lowest
    }

    /// True on a gorge's floor and the lower part of its walls, where a
    /// river's banks must not lay the walls back.
    pub fn in_gorge(&self, at: WorldCell) -> bool {
        self.wall(at, 0).is_some_and(|(rise, _)| rise < 400 * SUB)
    }

    /// The ground at a cell, in sixteenths of a step, with the landforms on
    /// it: `natural` where there is none near. `lod` is the far terrain's
    /// level, 0 for the ground itself.
    pub fn shape(&self, at: WorldCell, natural: i64, lod: u32) -> i64 {
        let Some(laid) = &self.0 else { return natural };
        let mut ground = natural;
        if lod <= GORGE_LEVEL {
            // Three quarters of a sample either side, so that none falls between two.
            let least = ((3 << lod) / 4) * i32::from(lod > 0);
            if let Some((rise, floor)) = self.wall(at, least) {
                ground = ground.min(floor + rise);
            }
        }
        if lod > BUTTE_LEVEL {
            return ground;
        }
        let mut lift = 0;
        for &b in laid.buttes.get(&block(at)).into_iter().flatten() {
            let (x, y, radius, height) = laid.data.buttes[b as usize];
            let (off, ..) = off_line(at, cell(x, y), cell(x, y));
            if off > i64::from(butte_reach(radius, height)) * SUB {
                continue;
            }
            let give = (i64::from(radius) * SUB / 4).min(40 * SUB);
            let wander = edge_noise(at, 2, 40, EDGE_NOISE) * give
                + edge_noise(at, 3, 9, EDGE_NOISE) * give.min(6 * SUB) / 2;
            let off = off - i64::from(radius) * SUB + wander / EDGE_NOISE;
            lift = lift.max(butte_height(off, i64::from(height)));
        }
        ground + lift
    }
}

fn cell(x: i32, y: i32) -> WorldCell {
    WorldCell::new(x, y)
}

fn block(at: WorldCell) -> (i32, i32) {
    (at.x.div_euclid(BLOCK), at.y.div_euclid(BLOCK))
}

/// A gorge's wall at a distance from its floor, in sixteenths. `coarse` makes
/// the cliffs up to a quarter taller or lower from place to place.
fn wall_height(off: i64, coarse: i64) -> i64 {
    let rise = along_profile(&WALL, off);
    rise + rise * coarse / (4 * EDGE_NOISE)
}

/// The height of a profile of (cells, steps) at a distance, in sixteenths.
fn along_profile(profile: &[(i64, i64)], off: i64) -> i64 {
    let next = profile.partition_point(|&(at, _)| at * SUB <= off);
    let Some(before) = next.checked_sub(1) else {
        return profile[0].1 * SUB;
    };
    let (at, height) = profile[before];
    match profile.get(next) {
        Some(&(to, top)) => height * SUB + (top - height) * (off - at * SUB) / (to - at),
        // The last slope goes on up.
        None => {
            let (from, foot) = profile[before - 1];
            height * SUB + (height - foot) * (off - at * SUB) / (at - from)
        }
    }
}

/// How far a butte's skirt reaches from its middle, in cells, with its edge
/// at its widest.
fn butte_reach(radius: i32, height: i32) -> i32 {
    radius + (radius / 4).min(40) + 8 + height
}

/// A butte's height at a distance from its rim, in sixteenths: level on top,
/// then a cliff of over half its height, then scree at a step a cell and
/// less.
fn butte_height(off: i64, height: i64) -> i64 {
    if off <= 0 {
        return height * SUB;
    }
    let skirt = height * 2 / 5;
    let foot = (height / 12).max(2);
    if off < foot * SUB {
        return height * SUB - (height - skirt) * off / foot;
    }
    // From the cliff's foot to nothing, easing out.
    let long = skirt * 5 / 4 + 1;
    let left = (long * SUB - (off - foot * SUB)).max(0);
    skirt * left / long
}

fn check(data: &LandformData) -> Result<(), String> {
    for gorge in &data.gorges {
        let course = &gorge.course;
        let bad = if course.len() < 2 {
            "its course needs at least two points"
        } else if course.iter().any(|p| !(1..=MAX_HALF).contains(&p.3)) {
            "half its floor's width must be 1 to 1024 cells"
        } else {
            continue;
        };
        return Err(format!("gorge \"{}\": {bad}", gorge.key));
    }
    let good =
        |b: &&(i32, i32, i32, i32)| (1..=MAX_HALF).contains(&b.2) && (1..=MAX_BUTTE).contains(&b.3);
    match data.buttes.iter().find(|b| !good(b)) {
        Some(b) => Err(format!(
            "the butte at ({}, {}): its radius must be 1 to 1024 cells and its height 1 to 1000 m",
            b.0, b.1
        )),
        None => Ok(()),
    }
}
