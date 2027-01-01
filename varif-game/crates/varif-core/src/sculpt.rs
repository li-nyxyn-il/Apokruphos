//! Sculpting the ground (Pixel Vista roadmap step 68, spec §10.2 and
//! §10.5): the brushes, undo and the Blender round trip behind the editor's
//! sculpt mode, as pure functions over [`TerrainEdits`].
//!
//! - **Brushes.** A dab touches the cells within its radius. Raise and
//!   Lower move a cell one whole step; Smooth moves it one step toward the
//!   rounded mean of its 3 x 3 neighbourhood; Flatten moves it one step
//!   toward the height under the stroke's first dab; Paint biome sets its
//!   biome. A soft edge (`hardness` below 256) is drawn with a fixed 4 x 4
//!   dither, so every result is still in whole steps and the same dab
//!   always touches the same cells.
//! - **Guards.** A cell the caller marks protected (the editor marks road
//!   and town-stamp cells unless the user allows them, spec §10.5) is never
//!   touched.
//! - **Undo.** Every change is a [`Patch`] of whole chunks, `(chunk, old,
//!   new)`, the shape Jackdaw's terrain editor uses (spec §10.1). A stroke
//!   folds its dabs into one patch per chunk, so one undo takes back one
//!   stroke.
//! - **Bake** ([`bake`]) writes the height map with the edits folded in,
//!   for Blender to use as a reference or a Displace modifier. It never
//!   changes the maps or the edits.
//! - **Clear** ([`clear_preview`], [`clear`]): after a fix is sculpted into
//!   the Blender master and re-exported, each edited cell's leftover is the
//!   edited ground under the old maps less the new maps' own ground. A
//!   leftover within one step is suggested for clearing; rebasing keeps
//!   each leftover as the new edit, so the edited cells stay exactly as
//!   they were.
//!
//! Only whole numbers are used.

use std::collections::BTreeMap;

use crate::chunk::ground_height;
use crate::edits::{BiomeEdit, ChunkEdits, HeightEdit, TerrainEdits};
use crate::maps::{HeightMap, WorldMaps, STEP_METRES};
use crate::space::{ChunkCoord, WorldCell};
use crate::water::Water;

/// What a dab does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brush {
    /// One step up.
    Raise,
    /// One step down.
    Lower,
    /// One step toward the rounded mean of the 3 x 3 cells around.
    Smooth,
    /// One step toward the height under the stroke's first dab.
    Flatten,
    /// The biome at this place in the biome table.
    PaintBiome(usize),
}

/// One dab of a brush.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dab {
    pub brush: Brush,
    /// The cell under the brush's centre.
    pub centre: WorldCell,
    /// Cells reached either way from the centre (0 is the centre alone).
    pub radius: u32,
    /// 256 is a hard edge: every cell inside the radius is touched. Lower
    /// values fade the outer part of the radius out with a dither.
    pub hardness: u32,
}

/// The change to one chunk's edits; `None` is a chunk with no edits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    pub chunk: ChunkCoord,
    pub old: Option<ChunkEdits>,
    pub new: Option<ChunkEdits>,
}

/// The maps being sculpted, with their edits, and the undo history.
pub struct Sculptor {
    seed: u64,
    maps: WorldMaps,
    /// The `base` written into a chunk's edits when it is first edited.
    base: Option<String>,
    /// The open stroke: each touched chunk's edits before it, and the
    /// flatten height.
    stroke: Option<Stroke>,
    undo: Vec<Vec<Patch>>,
    redo: Vec<Vec<Patch>>,
}

struct Stroke {
    before: BTreeMap<ChunkCoord, Option<ChunkEdits>>,
    flatten_to: Option<i16>,
}

/// The 4 x 4 ordered dither the soft edge is drawn with, 0 to 15.
const BAYER: [[u32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

impl Sculptor {
    /// Sculpting `maps` (and the edits already on them) for `seed`. `base`
    /// is the `sha256:` of the height map file ([`crate::height_base`]),
    /// recorded in each newly edited chunk.
    pub fn new(seed: u64, maps: WorldMaps, base: Option<String>) -> Sculptor {
        Sculptor {
            seed,
            maps,
            base,
            stroke: None,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// The maps with the edits as they stand.
    pub fn maps(&self) -> &WorldMaps {
        &self.maps
    }

    /// Puts other rivers and lakes on the ground.
    pub fn set_water(&mut self, water: Water) {
        self.maps.lay_water(water);
    }

    /// The edits as they stand.
    pub fn edits(&self) -> &TerrainEdits {
        &self.maps.edits
    }

    /// The edited ground's height at a cell.
    pub fn height(&self, cell: WorldCell) -> i16 {
        ground_height(self.seed, cell, &self.maps)
    }

    /// Starts a stroke; the dabs until [`Sculptor::end_stroke`] undo as one.
    pub fn begin_stroke(&mut self) {
        self.end_stroke();
        self.stroke = Some(Stroke {
            before: BTreeMap::new(),
            flatten_to: None,
        });
    }

    /// Ends the open stroke, if any, and puts it on the undo stack.
    pub fn end_stroke(&mut self) {
        let Some(stroke) = self.stroke.take() else {
            return;
        };
        let patches: Vec<Patch> = stroke
            .before
            .into_iter()
            .map(|(chunk, old)| Patch {
                chunk,
                old,
                new: self.maps.edits.chunk(chunk).cloned(),
            })
            .filter(|p| p.old != p.new)
            .collect();
        if !patches.is_empty() {
            self.undo.push(patches);
            self.redo.clear();
        }
    }

    /// One dab. Cells for which `protected` is true are left alone. Starts
    /// a stroke of its own if none is open. Returns the chunks it changed.
    pub fn dab(&mut self, dab: Dab, protected: &dyn Fn(WorldCell) -> bool) -> Vec<ChunkCoord> {
        if self.stroke.is_none() {
            self.begin_stroke();
        }
        if dab.brush == Brush::Flatten {
            let height = self.height(dab.centre);
            let stroke = self.stroke.as_mut().expect("a stroke is open");
            stroke.flatten_to.get_or_insert(height);
        }
        let flatten_to = self.stroke.as_ref().and_then(|s| s.flatten_to);
        // Work every change out against the ground before the dab, so the
        // order the cells are visited in never matters.
        let mut changes: Vec<(WorldCell, Change)> = Vec::new();
        let r = dab.radius as i32;
        for dy in -r..=r {
            for dx in -r..=r {
                let cell = dab.centre.offset(dx, dy);
                if !touches(dab, dx, dy, cell) || protected(cell) {
                    continue;
                }
                let here = self.height(cell);
                let step = |target: i16| (target - here).signum();
                let change = match dab.brush {
                    Brush::Raise => Change::Height(1),
                    Brush::Lower => Change::Height(-1),
                    Brush::Smooth => Change::Height(step(self.mean_around(cell))),
                    Brush::Flatten => Change::Height(step(flatten_to.unwrap_or(here))),
                    Brush::PaintBiome(index) => Change::Biome(index),
                };
                changes.push((cell, change));
            }
        }
        // A chunk at a time, so that a wide brush copies each chunk's edits
        // once and not once a cell.
        let mut by_chunk: BTreeMap<ChunkCoord, Vec<(WorldCell, Change)>> = BTreeMap::new();
        for (cell, change) in changes {
            by_chunk
                .entry(cell.chunk())
                .or_default()
                .push((cell, change));
        }
        by_chunk
            .into_iter()
            .filter(|(chunk, changes)| self.apply(*chunk, changes))
            .map(|(chunk, _)| chunk)
            .collect()
    }

    /// Takes back the last stroke. Returns the chunks it changed.
    pub fn undo(&mut self) -> Vec<ChunkCoord> {
        self.end_stroke();
        let Some(patches) = self.undo.pop() else {
            return Vec::new();
        };
        let chunks = self.put(&patches, |p| p.old.clone());
        self.redo.push(patches);
        chunks
    }

    /// Puts back the last stroke undone. Returns the chunks it changed.
    pub fn redo(&mut self) -> Vec<ChunkCoord> {
        self.end_stroke();
        let Some(patches) = self.redo.pop() else {
            return Vec::new();
        };
        let chunks = self.put(&patches, |p| p.new.clone());
        self.undo.push(patches);
        chunks
    }

    /// Replaces the edits as a whole, as one undoable step (Clear uses
    /// it). Returns the chunks it changed.
    pub fn replace_edits(&mut self, edits: TerrainEdits) -> Vec<ChunkCoord> {
        self.end_stroke();
        let mut chunks: Vec<ChunkCoord> = self.maps.edits.chunks().map(|(c, _)| c).collect();
        chunks.extend(edits.chunks().map(|(c, _)| c));
        chunks.sort();
        chunks.dedup();
        let patches: Vec<Patch> = chunks
            .into_iter()
            .map(|chunk| Patch {
                chunk,
                old: self.maps.edits.chunk(chunk).cloned(),
                new: edits.chunk(chunk).cloned(),
            })
            .filter(|p| p.old != p.new)
            .collect();
        let changed = patches.iter().map(|p| p.chunk).collect();
        self.maps.edits = edits;
        if !patches.is_empty() {
            self.undo.push(patches);
            self.redo.clear();
        }
        changed
    }

    fn put(
        &mut self,
        patches: &[Patch],
        side: impl Fn(&Patch) -> Option<ChunkEdits>,
    ) -> Vec<ChunkCoord> {
        for patch in patches {
            self.maps
                .edits
                .set_chunk(patch.chunk, side(patch).unwrap_or_default());
        }
        patches.iter().map(|p| p.chunk).collect()
    }

    /// The rounded mean height of the 3 x 3 cells around `cell`.
    fn mean_around(&self, cell: WorldCell) -> i16 {
        let mut sum = 0i64;
        for dy in -1..=1 {
            for dx in -1..=1 {
                sum += i64::from(self.height(cell.offset(dx, dy)));
            }
        }
        (2 * sum + 9).div_euclid(18) as i16
    }

    /// Makes a dab's changes to one chunk. Returns whether anything changed.
    fn apply(&mut self, chunk: ChunkCoord, changes: &[(WorldCell, Change)]) -> bool {
        let old = self.maps.edits.chunk(chunk).cloned();
        let mut edits = old.clone().unwrap_or_default();
        let mut changed = false;
        for &(cell, change) in changes {
            let (x, y) = cell.in_chunk();
            let (x, y) = (x as u8, y as u8);
            match change {
                Change::Height(0) => {}
                Change::Height(step) => {
                    let dh = edits.height_at(x, y).unwrap_or(0).saturating_add(step);
                    set_sorted(
                        &mut edits.cells,
                        x,
                        y,
                        |c| (c.y, c.x),
                        (dh != 0).then_some(HeightEdit { x, y, dh }),
                    );
                    changed = true;
                }
                Change::Biome(index) => {
                    if edits.biome_at(x, y) != Some(index) {
                        let key = self.maps.table.biomes[index].key.clone();
                        set_sorted(
                            &mut edits.biome,
                            x,
                            y,
                            |b| (b.y, b.x),
                            Some(BiomeEdit { x, y, key, index }),
                        );
                        changed = true;
                    }
                }
            }
        }
        if changed {
            if let Some(stroke) = self.stroke.as_mut() {
                stroke.before.entry(chunk).or_insert(old);
            }
            if edits.base.is_none() {
                edits.base = self.base.clone();
            }
            self.maps.edits.set_chunk(chunk, edits);
        }
        changed
    }
}

#[derive(Clone, Copy)]
enum Change {
    Height(i16),
    Biome(usize),
}

/// Whether a dab touches the cell `(dx, dy)` from its centre: inside the
/// radius, and past the soft edge's dither.
fn touches(dab: Dab, dx: i32, dy: i32, cell: WorldCell) -> bool {
    let r = i64::from(dab.radius);
    let d2 = i64::from(dx) * i64::from(dx) + i64::from(dy) * i64::from(dy);
    if d2 > r * r {
        return false;
    }
    let hardness = i64::from(dab.hardness.min(256));
    let inner = r * hardness / 256;
    if d2 <= inner * inner {
        return true;
    }
    // Linear fade from the inner radius to the edge, against the dither,
    // in squared distances to stay in whole numbers.
    let weight = 256 * (r * r - d2) / (r * r - inner * inner).max(1);
    let threshold =
        i64::from(BAYER[cell.y.rem_euclid(4) as usize][cell.x.rem_euclid(4) as usize]) * 16 + 8;
    weight > threshold
}

/// Puts `item` at the place of `(x, y)` in a list sorted by `(y, x)`, or
/// takes that place's entry out when `item` is `None`.
fn set_sorted<T>(list: &mut Vec<T>, x: u8, y: u8, key: impl Fn(&T) -> (u8, u8), item: Option<T>) {
    match (list.binary_search_by(|e| key(e).cmp(&(y, x))), item) {
        (Ok(i), Some(item)) => list[i] = item,
        (Ok(i), None) => {
            list.remove(i);
        }
        (Err(i), Some(item)) => list.insert(i, item),
        (Err(_), None) => {}
    }
}

/// The height map of `maps` with the height edits folded in: each pixel
/// rises by the mean of its cells' edits, rounded to whole metres (spec
/// §10.2, Bake). A pixel with no edits keeps its exact grey value.
pub fn bake(maps: &WorldMaps) -> HeightMap {
    let height = &maps.height;
    let grid = height.grid;
    let mut sums: BTreeMap<(u32, u32), i64> = BTreeMap::new();
    for (chunk, edits) in maps.edits.chunks() {
        for c in &edits.cells {
            if let Some(pixel) = grid.pixel_of(chunk.cell(u32::from(c.x), u32::from(c.y))) {
                *sums.entry(pixel).or_insert(0) += i64::from(c.dh);
            }
        }
    }
    let per = i64::from(grid.cells_per_pixel());
    let cells = per * per;
    let mut grey = Vec::with_capacity(grid.width as usize * grid.height as usize);
    for y in 0..grid.height {
        for x in 0..grid.width {
            let lift = sums.get(&(x, y)).map_or(0, |s| {
                (2 * s * i64::from(STEP_METRES) + cells).div_euclid(2 * cells)
            });
            grey.push(if lift == 0 {
                height.grey(x, y)
            } else {
                HeightMap::grey_for(
                    height.sea_level,
                    height.white_metres,
                    height.metres(x, y) + lift as i32,
                )
            });
        }
    }
    HeightMap::new(grid, height.sea_level, height.white_metres, grey)
}

/// One edited cell's leftover after a re-export: the edited ground under
/// the old maps less the new maps' own ground, in whole steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leftover {
    pub cell: WorldCell,
    pub steps: i16,
}

/// The leftover of each height-edited cell in the chunks `lo` to `hi`
/// (inclusive): `edited` is the old maps with the edits, `fresh` the new
/// maps (any edits on them are ignored).
pub fn clear_preview(
    seed: u64,
    edited: &WorldMaps,
    fresh: &WorldMaps,
    lo: ChunkCoord,
    hi: ChunkCoord,
) -> Vec<Leftover> {
    let bare = WorldMaps {
        height: fresh.height.clone(),
        biome: fresh.biome.clone(),
        table: fresh.table.clone(),
        overlay: None,
        edits: TerrainEdits::new(),
        water: fresh.water.clone(),
        streams: fresh.streams.clone(),
        landforms: fresh.landforms.clone(),
    };
    let mut out = Vec::new();
    for (chunk, edits) in edited.edits.chunks() {
        if !in_region(chunk, lo, hi) {
            continue;
        }
        for c in &edits.cells {
            let cell = chunk.cell(u32::from(c.x), u32::from(c.y));
            let steps = ground_height(seed, cell, edited) - ground_height(seed, cell, &bare);
            out.push(Leftover { cell, steps });
        }
    }
    out
}

/// How [`clear`] treats the leftovers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClearMode {
    /// Clear the cells whose leftover is within one step (the suggestion).
    WithinOneStep,
    /// Clear every height edit in the region.
    All,
    /// Keep each leftover as the cell's new edit, so the edited cells stay
    /// exactly as they were on the new maps.
    Rebase,
}

/// The edits after clearing `leftovers` (from [`clear_preview`]). Biome
/// edits are kept.
pub fn clear(edits: &TerrainEdits, leftovers: &[Leftover], mode: ClearMode) -> TerrainEdits {
    let mut out = edits.clone();
    for left in leftovers {
        let chunk = left.cell.chunk();
        let (x, y) = left.cell.in_chunk();
        let (x, y) = (x as u8, y as u8);
        let mut chunk_edits = out.chunk(chunk).cloned().unwrap_or_default();
        let keep = match mode {
            ClearMode::WithinOneStep if left.steps.abs() <= 1 => None,
            ClearMode::WithinOneStep => continue,
            ClearMode::All => None,
            ClearMode::Rebase => (left.steps != 0).then_some(left.steps),
        };
        set_sorted(
            &mut chunk_edits.cells,
            x,
            y,
            |c| (c.y, c.x),
            keep.map(|dh| HeightEdit { x, y, dh }),
        );
        out.set_chunk(chunk, chunk_edits);
    }
    out
}

fn in_region(chunk: ChunkCoord, lo: ChunkCoord, hi: ChunkCoord) -> bool {
    (lo.x..=hi.x).contains(&chunk.x) && (lo.y..=hi.y).contains(&chunk.y)
}
