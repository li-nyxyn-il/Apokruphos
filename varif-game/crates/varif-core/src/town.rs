//! Town grids: the rule layers of a place's walkable map.
//!
//! A town is a grid of cells in cell space: `x` is the column and `y` the row,
//! as the design's 32x16 isometric projection reads them. Each layer is
//! written as rows of characters so the data diffs well:
//!
//! - `height`: steps of about one metre, relative to the town's base. A row
//!   with no spaces gives one cell a character: `0` to `9`, then `A` to `Z`
//!   for 10 to 35, `a` to `p` for 36 to 51, and `z` back to `q` for -1 to
//!   -10. A row with spaces in it gives one whole number a cell, any `i16`
//!   (`"0 0 120 -30"`). There is no 0 to 7 cap in the rules (Casimir,
//!   7 Dec 2026); the editor's brush still paints 0 to [`MAX_TOWN_HEIGHT`]
//!   until step 39.
//! - `walkable`: what each cell is ([`TownCell`]). `.` is paved or trodden
//!   ground a person can stand on, `,` open country and `;` a tilled field,
//!   which they can too and which look like the land round the town. `#` is
//!   a cell they cannot stand on and `~` is water. `+` is a lot the town kit
//!   fills with streets and houses (C2 step 33, [`crate::town_fill`]). A
//!   letter is a cell of a building painted by hand: joined cells of one
//!   letter are one building, and [`TownGrid::buildings`] says what each
//!   letter is.
//! - `ramp`: `r` for a cell that joins its neighbours whatever the step
//!   (stairs, a switchback), `.` otherwise.
//!
//! A grid also says how it sits on the generated ground (C2 step 31,
//! [`StampMode`]). Every real town is a region of the world's own ground
//! ([`StampMode::Ground`]): its `height` layer is only a copy of the ground
//! there, taken with [`TownGrid::with_ground`], for the rules that read a
//! town without the maps. There, `=` in the walkable layer is a river or lake
//! of the world's, copied the same way.
//!
//! Two next-door cells (sharing an edge) join when both are walkable and
//! their heights differ by at most one step, or when either is a ramp. A
//! larger step is a cliff. The art of a town is view data and lives
//! elsewhere; the rules read only these layers.

use crate::data::DataError;
use crate::space::WorldCell;
use crate::world::{Place, SiteKind};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, VecDeque};

/// The highest step the editor's height brush paints. The rules have no cap
/// (C2 step 31: stamp heights are `i16`); the editor takes taller heights
/// in step 39.
pub const MAX_TOWN_HEIGHT: u8 = 7;

/// How a town grid sits on the generated ground (C2 step 31; Casimir,
/// 7 Dec 2026).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StampMode {
    /// A flat base: the ground under the grid is cut and filled to one
    /// height, the grid's heights stand on it, and an apron round the grid
    /// grades back to the ground with ramps, or a retaining wall where the
    /// drop is more than the apron can take. The default.
    #[default]
    Terraced,
    /// Each cell's height is relative to the generated ground under it, so
    /// a butte or a slope comes from the height map and the grid adds its
    /// streets, stairs, terraces and walls (hill towns such as Atzhaim).
    Draped,
    /// The town is a region of the world and stands on the world's own
    /// ground, terrain edits, rivers and all (Casimir, 31 Dec 2026). The
    /// grid's heights are a copy of it.
    Ground,
}

impl StampMode {
    /// True for the default, [`StampMode::Terraced`].
    pub fn is_terraced(&self) -> bool {
        *self == StampMode::Terraced
    }
}

/// The walkable layer's mark for a river or lake of the world's that runs
/// through the town, as [`TownGrid::with_ground`] copies it.
const WORLD_WATER: u8 = b'=';

/// What one cell of a town grid's walkable layer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TownCell {
    /// Streets, squares and yards.
    Paved,
    /// Open country inside the grid.
    Country,
    /// A tilled field.
    Field,
    Water,
    /// A wall, a building or an unfilled lot.
    Blocked,
}

impl TownCell {
    fn of(mark: u8) -> TownCell {
        match mark {
            b'.' => TownCell::Paved,
            b',' => TownCell::Country,
            b';' => TownCell::Field,
            b'~' | WORLD_WATER => TownCell::Water,
            _ => TownCell::Blocked,
        }
    }

    /// True when a person can stand on it.
    pub fn is_walkable(self) -> bool {
        !matches!(self, TownCell::Water | TownCell::Blocked)
    }
}

/// A kind of building painted by hand on a town grid, drawn as a plain
/// block until it has a model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Building {
    /// What it stands in for, with its town: "Sthepenhall palace". The view
    /// names the block by it, and its model's file goes by it in lower case
    /// with `_` for each space.
    pub label: String,
    /// How many storeys it has. Written only when set: with none, each has
    /// one or two, as the town kit's houses do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storeys: Option<u32>,
}

/// The height one character of a height row stands for, if it is one.
pub(crate) fn char_height(b: u8) -> Option<i16> {
    let from = |first: u8, height: i16| Some(height + i16::from(b - first));
    match b {
        b'0'..=b'9' => from(b'0', 0),
        b'A'..=b'Z' => from(b'A', 10),
        b'a'..=b'p' => from(b'a', 36),
        b'q'..=b'z' => from(b'q', -10),
        _ => None,
    }
}

/// The character [`char_height`] reads as `height`, if there is one.
pub(crate) fn height_char(height: i16) -> Option<char> {
    let from = |first: u8, up: i16| Some(char::from(first + up as u8));
    match height {
        0..=9 => from(b'0', height),
        10..=35 => from(b'A', height - 10),
        36..=51 => from(b'a', height - 36),
        -10..=-1 => from(b'q', height + 10),
        _ => None,
    }
}

/// Whether a height row is whole numbers split by spaces. The first is six
/// characters at most, so its space comes early.
fn is_spaced(row: &str) -> bool {
    row.bytes().take(7).any(|b| b == b' ')
}

/// The heights of one row of a grid's height layer, one a cell, or `None`
/// if any cell is not a height. See the module notes for the two forms.
pub fn row_heights(row: &str) -> Option<Vec<i16>> {
    if is_spaced(row) {
        row.split_whitespace().map(|t| t.parse().ok()).collect()
    } else {
        row.bytes().map(char_height).collect()
    }
}

/// The cells in one row of a grid's height layer.
fn row_cells(row: &str) -> usize {
    if is_spaced(row) {
        row.split_whitespace().count()
    } else if row.is_ascii() {
        row.len()
    } else {
        row.chars().count()
    }
}

/// One row of a height layer, written the way [`row_heights`] reads it: a
/// character a cell when every height has one, otherwise whole numbers split
/// by spaces.
pub fn write_height_row(heights: &[i16]) -> String {
    let short: Option<String> = heights.iter().map(|&h| height_char(h)).collect();
    short.unwrap_or_else(|| {
        heights
            .iter()
            .map(i16::to_string)
            .collect::<Vec<_>>()
            .join(" ")
    })
}

/// How finely a position inside a town is counted: sixteenths of a cell.
pub const SUBCELLS_PER_CELL: i32 = 16;

/// How many cells the party walks in a game minute.
///
/// ASSUMPTION: road pace. A league an hour is 2,400 cells in 60 minutes.
pub const WALK_CELLS_PER_MINUTE: u32 = 40;

/// How many cells away, counting a diagonal as one, an NPC's site may stand
/// and still be near enough to talk to.
pub const INTERACTION_RANGE: u32 = 2;

/// A position on a town grid, in sixteenths of a cell. Cell `(x, y)` has its
/// centre at `(x * 16, y * 16)`. Whole numbers keep every run the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CellPos {
    pub x: i32,
    pub y: i32,
}

impl CellPos {
    /// The centre of a cell.
    pub fn at_cell(cell: (u32, u32)) -> CellPos {
        CellPos {
            x: cell.0 as i32 * SUBCELLS_PER_CELL,
            y: cell.1 as i32 * SUBCELLS_PER_CELL,
        }
    }

    /// The cell whose centre is nearest.
    pub fn cell(self) -> (u32, u32) {
        let half = SUBCELLS_PER_CELL / 2;
        let round = |v: i32| (v + half).div_euclid(SUBCELLS_PER_CELL).max(0) as u32;
        (round(self.x), round(self.y))
    }
}

/// A walk across a town grid that has not reached its end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TownWalk {
    /// Every cell of the walk, from where it began to where it ends.
    pub path: Vec<(u32, u32)>,
    /// How far along the path the party is, in sixteenths of a cell.
    pub walked: u32,
    /// The site the party stood at when the walk began.
    pub from: Option<crate::SiteId>,
    /// The site the walk was ordered to, if it was.
    pub to: Option<crate::SiteId>,
    /// What seconds of walking have covered short of a whole sixteenth of a
    /// cell, in sixtieths of a sixteenth. A game second walks 640/60
    /// sixteenths, which is not a whole number. See
    /// [`TownWalk::walk_seconds`].
    #[serde(default)]
    pub carry: u32,
}

/// Sixteenths of a cell walked in a game minute.
pub const WALK_SUBCELLS_PER_MINUTE: u32 = WALK_CELLS_PER_MINUTE * SUBCELLS_PER_CELL as u32;

impl TownWalk {
    /// Walks `seconds` game seconds at [`WALK_CELLS_PER_MINUTE`], keeping
    /// what does not make a whole sixteenth of a cell for the next second.
    /// Split or whole, the same seconds walk the same distance.
    pub fn walk_seconds(&mut self, seconds: u32) {
        let total = self
            .carry
            .saturating_add(seconds.saturating_mul(WALK_SUBCELLS_PER_MINUTE));
        self.walked = self.walked.saturating_add(total / 60).min(self.length());
        self.carry = total % 60;
    }

    /// Seconds of walking at [`WALK_CELLS_PER_MINUTE`] still to go.
    pub fn seconds_left(&self) -> u32 {
        let left = u64::from(self.length().saturating_sub(self.walked)) * 60;
        let left = left.saturating_sub(u64::from(self.carry));
        left.div_ceil(u64::from(WALK_SUBCELLS_PER_MINUTE)) as u32
    }

    /// Steps from one cell to the next.
    pub fn steps(&self) -> u32 {
        self.path.len().saturating_sub(1) as u32
    }

    /// The length of the whole walk, in sixteenths of a cell.
    pub fn length(&self) -> u32 {
        self.steps() * SUBCELLS_PER_CELL as u32
    }

    /// Where the party is along the walk.
    pub fn position(&self) -> CellPos {
        let unit = SUBCELLS_PER_CELL as u32;
        let index = (self.walked / unit) as usize;
        let here = CellPos::at_cell(self.path[index.min(self.path.len() - 1)]);
        let Some(&next) = self.path.get(index + 1) else {
            return here;
        };
        let next = CellPos::at_cell(next);
        let part = (self.walked % unit) as i32;
        CellPos {
            x: here.x + (next.x - here.x) / SUBCELLS_PER_CELL * part,
            y: here.y + (next.y - here.y) / SUBCELLS_PER_CELL * part,
        }
    }
}

/// Game minutes a walk of `steps` cells takes, rounded up.
pub fn walk_minutes(steps: u32) -> u32 {
    steps.div_ceil(WALK_CELLS_PER_MINUTE)
}

/// The rule layers of one place's walkable map.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TownGrid {
    /// The key of the place this grid belongs to.
    pub place: String,
    /// Where cell (0, 0) sits in the one world coordinate frame, in cells.
    pub origin: (i32, i32),
    pub height: Vec<String>,
    pub walkable: Vec<String>,
    pub ramp: Vec<String>,
    /// The cell (x, y) each of the place's sites stands on, by site key.
    #[serde(default)]
    pub sites: BTreeMap<String, (u32, u32)>,
    /// The buildings painted by hand, by their letter in the walkable
    /// layer. Written only when there are any.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub buildings: BTreeMap<char, Building>,
    /// The author's notes on the grid (`PLACEHOLDER`s, `ASSUMPTION`s). The
    /// editor shows and keeps them; the rules never read them. Written only
    /// when there are any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// How the grid sits on the generated ground (C2 step 31). Written only
    /// when it is not the default, terraced.
    #[serde(default, skip_serializing_if = "StampMode::is_terraced")]
    pub stamp: StampMode,
    /// The height the grid's heights are counted from, in steps above sea
    /// level, for a town on the world's own ground ([`StampMode::Ground`]):
    /// a cell stands at `base` and its height together. Written only when
    /// set.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub base: i16,
    /// Where a cliff cuts the town in two: cells at this height or above
    /// are at its top, and the rest at its foot. People climb it. Horses,
    /// oxen and wagons can't ([`crate::stable`]). Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cliff: Option<i16>,
}

fn is_zero(steps: &i16) -> bool {
    *steps == 0
}

/// One side of the cliff that cuts a town in two.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CliffSide {
    Foot,
    Top,
}

impl TownGrid {
    /// Which side of the town's cliff the cell is on, if it has one.
    pub fn cliff_side(&self, (x, y): (u32, u32)) -> Option<CliffSide> {
        Some(match self.height_at(x, y)? >= self.cliff? {
            true => CliffSide::Top,
            false => CliffSide::Foot,
        })
    }

    /// The grid with its copy of the ground taken again. `ground` gives a
    /// world cell's height in steps above sea level, and whether a river or
    /// lake of the world's is on it. A grid that is not on the world's own
    /// ground ([`StampMode::Ground`]) is given back as it is.
    pub fn with_ground(&self, ground: impl Fn(WorldCell) -> (i16, bool)) -> TownGrid {
        let mut grid = self.clone();
        if self.stamp != StampMode::Ground {
            return grid;
        }
        let width = self.width();
        for (y, (heights, marks)) in (0..).zip(grid.height.iter_mut().zip(&mut grid.walkable)) {
            let cells = (0..width).map(|x| ground(self.world_cell((x, y))));
            let (steps, wet): (Vec<i16>, Vec<bool>) = cells
                .map(|(height, wet)| (height.saturating_sub(self.base), wet))
                .unzip();
            *heights = write_height_row(&steps);
            let copied = marks.bytes().zip(wet).map(|(mark, wet)| match mark {
                b'.' | b',' | b';' if wet => WORLD_WATER,
                WORLD_WATER if !wet => b',',
                mark => mark,
            });
            *marks = copied.map(char::from).collect();
        }
        grid
    }

    /// The world cell of the grid's cell `(0, 0)`: its `origin`.
    pub fn origin_cell(&self) -> WorldCell {
        WorldCell::new(self.origin.0, self.origin.1)
    }

    /// The world cell of the grid's cell `(x, y)`.
    pub fn world_cell(&self, cell: (u32, u32)) -> WorldCell {
        self.origin_cell().offset(cell.0 as i32, cell.1 as i32)
    }

    /// Columns in the grid.
    pub fn width(&self) -> u32 {
        self.height.first().map_or(0, |row| row_cells(row) as u32)
    }

    /// Rows in the grid.
    pub fn depth(&self) -> u32 {
        self.height.len() as u32
    }

    fn byte(rows: &[String], x: u32, y: u32) -> Option<u8> {
        rows.get(y as usize)?.as_bytes().get(x as usize).copied()
    }

    /// The height of a cell in steps above the town's base, or `None` off
    /// the grid.
    pub fn height_at(&self, x: u32, y: u32) -> Option<i16> {
        let row = self.height.get(y as usize)?;
        if is_spaced(row) {
            row.split_whitespace().nth(x as usize)?.parse().ok()
        } else {
            char_height(*row.as_bytes().get(x as usize)?)
        }
    }

    /// True for a cell on the grid that a person can stand on.
    pub fn walkable(&self, x: u32, y: u32) -> bool {
        self.cell(x, y).is_some_and(TownCell::is_walkable)
    }

    /// What a cell is, or `None` off the grid.
    pub fn cell(&self, x: u32, y: u32) -> Option<TownCell> {
        Self::byte(&self.walkable, x, y).map(TownCell::of)
    }

    /// The letter of the building painted by hand that stands on a cell.
    pub fn building_at(&self, x: u32, y: u32) -> Option<char> {
        let mark = char::from(Self::byte(&self.walkable, x, y)?);
        self.buildings.contains_key(&mark).then_some(mark)
    }

    /// True for a ramp cell.
    pub fn ramp(&self, x: u32, y: u32) -> bool {
        Self::byte(&self.ramp, x, y) == Some(b'r')
    }

    /// The cell a site stands on.
    pub fn site_cell(&self, site: &str) -> Option<(u32, u32)> {
        self.sites.get(site).copied()
    }

    /// True when `a` and `b` are next-door cells a person can step between.
    pub fn connects(&self, a: (u32, u32), b: (u32, u32)) -> bool {
        if a.0.abs_diff(b.0) + a.1.abs_diff(b.1) != 1 {
            return false;
        }
        if !self.walkable(a.0, a.1) || !self.walkable(b.0, b.1) {
            return false;
        }
        let (Some(ha), Some(hb)) = (self.height_at(a.0, a.1), self.height_at(b.0, b.1)) else {
            return false;
        };
        ha.abs_diff(hb) <= 1 || self.ramp(a.0, a.1) || self.ramp(b.0, b.1)
    }

    /// The next-door cells of `cell` that are on the grid, in a fixed order:
    /// west, east, north, south.
    pub(crate) fn neighbours(&self, (x, y): (u32, u32)) -> impl Iterator<Item = (u32, u32)> {
        let (w, d) = (self.width(), self.depth());
        [
            x.checked_sub(1).map(|nx| (nx, y)),
            (x + 1 < w).then_some((x + 1, y)),
            y.checked_sub(1).map(|ny| (x, ny)),
            (y + 1 < d).then_some((x, y + 1)),
        ]
        .into_iter()
        .flatten()
    }

    /// A shortest walk from `from` to `to`, both ends included, or `None`
    /// when either end is off the grid or blocked or no walk joins them.
    ///
    /// A* with every step costing the same and the Manhattan distance as the
    /// estimate. Ties go to the lowest estimate left, then the lowest row,
    /// then the lowest column, so the same grid always gives the same path.
    pub fn path(&self, from: (u32, u32), to: (u32, u32)) -> Option<Vec<(u32, u32)>> {
        let (w, d) = (self.width(), self.depth());
        let on = |(x, y): (u32, u32)| x < w && y < d && self.walkable(x, y);
        if !on(from) || !on(to) {
            return None;
        }
        let estimate = |(x, y): (u32, u32)| x.abs_diff(to.0) + y.abs_diff(to.1);
        let index = |(x, y): (u32, u32)| y as usize * w as usize + x as usize;
        let mut cost = vec![u32::MAX; w as usize * d as usize];
        let mut came_from: Vec<Option<(u32, u32)>> = vec![None; cost.len()];
        let mut open = BinaryHeap::new();
        cost[index(from)] = 0;
        open.push(Reverse((estimate(from), estimate(from), from.1, from.0)));
        while let Some(Reverse((_, _, y, x))) = open.pop() {
            let cell = (x, y);
            if cell == to {
                let mut path = vec![to];
                let mut at = to;
                while let Some(previous) = came_from[index(at)] {
                    path.push(previous);
                    at = previous;
                }
                path.reverse();
                return Some(path);
            }
            let next_cost = cost[index(cell)] + 1;
            for next in self.neighbours(cell) {
                if next_cost < cost[index(next)] && self.connects(cell, next) {
                    cost[index(next)] = next_cost;
                    came_from[index(next)] = Some(cell);
                    let h = estimate(next);
                    open.push(Reverse((next_cost + h, h, next.1, next.0)));
                }
            }
        }
        None
    }

    /// Every cell a person can walk to from any of `starts`, by rows.
    pub fn reachable_from(&self, starts: &[(u32, u32)]) -> Vec<Vec<bool>> {
        let (w, d) = (self.width(), self.depth());
        let mut seen = vec![vec![false; w as usize]; d as usize];
        let mut queue = VecDeque::new();
        for &(x, y) in starts {
            if x < w && y < d && self.walkable(x, y) && !seen[y as usize][x as usize] {
                seen[y as usize][x as usize] = true;
                queue.push_back((x, y));
            }
        }
        while let Some((x, y)) = queue.pop_front() {
            let next = [
                x.checked_sub(1).map(|nx| (nx, y)),
                (x + 1 < w).then_some((x + 1, y)),
                y.checked_sub(1).map(|ny| (x, ny)),
                (y + 1 < d).then_some((x, y + 1)),
            ];
            for (nx, ny) in next.into_iter().flatten() {
                if !seen[ny as usize][nx as usize] && self.connects((x, y), (nx, ny)) {
                    seen[ny as usize][nx as usize] = true;
                    queue.push_back((nx, ny));
                }
            }
        }
        seen
    }
}

/// Checks a grid against its place: the layers are one rectangle of known
/// characters, every site has a walkable cell on the grid, the grid names no
/// other site, and a person can walk from a gate to every site. Gives the
/// grid with its lots filled from the town kit ([`crate::town_fill`]), which
/// is what the walks are checked on and what the place keeps.
pub(crate) fn check_town(grid: &TownGrid, place: &Place) -> Result<TownGrid, DataError> {
    let key = &grid.place;
    let shape = |problem: &str| DataError::BadTownShape {
        place: key.clone(),
        problem: problem.to_string(),
    };
    let depth = grid.height.len();
    let width = grid.height.first().map_or(0, |row| row_cells(row));
    if depth == 0 || width == 0 {
        return Err(shape("the grid has no cells"));
    }
    if let Some(mark) = grid.buildings.keys().find(|c| !c.is_ascii_alphabetic()) {
        return Err(shape(&format!(
            "the building '{mark}' is not marked by a letter"
        )));
    }
    let marks: String = ".,;#~+="
        .chars()
        .chain(grid.buildings.keys().copied())
        .collect();
    let layers: [(&str, &Vec<String>, &str); 2] = [
        ("walkable", &grid.walkable, &marks),
        ("ramp", &grid.ramp, ".r"),
    ];
    if let Some(y) = grid.height.iter().position(|row| row_cells(row) != width) {
        return Err(shape(&format!(
            "row {y} of the height layer is not {width} cells wide"
        )));
    }
    for (name, rows, _) in &layers {
        if rows.len() != depth {
            return Err(shape(&format!(
                "the {name} layer has {} rows, not {depth}",
                rows.len()
            )));
        }
        if let Some(y) = rows.iter().position(|row| row.chars().count() != width) {
            return Err(shape(&format!(
                "row {y} of the {name} layer is not {width} cells wide"
            )));
        }
    }
    for (y, row) in grid.height.iter().enumerate() {
        if row_heights(row).is_some() {
            continue;
        }
        let bad = if is_spaced(row) {
            row.split_whitespace()
                .enumerate()
                .find(|(_, t)| t.parse::<i16>().is_err())
                .map(|(x, t)| (x, t.chars().next().unwrap_or(' ')))
        } else {
            row.chars()
                .enumerate()
                .find(|(_, c)| !c.is_ascii() || char_height(*c as u8).is_none())
        };
        if let Some((x, found)) = bad {
            return Err(DataError::BadTownCell {
                place: key.clone(),
                layer: "height".to_string(),
                x: x as u32,
                y: y as u32,
                found,
            });
        }
    }
    for (name, rows, allowed) in &layers {
        for (y, row) in rows.iter().enumerate() {
            if let Some((x, found)) = row.chars().enumerate().find(|(_, c)| !allowed.contains(*c)) {
                return Err(DataError::BadTownCell {
                    place: key.clone(),
                    layer: name.to_string(),
                    x: x as u32,
                    y: y as u32,
                    found,
                });
            }
        }
    }

    let site_error =
        |make: fn(String, String) -> DataError, site: &str| make(key.clone(), site.to_string());
    for site in &place.sites {
        if !grid.sites.contains_key(&site.key) {
            return Err(site_error(
                |place, site| DataError::UnplacedSite { place, site },
                &site.key,
            ));
        }
    }
    for site in grid.sites.keys() {
        if place.find_site(site).is_none() {
            return Err(site_error(
                |place, site| DataError::UnknownTownSite { place, site },
                site,
            ));
        }
    }
    for site in &place.sites {
        let (x, y) = grid.sites[&site.key];
        if x >= grid.width() || y >= grid.depth() {
            return Err(site_error(
                |place, site| DataError::SiteOffGrid { place, site },
                &site.key,
            ));
        }
    }
    let gates: Vec<(u32, u32)> = place
        .sites
        .iter()
        .filter(|site| site.kind == SiteKind::Gate)
        .map(|site| grid.sites[&site.key])
        .collect();
    // Lots fill from the town kit (C2 step 33) before the walks are checked.
    let filled = crate::town_fill::fill_town(grid, &gates).grid;
    let grid = &filled;
    for site in &place.sites {
        let (x, y) = grid.sites[&site.key];
        if !grid.walkable(x, y) {
            return Err(site_error(
                |place, site| DataError::SiteNotWalkable { place, site },
                &site.key,
            ));
        }
    }

    let reached = grid.reachable_from(&gates);
    for site in &place.sites {
        let (x, y) = grid.sites[&site.key];
        if !reached[y as usize][x as usize] {
            return Err(site_error(
                |place, site| DataError::SiteUnreachable { place, site },
                &site.key,
            ));
        }
    }
    Ok(filled)
}
