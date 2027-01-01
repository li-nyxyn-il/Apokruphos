//! Road shapes (C2 step 28): each road's line on the strategic map.
//!
//! A road's `leagues` stays its length in the rules; its shape is only where
//! it runs. A shape is a polyline of map cells (strategic-map pixels),
//! [`RoadData::shape`](crate::data::RoadData::shape), from the road's `from`
//! place to its `to` place. Each point stands for the centre of its map cell.
//! The chunk generator (step 30) rasterises it into road cells.
//!
//! Two ways to make one, both through the macro planner ([`crate::nav`]):
//!
//! - [`trace_drawn_road`] follows the road as it is drawn on the strategic
//!   map image (`umbara_roads_only.png`), where roads are dark strokes
//!   (Casimir, 12 Dec 2026: for the slice roads, map the points onto the road
//!   shape on the strategic map);
//! - [`draft_on_terrain`] runs the planner on terrain cost alone, with no
//!   road bonus (Bevy world page, 5b), over the height and biome maps, for a
//!   road the map does not draw.
//!
//! Both simplify the planner's cell path to a few points with
//! [`simplify`]. Everything is integers, so the same inputs give the same
//! shape on every machine.

use crate::knowledge::MapCell;
use crate::maps::WorldMaps;
use crate::nav::{astar, NavGrid, BLOCKED};
use crate::space::{map_cell_centre, CELLS_PER_MAP_CELL};
use crate::town::WALK_CELLS_PER_MINUTE;
use crate::units::{Distance, Terrain, TravelMode};
use std::collections::BTreeSet;
use std::io::Cursor;

/// The slice's three roads, as `roads.ron` names their ends (`from`, `to`):
/// Sthepenhall to the falls, the falls to Yhlgrym, Yhlgrym to Atzhaim.
pub const SLICE_ROADS: [(&str, &str); 3] = [
    ("falls", "sthepenhall"),
    ("falls", "yhlgrym"),
    ("yhlgrym", "atzhaim"),
];

/// How far a shape's length may stray from the road's `leagues`, in
/// hundredths, before `check-data` warns. ASSUMPTION (Bevy world page, step
/// 28): 25%.
pub const SHAPE_LENGTH_SHARE: u64 = 25;

/// A pixel of the strategic map is part of a drawn road when its brightness
/// (0 to 255, weighted as for the eye) is below this. ASSUMPTION, measured on
/// `umbara_roads_only.png`: roads and town dots are drawn about 40 to 90;
/// the hill strokes about 110 to 120, the rivers about 110 and the land about
/// 185.
pub const ROAD_BRIGHTNESS: u32 = 95;

/// The planner's cost to enter a pixel of a drawn road, a pixel touching
/// one, and any other pixel, when tracing. Away from the road costs far
/// more, so the trace keeps to the stroke and leaves it only to bridge a gap.
const ON_STROKE: u32 = 1;
const BY_STROKE: u32 = 3;
const OFF_STROKE: u32 = 40;

/// How far past the two places the trace may wander, in map cells.
const TRACE_MARGIN: i32 = 40;

/// How far a point of the planner's path may stand from the simplified line,
/// in map cells.
pub const SIMPLIFY_TOLERANCE: i64 = 1;

/// The terrain draft's extra minutes for each this many metres climbed or
/// descended between two side-by-side map cells. ASSUMPTION: a minute for
/// every 5 m, so a canyon wall (120 m a map cell on the placeholder maps)
/// costs about as much as a map cell of open ground.
const METRES_PER_CLIMB_MINUTE: u32 = 5;

/// A strategic map image, for finding the roads drawn on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StrategicImage {
    pub width: u32,
    pub height: u32,
    /// Each pixel's brightness, 0 to 255, row by row from the top left.
    brightness: Vec<u8>,
    /// The pixels painted as water, by their place in the image.
    water: BTreeSet<u32>,
}

/// How much bluer than red a pixel painted as water is.
const BLUER: u8 = 5;

impl StrategicImage {
    /// An image from each pixel's brightness, row by row.
    ///
    /// # Panics
    /// When there is not one brightness for each pixel.
    pub fn from_brightness(width: u32, height: u32, brightness: Vec<u8>) -> StrategicImage {
        assert_eq!(brightness.len(), width as usize * height as usize);
        StrategicImage {
            width,
            height,
            brightness,
            water: BTreeSet::new(),
        }
    }

    /// Reads an 8-bit RGB, RGBA, greyscale or indexed PNG.
    pub fn from_png(bytes: &[u8]) -> Result<StrategicImage, String> {
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
        let size = reader
            .output_buffer_size()
            .ok_or("the image is too large")?;
        let mut data = vec![0; size];
        let frame = reader.next_frame(&mut data).map_err(|e| e.to_string())?;
        let channels = match frame.color_type {
            png::ColorType::Grayscale => 1,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            png::ColorType::Indexed => return Err("the palette was not expanded".to_string()),
        };
        let (width, height) = (frame.width, frame.height);
        let mut brightness = Vec::with_capacity(width as usize * height as usize);
        let mut water = BTreeSet::new();
        for row in data.chunks(frame.line_size).take(height as usize) {
            for pixel in row.chunks(channels).take(width as usize) {
                if channels >= 3 && pixel[2] > pixel[0].saturating_add(BLUER) {
                    water.insert(brightness.len() as u32);
                }
                brightness.push(if channels < 3 {
                    pixel[0]
                } else {
                    let (r, g, b) = (
                        u32::from(pixel[0]),
                        u32::from(pixel[1]),
                        u32::from(pixel[2]),
                    );
                    ((r * 299 + g * 587 + b * 114) / 1000) as u8
                });
            }
        }
        Ok(StrategicImage {
            width,
            height,
            brightness,
            water,
        })
    }

    /// Whether a pixel is painted as water, or is where a road or a letter
    /// one pixel wide goes over it.
    pub fn water(&self, cell: MapCell) -> bool {
        let painted = |dx: i32, dy: i32| {
            let (x, y) = (cell.x + dx, cell.y + dy);
            x >= 0
                && y >= 0
                && x < self.width as i32
                && y < self.height as i32
                && self.water.contains(&(y as u32 * self.width + x as u32))
        };
        painted(0, 0)
            || [(1, 0), (0, 1), (1, 1), (1, -1)]
                .into_iter()
                .any(|(dx, dy)| painted(dx, dy) && painted(-dx, -dy))
    }

    /// The brightness of a pixel, or `None` off the image.
    pub fn brightness(&self, cell: MapCell) -> Option<u8> {
        let x = u32::try_from(cell.x).ok().filter(|&x| x < self.width)?;
        let y = u32::try_from(cell.y).ok().filter(|&y| y < self.height)?;
        Some(self.brightness[y as usize * self.width as usize + x as usize])
    }

    /// Whether a pixel is part of a drawn road (or a town's dot).
    pub fn on_stroke(&self, cell: MapCell) -> bool {
        self.brightness(cell)
            .is_some_and(|b| u32::from(b) < ROAD_BRIGHTNESS)
    }

    /// Whether a pixel is on a drawn road or touches one, corners included.
    /// A stroke drawn on the slant is often only a pixel wide, so a path of
    /// side-by-side steps along it must step onto the pixels beside it.
    pub fn by_stroke(&self, cell: MapCell) -> bool {
        (-1..=1).any(|dy| (-1..=1).any(|dx| self.on_stroke(MapCell::new(cell.x + dx, cell.y + dy))))
    }
}

/// A shape found by [`trace_drawn_road`] or [`draft_on_terrain`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundShape {
    /// The simplified polyline, from the first place to the second.
    pub points: Vec<MapCell>,
    /// How many map cells the planner's path had.
    pub path_cells: usize,
    /// How many of them neither are nor touch a drawn road (always 0 for a
    /// draft).
    pub off_stroke: usize,
}

/// A rectangle of map cells, the planner's grid: left, top, width, height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Window {
    left: i32,
    top: i32,
    width: u32,
    height: u32,
}

impl Window {
    /// The rectangle around `a` and `b`, `margin` cells wider each way,
    /// kept inside `0..width` by `0..height`.
    fn around(a: MapCell, b: MapCell, margin: i32, width: u32, height: u32) -> Window {
        let left = (a.x.min(b.x) - margin).max(0);
        let top = (a.y.min(b.y) - margin).max(0);
        let right = (a.x.max(b.x) + margin).min(width as i32 - 1);
        let bottom = (a.y.max(b.y) + margin).min(height as i32 - 1);
        Window {
            left,
            top,
            width: (right - left + 1).max(0) as u32,
            height: (bottom - top + 1).max(0) as u32,
        }
    }

    fn local(&self, cell: MapCell) -> MapCell {
        MapCell::new(cell.x - self.left, cell.y - self.top)
    }

    fn global(&self, cell: MapCell) -> MapCell {
        MapCell::new(cell.x + self.left, cell.y + self.top)
    }

    fn cells(&self) -> impl Iterator<Item = MapCell> + '_ {
        (0..self.height as i32)
            .flat_map(move |y| (0..self.width as i32).map(move |x| MapCell::new(x, y)))
    }
}

/// Runs the planner on `grid` and simplifies its path, in map cells.
fn plan(grid: &NavGrid, window: Window, from: MapCell, to: MapCell) -> Option<Vec<MapCell>> {
    let path = astar(grid, window.local(from), window.local(to))?;
    Some(path.cells.into_iter().map(|c| window.global(c)).collect())
}

/// Traces the road drawn between `from` and `to` on the strategic map image:
/// the planner's cheapest path where a pixel of a drawn road costs
/// [`ON_STROKE`], a pixel touching one [`BY_STROKE`] and any other
/// [`OFF_STROKE`], simplified. A cell of the path counts as off the road
/// when it neither is nor touches a road pixel. `None` when either
/// end is off the image.
pub fn trace_drawn_road(image: &StrategicImage, from: MapCell, to: MapCell) -> Option<FoundShape> {
    image.brightness(from)?;
    image.brightness(to)?;
    let window = Window::around(from, to, TRACE_MARGIN, image.width, image.height);
    let mut grid = NavGrid::new(window.width, window.height, OFF_STROKE);
    for cell in window.cells() {
        let at = window.global(cell);
        if image.on_stroke(at) {
            grid.set_cost(cell, ON_STROKE);
        } else if image.by_stroke(at) {
            grid.set_cost(cell, BY_STROKE);
        }
    }
    let path = plan(&grid, window, from, to)?;
    let off_stroke = path.iter().filter(|&&c| !image.by_stroke(c)).count();
    Some(FoundShape {
        points: simplify(&path, SIMPLIFY_TOLERANCE),
        path_cells: path.len(),
        off_stroke,
    })
}

/// The height of a map cell on the maps, sampled at its centre, or `None`
/// where the maps do not reach or have sea or unpainted land.
fn ground(maps: &WorldMaps, cell: MapCell) -> Option<i32> {
    let centre = map_cell_centre(cell);
    maps.biome_at(centre)?;
    maps.metres_at(centre)
}

/// Drafts a road between `from` and `to` with the planner on terrain cost
/// alone (no road bonus, 5b): each map cell costs the minutes to cross it on
/// foot over open ground, and each step between two cells adds a minute for
/// every [`METRES_PER_CLIMB_MINUTE`] metres up or down. Map cells the height
/// and biome maps do not cover, or that are sea or unpainted, are closed.
/// `None` when no way joins the two.
pub fn draft_on_terrain(maps: &WorldMaps, from: MapCell, to: MapCell) -> Option<FoundShape> {
    ground(maps, from)?;
    ground(maps, to)?;
    // The planner's grid is the maps' own rectangle, in map cells: nothing
    // outside it can be entered.
    let grid_of = &maps.height.grid;
    let scale = grid_of.scale;
    let window = Window {
        left: grid_of.offset.0.div_ceil(scale) as i32,
        top: grid_of.offset.1.div_ceil(scale) as i32,
        width: (grid_of.offset.0 + grid_of.width) / scale - grid_of.offset.0.div_ceil(scale),
        height: (grid_of.offset.1 + grid_of.height) / scale - grid_of.offset.1.div_ceil(scale),
    };
    let crossing = open_ground_minutes();
    let mut grid = NavGrid::new(window.width, window.height, crossing);
    let heights: Vec<Option<i32>> = window
        .cells()
        .map(|cell| ground(maps, window.global(cell)))
        .collect();
    let at = |x: i32, y: i32| heights[y as usize * window.width as usize + x as usize];
    for cell in window.cells() {
        let Some(here) = at(cell.x, cell.y) else {
            grid.set_cost(cell, BLOCKED);
            continue;
        };
        for (dx, dy) in [(1, 0), (0, 1)] {
            let (x, y) = (cell.x + dx, cell.y + dy);
            if x >= window.width as i32 || y >= window.height as i32 {
                continue;
            }
            if let Some(there) = at(x, y) {
                let climb = here.abs_diff(there) / METRES_PER_CLIMB_MINUTE;
                grid.set_edge(cell, MapCell::new(x, y), climb);
            }
        }
    }
    let path = plan(&grid, window, from, to)?;
    Some(FoundShape {
        points: simplify(&path, SIMPLIFY_TOLERANCE),
        path_cells: path.len(),
        off_stroke: 0,
    })
}

/// The minutes to cross one map cell on foot over open ground, rounded up.
pub fn open_ground_minutes() -> u32 {
    let (walk, per) = TravelMode::OnFoot.pace(Terrain::Open);
    let cells = CELLS_PER_MAP_CELL as u32 * per;
    cells.div_ceil(WALK_CELLS_PER_MINUTE * walk)
}

/// Simplifies a path of cells to the few points that keep every cell within
/// `tolerance` cells of the line (Douglas–Peucker, in integers). The first
/// and last points are always kept.
pub fn simplify(path: &[MapCell], tolerance: i64) -> Vec<MapCell> {
    if path.len() <= 2 {
        return path.to_vec();
    }
    let mut keep = vec![false; path.len()];
    keep[0] = true;
    keep[path.len() - 1] = true;
    let mut stack = vec![(0, path.len() - 1)];
    while let Some((first, last)) = stack.pop() {
        if last <= first + 1 {
            continue;
        }
        let (a, b) = (path[first], path[last]);
        let (vx, vy) = (i64::from(b.x - a.x), i64::from(b.y - a.y));
        let len2 = vx * vx + vy * vy;
        // The farthest point from the line a-b, by its distance squared
        // times len2 (so no division), with ties to the first.
        let mut far = (0i64, first);
        for (i, p) in path.iter().enumerate().take(last).skip(first + 1) {
            let (px, py) = (i64::from(p.x - a.x), i64::from(p.y - a.y));
            let score = if len2 == 0 {
                px * px + py * py
            } else {
                let cross = vx * py - vy * px;
                cross * cross
            };
            if score > far.0 {
                far = (score, i);
            }
        }
        let limit = tolerance * tolerance * len2.max(1);
        if far.0 > limit {
            keep[far.1] = true;
            stack.push((first, far.1));
            stack.push((far.1, last));
        }
    }
    path.iter()
        .zip(keep)
        .filter_map(|(&p, k)| k.then_some(p))
        .collect()
}

/// The length of a shape, in world cells: each segment's length between map
/// cell centres, rounded down.
pub fn shape_cells(shape: &[(i32, i32)]) -> u64 {
    shape
        .windows(2)
        .map(|pair| {
            let dx = i64::from(pair[1].0 - pair[0].0) * i64::from(CELLS_PER_MAP_CELL);
            let dy = i64::from(pair[1].1 - pair[0].1) * i64::from(CELLS_PER_MAP_CELL);
            (dx * dx + dy * dy).isqrt() as u64
        })
        .sum()
}

/// The length of a shape as a [`Distance`]: its world cells at
/// [`WALK_CELLS_PER_MINUTE`], to the nearest walk-minute.
pub fn shape_distance(shape: &[(i32, i32)]) -> Distance {
    let per = u64::from(WALK_CELLS_PER_MINUTE);
    let minutes = (shape_cells(shape) + per / 2) / per;
    Distance::from_walk_minutes(minutes.min(u64::from(u32::MAX)) as u32)
}

/// Whether a shape's length strays from `leagues` by more than
/// [`SHAPE_LENGTH_SHARE`] hundredths of `leagues`.
pub fn shape_strays(shape: &[(i32, i32)], leagues: Distance) -> bool {
    let shape = u64::from(shape_distance(shape).walk_minutes());
    let rule = u64::from(leagues.walk_minutes());
    shape.abs_diff(rule) * 100 > rule * SHAPE_LENGTH_SHARE
}

/// A found shape as `roads.ron` writes it.
pub fn shape_points(points: &[MapCell]) -> Vec<(i32, i32)> {
    points.iter().map(|c| (c.x, c.y)).collect()
}
