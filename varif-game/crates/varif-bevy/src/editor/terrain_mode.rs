//! Terrain mode: sculpting the generated ground (Pixel Vista roadmap step
//! 68, spec §10.5), over the core's [`Sculptor`] (step 68, part 1) and the
//! terrain edits of `world/edits/heights` (step 67).
//!
//! - **The view** is a top-down picture of 8 x 8 chunks (256 x 256 cells),
//!   redrawn as cells change, in one of three overlays: relief, walkability
//!   (ramps, cliffs, water, blocked cells) and a heat map of the edits.
//! - **Brushes:** Raise, Lower, Smooth, Flatten and Paint biome, with a
//!   radius and a hardness. Dragging with the left button is one stroke,
//!   one undo step. Dragging with the right button pans.
//! - **Guard:** road and town-stamp cells are left alone unless "Edit the
//!   ground of roads" is ticked.
//! - **Save** writes each changed chunk's file and removes the files of
//!   chunks with no edits left. **Bake** writes the height map with the
//!   edits folded in to `exports/height_combined.png` beside the data
//!   folder, for Blender. **Clear region** re-reads the maps (after a
//!   re-export from Blender), shows each edited cell's leftover in the view,
//!   and clears or rebases them.
//!
//! The 3D view beside the panel previews the sculpted ground as it is
//! edited ([`GroundPreview`]). The logic is in
//! [`Session`], apart from the drawing, so it can be tested.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy_egui::egui;

use super::ground_preview::{CellGrid, GroundPreview};
use super::world_view::CLOSE_LEVEL;
use varif_core::{
    bake, clear, clear_preview, edits_file_stem, generate_chunk_stamped, ground_height, height_base,
    map_cell_centre, parse_world_file, read_world_dir, water_changed, Brush, Chunk, ChunkCoord, ClearMode, Dab,
    Leftover, MapCell, RoadNet, Sculptor, Stamp, StampMode, Stamps, TerrainEdits, Water, WorldCell, WorldFile, WorldMaps,
    CHUNK_SIZE, CLIFF, EDITS_DIR, RAMP, ROAD, STAMP, STEP_METRES, SUB_STEPS, WATER,
};

/// The widest brush, in cells from its centre.
const WIDEST_BRUSH: u32 = 48;

/// Chunks along each side of the view.
pub const VIEW_CHUNKS: i32 = 8;
/// Cells along each side of the view.
const VIEW_CELLS: usize = (VIEW_CHUNKS * CHUNK_SIZE) as usize;

/// What the view colours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overlay {
    #[default]
    Relief,
    Walkability,
    Edits,
}

/// Terrain mode's state: the open session, the brush and the view.
pub struct TerrainMode {
    /// Opened the first time Terrain mode is shown.
    pub session: Option<Result<Session, String>>,
    pub brush: Brush,
    /// The biome Paint biome paints, by its place in the table.
    pub biome: usize,
    pub radius: u32,
    pub hardness: u32,
    /// How many steps a dab moves the ground.
    pub strength: u32,
    /// The guard is off: road and stamp cells may be edited.
    pub edit_protected: bool,
    pub overlay: Overlay,
    /// The chunk at the view's top left.
    pub view: ChunkCoord,
    /// The chunk typed into "Jump to chunk".
    pub jump: (i32, i32),
    /// The open clear offer, after Clear region.
    pub offer: Option<ClearOffer>,
    stroking: bool,
    last_cell: Option<WorldCell>,
    texture: Option<egui::TextureHandle>,
    /// True when the view's picture must be drawn again.
    stale: bool,
    /// The 3D preview of the ground at the middle of the view (step 69).
    pub preview: GroundPreview,
    /// True when the ground changed since the preview was drawn.
    preview_stale: bool,
    /// True once the edits are saved, until the towns have taken their copies
    /// of the ground again.
    pub just_saved: bool,
}

impl Default for TerrainMode {
    fn default() -> Self {
        TerrainMode {
            session: None,
            brush: Brush::Raise,
            biome: 0,
            radius: 3,
            hardness: 192,
            strength: 1,
            edit_protected: false,
            overlay: Overlay::Relief,
            view: ChunkCoord::new(0, 0),
            jump: (0, 0),
            offer: None,
            stroking: false,
            last_cell: None,
            texture: None,
            stale: true,
            preview: GroundPreview::default(),
            preview_stale: true,
            just_saved: false,
        }
    }
}

/// The ground being sculpted, read from one world folder.
pub struct Session {
    pub world_dir: PathBuf,
    pub seed: u64,
    pub sculptor: Sculptor,
    /// The edits as they are on disk.
    pub saved: TerrainEdits,
    /// The maps without edits, which the stamps stand on.
    bare: WorldMaps,
    pub roads: Arc<RoadNet>,
    pub stamps: Arc<Stamps>,
    /// The roads, the towns and the water the ones above were made from.
    laid: WorldFile,
    /// Each chunk's generated ground with the edits, as drawn.
    chunks: BTreeMap<ChunkCoord, Chunk>,
    /// Each chunk's road and stamp cells.
    guarded: BTreeMap<ChunkCoord, Vec<bool>>,
    /// What changed since the world view last asked.
    change: GroundChange,
}

/// What changed on the ground: these chunks, or all of it.
#[derive(Debug, Default)]
pub struct GroundChange {
    pub chunks: Vec<ChunkCoord>,
    pub everything: bool,
}

/// The ground at one moment: the maps with their edits, the roads and the
/// towns.
#[derive(Clone)]
pub struct GroundNow {
    pub seed: u64,
    pub maps: WorldMaps,
    pub roads: Arc<RoadNet>,
    pub stamps: Arc<Stamps>,
}

impl GroundNow {
    /// The ground's height at a cell in metres above the sea, as fine as a
    /// view with a sample every 2^`level` cells can show.
    pub fn metres(&self, cell: WorldCell, level: u8) -> f32 {
        let steps = if level <= CLOSE_LEVEL {
            f32::from(self.stamps.height(cell, &self.maps))
        } else {
            let fine = self
                .stamps
                .height_coarse(cell, &self.maps, u32::from(level));
            fine as f32 / SUB_STEPS as f32
        };
        steps * STEP_METRES as f32
    }
}

/// Each edited cell's leftover after the maps were re-read, and the maps.
pub struct ClearOffer {
    pub fresh: WorldMaps,
    pub base: String,
    pub leftovers: Vec<Leftover>,
}

impl ClearOffer {
    /// The cells whose leftover is within one step, and the rest.
    pub fn counts(&self) -> (usize, usize) {
        let within = self.leftovers.iter().filter(|l| l.steps.abs() <= 1).count();
        (within, self.leftovers.len() - within)
    }
}

impl Session {
    /// Reads the maps, the edits and the world of `world_dir` for `seed`.
    pub fn open(world_dir: &Path, seed: u64) -> Result<Session, String> {
        let maps_dir = world_dir.join("maps");
        let maps = WorldMaps::read(&maps_dir).map_err(|e| format!("world/maps: {e}"))?;
        let edits = varif_core::TerrainEdits::read(&world_dir.join(EDITS_DIR), &maps.table)
            .map_err(|e| format!("world/{EDITS_DIR}: {e}"))?;
        let base = base_of(&maps_dir)?;
        let text =
            read_world_dir(world_dir).map_err(|e| format!("{}: {e}", world_dir.display()))?;
        let file = parse_world_file(&text).map_err(|e| e.to_string())?;
        let maps = maps.with_water(&file.water);
        Ok(Session {
            world_dir: world_dir.to_path_buf(),
            seed,
            roads: Arc::new(RoadNet::of(&file)),
            stamps: Arc::new(Stamps::of(seed, &file, &maps)),
            bare: maps.clone(),
            sculptor: Sculptor::new(seed, maps.with_edits(edits.clone()), Some(base)),
            saved: edits,
            chunks: BTreeMap::new(),
            guarded: BTreeMap::new(),
            change: GroundChange::default(),
            laid: file,
        })
    }

    /// The chunk as drawn: the generated ground with the edits, roads and
    /// stamps.
    pub fn chunk(&mut self, coord: ChunkCoord) -> &Chunk {
        let maps = self.sculptor.maps();
        let (roads, stamps) = (&self.roads, &self.stamps);
        self.chunks
            .entry(coord)
            .or_insert_with(|| generate_chunk_stamped(coord, maps, roads, stamps))
    }

    /// Lays the roads, the towns and the water as `file` has them now, which
    /// World mode and the World view change.
    pub fn follow(&mut self, file: &WorldFile) {
        let mut towns = self.laid.towns != file.towns || self.laid.places != file.places;
        let water = self.laid.water != file.water;
        if !towns && !water && self.laid.roads == file.roads {
            return;
        }
        if water {
            let touched = water_changed(&self.laid.water, &file.water);
            let laid = Water::of(&file.water);
            self.bare.water = laid.clone();
            self.sculptor.set_water(laid);
            self.redraw(&touched);
            // A town stands on the ground under it, water and all.
            towns |= touched.iter().any(|chunk| {
                let corners = [(0, 0), (31, 0), (0, 31), (31, 31), (16, 16)];
                (corners.iter()).any(|&(x, y)| self.stamps.reserved(chunk.cell(x, y)))
            });
        }
        self.laid = file.clone();
        let roads = RoadNet::of(file);
        if towns {
            let stamps = Stamps::of(self.seed, file, &self.bare);
            let touched = towns_changed(&self.stamps, &stamps);
            self.stamps = Arc::new(stamps);
            for chunk in &touched {
                self.guarded.remove(chunk);
            }
            self.redraw(&touched);
        }
        // The chunks along every road that is new, gone or moved.
        let mut touched = BTreeSet::new();
        for (these, others) in [(&roads, &*self.roads), (&*self.roads, &roads)] {
            for line in these.lines().iter().filter(|l| !others.lines().contains(l)) {
                touched.extend(line.cells().into_iter().map(WorldCell::chunk));
            }
        }
        if touched.is_empty() {
            return;
        }
        self.roads = Arc::new(roads);
        let touched: Vec<ChunkCoord> = touched.into_iter().collect();
        for chunk in &touched {
            self.guarded.remove(chunk);
        }
        self.redraw(&touched);
    }

    /// The ground as it stands, for another thread to draw from. Cheap: the
    /// maps, the roads and the towns are shared, not copied.
    pub fn ground(&self) -> GroundNow {
        GroundNow {
            seed: self.seed,
            maps: self.sculptor.maps().clone(),
            roads: self.roads.clone(),
            stamps: self.stamps.clone(),
        }
    }

    /// The ground as a save leaves it on the disk: its height and whether a
    /// river or lake is on it, by cell, with the terrain edits that are saved
    /// and the water of `file`. For the towns' copies of it.
    pub fn saved_ground(&self, file: &WorldFile) -> impl Fn(WorldCell) -> (i16, bool) {
        let maps = self.bare.clone().with_edits(self.saved.clone());
        let maps = maps.with_water(&file.water);
        let seed = self.seed;
        move |cell| (ground_height(seed, cell, &maps), maps.water.wet(cell, 0))
    }

    /// True when a cell is a road's, or a town's that has heights of its own,
    /// which the guard keeps.
    pub fn guarded(&mut self, cell: WorldCell) -> bool {
        let coord = cell.chunk();
        let (bare, roads, stamps) = (&self.bare, &self.roads, &self.stamps);
        let mask = self.guarded.entry(coord).or_insert_with(|| {
            let chunk = generate_chunk_stamped(coord, bare, roads, stamps);
            (0..CHUNK_SIZE as u32)
                .flat_map(|y| (0..CHUNK_SIZE as u32).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let flags = chunk.flags(x, y);
                    let town = || stamps.footprint(coord.cell(x, y));
                    let own = |town: &Stamp| town.mode != StampMode::Ground;
                    flags & ROAD != 0 || (flags & STAMP != 0 && town().is_some_and(own))
                })
                .collect()
        });
        let (x, y) = cell.in_chunk();
        mask[(y * CHUNK_SIZE as u32 + x) as usize]
    }

    /// One dab; with `guard`, road and stamp cells are left alone. Returns
    /// the chunks to draw again.
    pub fn dab(&mut self, dab: Dab, guard: bool) -> Vec<ChunkCoord> {
        let r = dab.radius as i32;
        let mut kept = BTreeSet::new();
        if guard {
            for dy in -r..=r {
                for dx in -r..=r {
                    let cell = dab.centre.offset(dx, dy);
                    if self.guarded(cell) {
                        kept.insert(cell);
                    }
                }
            }
        }
        let touched = self.sculptor.dab(dab, &|cell| kept.contains(&cell));
        self.redraw(&touched)
    }

    pub fn undo(&mut self) -> Vec<ChunkCoord> {
        let touched = self.sculptor.undo();
        self.redraw(&touched)
    }

    pub fn redo(&mut self) -> Vec<ChunkCoord> {
        let touched = self.sculptor.redo();
        self.redraw(&touched)
    }

    /// Drops the drawn chunks a change touched, and their neighbours, whose
    /// edge cells' ramps and cliffs look across the border.
    fn redraw(&mut self, touched: &[ChunkCoord]) -> Vec<ChunkCoord> {
        self.change.chunks.extend_from_slice(touched);
        let mut all = BTreeSet::new();
        for c in touched {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let n = ChunkCoord::new(c.x + dx, c.y + dy);
                    self.chunks.remove(&n);
                    all.insert(n);
                }
            }
        }
        all.into_iter().collect()
    }

    /// True when the edits differ from the files.
    pub fn unsaved(&self) -> bool {
        *self.sculptor.edits() != self.saved
    }

    /// Writes each changed chunk's file and removes the files of chunks
    /// with no edits left. Returns what it did, for the status line.
    pub fn save(&mut self) -> Result<String, String> {
        let dir = self.world_dir.join(EDITS_DIR);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let edits = self.sculptor.edits().clone();
        let mut coords: Vec<ChunkCoord> = edits.chunks().map(|(c, _)| c).collect();
        coords.extend(self.saved.chunks().map(|(c, _)| c));
        coords.sort();
        coords.dedup();
        let (mut written, mut removed) = (0, 0);
        for coord in coords {
            let now = edits.chunk(coord);
            if now == self.saved.chunk(coord) {
                continue;
            }
            let path = dir.join(format!("{}.ron", edits_file_stem(coord)));
            match now {
                Some(chunk) => {
                    std::fs::write(&path, chunk.to_text(coord))
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    written += 1;
                }
                None => {
                    std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                    removed += 1;
                }
            }
        }
        self.saved = edits;
        Ok(format!(
            "Saved terrain edits: {written} chunk file(s) written, {removed} removed."
        ))
    }

    /// Where Bake writes: `exports/height_combined.png` beside the data
    /// folder that holds the world folder.
    pub fn bake_path(&self) -> PathBuf {
        let data = self.world_dir.parent().unwrap_or(Path::new("."));
        data.parent()
            .unwrap_or(Path::new("."))
            .join("exports")
            .join("height_combined.png")
    }

    /// Writes the height map with the edits folded in, for Blender. Never
    /// touches `height.png` or the edits.
    pub fn bake(&self) -> Result<PathBuf, String> {
        let path = self.bake_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&path, bake(self.sculptor.maps()).to_png())
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }

    /// Re-reads the maps (after a re-export) and works out each edited
    /// cell's leftover in the chunks `lo` to `hi`.
    pub fn clear_offer(&self, lo: ChunkCoord, hi: ChunkCoord) -> Result<ClearOffer, String> {
        let maps_dir = self.world_dir.join("maps");
        let fresh = WorldMaps::read(&maps_dir)
            .map_err(|e| format!("world/maps: {e}"))?
            .with_water(&self.laid.water);
        let base = base_of(&maps_dir)?;
        let leftovers = clear_preview(self.seed, self.sculptor.maps(), &fresh, lo, hi);
        Ok(ClearOffer {
            fresh,
            base,
            leftovers,
        })
    }

    /// Takes the re-read maps and clears the offer's cells by `mode`. The
    /// undo history starts again, since it was made on the old maps.
    pub fn apply_clear(&mut self, offer: ClearOffer, mode: ClearMode) {
        let edits = clear(self.sculptor.edits(), &offer.leftovers, mode);
        self.bare = offer.fresh.clone();
        self.sculptor = Sculptor::new(self.seed, offer.fresh.with_edits(edits), Some(offer.base));
        self.chunks.clear();
        self.guarded.clear();
        self.change.everything = true;
    }

    /// What changed since this was last asked.
    pub fn take_change(&mut self) -> GroundChange {
        std::mem::take(&mut self.change)
    }
}

/// The chunks where one set of towns differs from another.
fn towns_changed<'a>(before: &'a Stamps, after: &'a Stamps) -> Vec<ChunkCoord> {
    let mut chunks = BTreeSet::new();
    let mut towns: Vec<&str> = Vec::new();
    for stamp in before.stamps.iter().chain(&after.stamps) {
        if towns.contains(&&*stamp.place) {
            continue;
        }
        towns.push(&stamp.place);
        let of = |stamps: &'a Stamps| stamps.stamps.iter().find(|s| s.place == stamp.place);
        let (was, is) = (of(before), of(after));
        if was == is {
            continue;
        }
        fn what(town: Option<&Stamp>, cell: WorldCell) -> impl PartialEq + use<'_> {
            let town = town?;
            let lot = town.house_lot(cell);
            Some((town.cell(cell, || 0), lot.map(|lot| town.building(lot))))
        }
        for town in [was, is].into_iter().flatten() {
            let (low, high) = town.reserved_bounds();
            let (first, last) = (low.chunk(), high.chunk());
            for cy in first.y..=last.y {
                for cx in first.x..=last.x {
                    let chunk = ChunkCoord::new(cx, cy);
                    let side = 0..CHUNK_SIZE as u32;
                    let differs = !chunks.contains(&chunk)
                        && side.clone().any(|y| {
                            side.clone().any(|x| {
                                let cell = chunk.cell(x, y);
                                what(was, cell) != what(is, cell)
                            })
                        });
                    if differs {
                        chunks.insert(chunk);
                    }
                }
            }
        }
    }
    chunks.into_iter().collect()
}

fn base_of(maps_dir: &Path) -> Result<String, String> {
    let path = maps_dir.join(varif_core::maps::HEIGHT_PNG);
    std::fs::read(&path)
        .map(|png| height_base(&png))
        .map_err(|e| format!("{}: {e}", path.display()))
}

impl TerrainMode {
    /// Opens the session on first use: `world_dir` is the world folder the
    /// editor was opened on, `seed` the world's game seed.
    pub fn open(&mut self, world_dir: Option<&Path>, seed: u64, start: Option<ChunkCoord>) {
        if self.session.is_some() {
            return;
        }
        self.session = Some(match world_dir {
            Some(dir) => Session::open(dir, seed),
            None => Err(
                "Terrain mode needs the editor opened on a world folder (data/world).".to_string(),
            ),
        });
        if let Some(start) = start {
            self.look_at(start);
        }
    }

    /// Dabs the brush at a cell, starting a stroke if none is open. Returns
    /// the chunks to draw again.
    pub fn brush_dab(&mut self, centre: WorldCell) -> Vec<ChunkCoord> {
        let Some(Ok(session)) = &mut self.session else {
            return Vec::new();
        };
        if !self.stroking {
            session.sculptor.begin_stroke();
            self.stroking = true;
        }
        let (brush, times) = match self.brush {
            Brush::PaintBiome(_) => (Brush::PaintBiome(self.biome), 1),
            other => (other, self.strength),
        };
        let dab = Dab {
            brush,
            centre,
            radius: self.radius,
            hardness: self.hardness,
        };
        let mut touched = Vec::new();
        for _ in 0..times {
            touched.extend(session.dab(dab, !self.edit_protected));
        }
        touched.sort();
        touched.dedup();
        if !touched.is_empty() {
            self.stale = true;
            self.preview_stale = true;
        }
        touched
    }

    /// Draws the view again, as the ground may have changed under it.
    pub fn look_again(&mut self) {
        self.stale = true;
        self.preview_stale = true;
    }

    /// Ends the open stroke, if any, as one step to undo.
    pub fn end_stroke(&mut self) {
        if let (true, Some(Ok(session))) = (self.stroking, &mut self.session) {
            session.sculptor.end_stroke();
        }
        self.stroking = false;
        self.last_cell = None;
    }

    /// Centres the view on a chunk.
    pub fn look_at(&mut self, chunk: ChunkCoord) {
        self.view = ChunkCoord::new(chunk.x - VIEW_CHUNKS / 2, chunk.y - VIEW_CHUNKS / 2);
        self.jump = (chunk.x, chunk.y);
        self.stale = true;
    }

    /// The chunks the view shows, as the region Clear works on.
    pub fn region(&self) -> (ChunkCoord, ChunkCoord) {
        (
            self.view,
            ChunkCoord::new(self.view.x + VIEW_CHUNKS - 1, self.view.y + VIEW_CHUNKS - 1),
        )
    }
}

/// The world cell under a point of the view, `(u, v)` from 0 to 1 across.
pub fn cell_at(view: ChunkCoord, u: f32, v: f32) -> WorldCell {
    let side = VIEW_CELLS as f32;
    let x = (u * side).floor().clamp(0.0, side - 1.0) as i32;
    let y = (v * side).floor().clamp(0.0, side - 1.0) as i32;
    view.origin().offset(x, y)
}

/// The brush, and what it paints with.
pub fn brush_controls(ui: &mut egui::Ui, mode: &mut TerrainMode) {
    let Some(Ok(session)) = &mode.session else {
        return;
    };
    ui.label("Brush");
    ui.horizontal_wrapped(|ui| {
        for (brush, label) in [
            (Brush::Raise, "Raise"),
            (Brush::Lower, "Lower"),
            (Brush::Smooth, "Smooth"),
            (Brush::Flatten, "Flatten"),
            (Brush::PaintBiome(mode.biome), "Paint biome"),
        ] {
            let on = std::mem::discriminant(&mode.brush) == std::mem::discriminant(&brush);
            if ui.selectable_label(on, label).clicked() {
                mode.brush = brush;
            }
        }
    });
    if matches!(mode.brush, Brush::PaintBiome(_)) {
        let table = &session.sculptor.maps().table;
        egui::ComboBox::from_label("Biome")
            .selected_text(table.biomes.get(mode.biome).map_or("", |b| b.name.as_str()))
            .show_ui(ui, |ui| {
                for (i, biome) in table.biomes.iter().enumerate() {
                    ui.selectable_value(&mut mode.biome, i, biome.name.as_str());
                }
            });
    }
    ui.add(egui::Slider::new(&mut mode.radius, 0..=WIDEST_BRUSH).text("Radius (cells)"));
    if !matches!(mode.brush, Brush::PaintBiome(_)) {
        ui.add(egui::Slider::new(&mut mode.strength, 1..=10).text("Metres a dab"));
    }
    ui.add(egui::Slider::new(&mut mode.hardness, 0..=256).text("Hardness"));
    ui.checkbox(&mut mode.edit_protected, "Edit the ground of roads");
}

/// Undo, Redo and Save, and the round trip to Blender. `region` is the
/// chunks Clear region works on, first and last.
pub fn file_controls(
    ui: &mut egui::Ui,
    mode: &mut TerrainMode,
    region: (ChunkCoord, ChunkCoord),
    status: &mut String,
) {
    let Some(Ok(session)) = &mut mode.session else {
        return;
    };
    ui.horizontal(|ui| {
        if ui.button("Undo").clicked() {
            session.undo();
            mode.stale = true;
            mode.preview_stale = true;
        }
        if ui.button("Redo").clicked() {
            session.redo();
            mode.stale = true;
            mode.preview_stale = true;
        }
        let save = if session.unsaved() { "Save *" } else { "Save" };
        if ui.button(save).clicked() {
            *status = session.save().unwrap_or_else(|e| e);
            mode.just_saved = true;
        }
    });
    ui.horizontal(|ui| {
        if ui
            .button("Bake")
            .on_hover_text("Writes the height map with the edits in, for Blender")
            .clicked()
        {
            *status = match session.bake() {
                Ok(path) => format!("Baked to {}.", path.display()),
                Err(e) => e,
            };
        }
        if ui
            .button("Clear region")
            .on_hover_text("Re-reads the maps and offers to clear the edits they now cover")
            .clicked()
        {
            let (lo, hi) = region;
            match session.clear_offer(lo, hi) {
                Ok(offer) => {
                    mode.offer = Some(offer);
                    mode.stale = true;
                }
                Err(e) => *status = e,
            }
        }
    });
    if let Some(offer) = &mode.offer {
        let (within, beyond) = offer.counts();
        ui.label(format!(
            "{within} edited cell(s) here are within one step of the re-read maps, {beyond} are not."
        ));
        let mut chosen = None;
        ui.horizontal_wrapped(|ui| {
            for (m, label) in [
                (ClearMode::WithinOneStep, "Clear within one step"),
                (ClearMode::All, "Clear all"),
                (ClearMode::Rebase, "Rebase"),
            ] {
                if ui.button(label).clicked() {
                    chosen = Some(m);
                }
            }
            if ui.button("Cancel").clicked() {
                mode.offer = None;
                mode.stale = true;
            }
        });
        if let (Some(m), Some(offer)) = (chosen, mode.offer.take()) {
            session.apply_clear(offer, m);
            mode.stale = true;
            mode.preview_stale = true;
            *status =
                "Cleared on the re-read maps; save to write the files. Undo starts again here."
                    .to_string();
        }
    }
}

/// The left panel: the brush, the overlays and the file tools.
pub fn panel(
    ui: &mut egui::Ui,
    mode: &mut TerrainMode,
    places: &[(String, ChunkCoord)],
    status: &mut String,
) {
    ui.heading("Terrain");
    let region = mode.region();
    let mut jump_to = None;
    match &mode.session {
        Some(Ok(_)) => {}
        Some(Err(message)) => {
            ui.label(message.as_str());
            return;
        }
        None => return,
    }
    brush_controls(ui, mode);
    ui.toggle_value(&mut mode.preview.open, "3D preview");
    ui.separator();
    ui.label("Show");
    ui.horizontal(|ui| {
        for (overlay, label) in [
            (Overlay::Relief, "Relief"),
            (Overlay::Walkability, "Walkability"),
            (Overlay::Edits, "Edits"),
        ] {
            if ui
                .selectable_value(&mut mode.overlay, overlay, label)
                .changed()
            {
                mode.stale = true;
            }
        }
    });
    ui.separator();
    file_controls(ui, mode, region, status);
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Jump to chunk");
        ui.add(egui::DragValue::new(&mut mode.jump.0));
        ui.add(egui::DragValue::new(&mut mode.jump.1));
        if ui.button("Go").clicked() {
            jump_to = Some(ChunkCoord::new(mode.jump.0, mode.jump.1));
        }
    });
    if !places.is_empty() {
        egui::ComboBox::from_label("Jump to place")
            .selected_text("")
            .show_ui(ui, |ui| {
                for (name, chunk) in places {
                    if ui.selectable_label(false, name.as_str()).clicked() {
                        jump_to = Some(*chunk);
                    }
                }
            });
    }
    if let Some(Ok(session)) = &mode.session {
        ui.label(format!(
            "Edited chunks: {}. Seed {}.",
            session.sculptor.edits().chunks().count(),
            session.seed
        ));
    }
    if let Some(chunk) = jump_to {
        mode.look_at(chunk);
    }
}

/// The view: the picture, and the brush or pan under the pointer.
pub fn central(ui: &mut egui::Ui, mode: &mut TerrainMode) {
    if !matches!(mode.session, Some(Ok(_))) {
        return;
    }
    let side = ui.available_width().min(ui.available_height()).max(64.0);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click_and_drag());
    let pointer = response.interact_pointer_pos().or(response.hover_pos());
    // Panning with the right button, a cell at a time.
    if response.dragged_by(egui::PointerButton::Secondary) {
        let cells = response.drag_delta() / side * VIEW_CELLS as f32;
        let (dx, dy) = (
            -(cells.x / CHUNK_SIZE as f32).round() as i32,
            -(cells.y / CHUNK_SIZE as f32).round() as i32,
        );
        if dx != 0 || dy != 0 {
            mode.view = ChunkCoord::new(mode.view.x + dx, mode.view.y + dy);
            mode.stale = true;
        }
    }
    let painting = response.dragged_by(egui::PointerButton::Primary)
        || response.clicked_by(egui::PointerButton::Primary);
    if painting {
        if let Some(at) = pointer {
            let cell = cell_at(
                mode.view,
                (at.x - rect.left()) / side,
                (at.y - rect.top()) / side,
            );
            if mode.last_cell != Some(cell) {
                mode.brush_dab(cell);
                mode.last_cell = Some(cell);
            }
        }
    } else {
        mode.end_stroke();
    }
    let Some(Ok(session)) = &mut mode.session else {
        return;
    };
    if mode.stale || mode.texture.is_none() {
        let image = picture(session, mode.view, mode.overlay, mode.offer.as_ref());
        match &mut mode.texture {
            Some(texture) => texture.set(image, egui::TextureOptions::NEAREST),
            None => {
                mode.texture = Some(ui.ctx().load_texture(
                    "terrain_view",
                    image,
                    egui::TextureOptions::NEAREST,
                ));
            }
        }
        mode.stale = false;
    }
    if let Some(texture) = &mode.texture {
        let painter = ui.painter_at(rect);
        let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        painter.image(texture.id(), rect, whole, egui::Color32::WHITE);
        if let Some(at) = response.hover_pos() {
            let r = (mode.radius as f32 + 0.5) / VIEW_CELLS as f32 * side;
            painter.circle_stroke(at, r, egui::Stroke::new(1.0, egui::Color32::WHITE));
            let cell = cell_at(
                mode.view,
                (at.x - rect.left()) / side,
                (at.y - rect.top()) / side,
            );
            let height = session.sculptor.height(cell);
            let dh = session.sculptor.edits().height_delta(cell);
            response.on_hover_text(format!(
                "cell ({}, {}), chunk ({}, {}), height {height} steps, edit {dh:+}",
                cell.x,
                cell.y,
                cell.chunk().x,
                cell.chunk().y
            ));
        }
    }
}

/// The view's picture, a pixel a cell.
fn picture(
    session: &mut Session,
    view: ChunkCoord,
    overlay: Overlay,
    offer: Option<&ClearOffer>,
) -> egui::ColorImage {
    let mut pixels = vec![egui::Color32::BLACK; VIEW_CELLS * VIEW_CELLS];
    for cy in 0..VIEW_CHUNKS {
        for cx in 0..VIEW_CHUNKS {
            let coord = ChunkCoord::new(view.x + cx, view.y + cy);
            let edits = session.sculptor.edits().chunk(coord).cloned();
            let chunk = session.chunk(coord).clone();
            for y in 0..CHUNK_SIZE as u32 {
                for x in 0..CHUNK_SIZE as u32 {
                    let px = cx as usize * CHUNK_SIZE as usize + x as usize;
                    let py = cy as usize * CHUNK_SIZE as usize + y as usize;
                    let dh = edits.as_ref().and_then(|e| e.height_at(x as u8, y as u8));
                    let painted = edits
                        .as_ref()
                        .is_some_and(|e| e.biome_at(x as u8, y as u8).is_some());
                    pixels[py * VIEW_CELLS + px] = colour(&chunk, x, y, overlay, dh, painted);
                }
            }
        }
    }
    // The clear offer: green within one step, orange beyond.
    if let Some(offer) = offer {
        for left in &offer.leftovers {
            let dx = left.cell.x - view.origin().x;
            let dy = left.cell.y - view.origin().y;
            if (0..VIEW_CELLS as i32).contains(&dx) && (0..VIEW_CELLS as i32).contains(&dy) {
                pixels[dy as usize * VIEW_CELLS + dx as usize] = if left.steps.abs() <= 1 {
                    egui::Color32::from_rgb(80, 220, 120)
                } else {
                    egui::Color32::from_rgb(240, 150, 40)
                };
            }
        }
    }
    egui::ColorImage::new([VIEW_CELLS, VIEW_CELLS], pixels)
}

/// One cell's colour in an overlay.
fn colour(
    chunk: &Chunk,
    x: u32,
    y: u32,
    overlay: Overlay,
    dh: Option<i16>,
    painted: bool,
) -> egui::Color32 {
    let h = i32::from(chunk.height(x, y));
    let flags = chunk.flags(x, y);
    // Relief: bands of 8 steps, lit from the north-west by the step to the
    // cell up and to the left (inside the chunk).
    let up = if x > 0 && y > 0 {
        i32::from(chunk.height(x - 1, y - 1))
    } else {
        h
    };
    let light = ((h - up) * 24).clamp(-60, 60);
    let band = if h.rem_euclid(16) < 8 { 150 } else { 135 };
    let grey = (band + light).clamp(0, 255) as u8;
    let relief = if flags & WATER != 0 {
        egui::Color32::from_rgb(40, 70, 130)
    } else if flags & STAMP != 0 {
        egui::Color32::from_rgb(grey / 2 + 60, grey / 2 + 50, grey / 2 + 40)
    } else if flags & ROAD != 0 {
        egui::Color32::from_rgb(grey / 2 + 100, grey / 2 + 80, grey / 2 + 40)
    } else {
        egui::Color32::from_rgb(grey / 2 + 30, grey / 2 + 60, grey / 2 + 30)
    };
    let dim = |c: egui::Color32| egui::Color32::from_rgb(c.r() / 2, c.g() / 2, c.b() / 2);
    match overlay {
        Overlay::Relief => relief,
        Overlay::Walkability => {
            if flags & WATER != 0 {
                egui::Color32::from_rgb(40, 70, 160)
            } else if flags & varif_core::chunk::BLOCKED != 0 {
                egui::Color32::from_rgb(20, 20, 20)
            } else if flags & CLIFF != 0 {
                egui::Color32::from_rgb(210, 50, 40)
            } else if flags & RAMP != 0 {
                egui::Color32::from_rgb(220, 200, 60)
            } else {
                dim(relief)
            }
        }
        Overlay::Edits => match dh {
            Some(d) if d > 0 => {
                egui::Color32::from_rgb((100 + 30 * i32::from(d)).min(255) as u8, 40, 40)
            }
            Some(d) => egui::Color32::from_rgb(40, 40, (100 + 30 * i32::from(-d)).min(255) as u8),
            None if painted => egui::Color32::from_rgb(60, 200, 90),
            None => dim(relief),
        },
    }
}

/// The 3D preview window: the ground at the middle of the view, as
/// sculpted.
pub fn preview_window(ctx: &egui::Context, mode: &mut TerrainMode) {
    if !mode.preview.open {
        return;
    }
    let centre = mode
        .view
        .origin()
        .offset(VIEW_CELLS as i32 / 2, VIEW_CELLS as i32 / 2);
    let mut open = true;
    egui::Window::new("Ground preview")
        .open(&mut open)
        .default_width(520.0)
        .show(ctx, |ui| {
            let Some(Ok(session)) = &mut mode.session else {
                return;
            };
            mode.preview.controls(ui);
            ui.weak("The middle of the view, as sculpted (saved or not).");
            let force = std::mem::take(&mut mode.preview_stale);
            mode.preview.show(ui, centre, force, || {
                Some(CellGrid::around(centre, |c| session.chunk(c).clone()))
            });
        });
    if !open {
        mode.preview.open = false;
    }
}

/// Each place of the layout, by name, with the chunk at the middle of its
/// map cell, for "Jump to place".
pub fn place_chunks(names: &[String], spots: &[Option<(f32, f32)>]) -> Vec<(String, ChunkCoord)> {
    names
        .iter()
        .zip(spots)
        .filter_map(|(name, spot)| {
            spot.map(|(x, y)| {
                (
                    name.clone(),
                    map_cell_centre(MapCell::new(x as i32, y as i32)).chunk(),
                )
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::logic::ScratchDir;

    /// A copy of the game's world folder in a scratch folder, and a
    /// session on it.
    fn session() -> (Session, ScratchDir) {
        let scratch = crate::editor::logic::world_copy();
        let world = scratch.join("data").join("world");
        (Session::open(&world, 0).unwrap(), scratch)
    }

    fn sthepenhall() -> ChunkCoord {
        map_cell_centre(MapCell::new(1117, 1303)).chunk()
    }

    #[test]
    fn a_stroke_saves_to_files_and_undoing_it_removes_them() {
        let (mut s, _scratch) = session();
        let centre = sthepenhall().cell(4, 4).offset(-200, -200);
        s.sculptor.begin_stroke();
        s.dab(
            Dab {
                brush: Brush::Raise,
                centre,
                radius: 2,
                hardness: 256,
            },
            true,
        );
        s.sculptor.end_stroke();
        assert!(s.unsaved());
        assert!(s.save().unwrap().contains("1 chunk file(s) written"));
        let file = s
            .world_dir
            .join(EDITS_DIR)
            .join(format!("{}.ron", edits_file_stem(centre.chunk())));
        let reread = Session::open(&s.world_dir, 0).unwrap();
        assert_eq!(reread.saved, *s.sculptor.edits());
        assert!(file.exists());
        s.undo();
        assert!(s.save().unwrap().contains("1 removed"));
        assert!(!file.exists());
    }

    #[test]
    fn the_guard_keeps_road_and_stamp_cells() {
        let (mut s, _scratch) = session();
        // The chunk of Sthepenhall's gate holds town and road cells.
        let text = read_world_dir(&s.world_dir).unwrap();
        let file = parse_world_file(&text).unwrap();
        let coord = varif_core::gate_cell(&file, "sthepenhall", "falls")
            .unwrap()
            .chunk();
        let guarded: Vec<WorldCell> = (0..CHUNK_SIZE as u32)
            .flat_map(|y| (0..CHUNK_SIZE as u32).map(move |x| coord.cell(x, y)))
            .filter(|c| s.guarded(*c))
            .collect();
        let cell = *guarded
            .first()
            .expect("the gate's chunk has road and stamp cells");
        let raise = Dab {
            brush: Brush::Raise,
            centre: cell,
            radius: 0,
            hardness: 256,
        };
        s.dab(raise, true);
        assert_eq!(s.sculptor.edits().height_delta(cell), 0);
        s.dab(raise, false);
        assert_eq!(s.sculptor.edits().height_delta(cell), 1);
    }

    #[test]
    fn bake_writes_beside_the_data_folder_and_clear_reads_the_maps_again() {
        let (mut s, scratch) = session();
        let centre = sthepenhall().cell(0, 5).offset(-300, 0);
        let c = centre.chunk();
        // The towns' own ground is edits too.
        let others = |s: &Session| s.sculptor.edits().chunks().filter(|(at, _)| *at != c).count();
        let before = others(&s);
        s.dab(
            Dab {
                brush: Brush::Lower,
                centre,
                radius: 1,
                hardness: 256,
            },
            true,
        );
        let path = s.bake().unwrap();
        assert_eq!(path, scratch.join("exports").join("height_combined.png"));
        assert!(path.exists());
        // Nothing was re-exported, so each leftover is the edit itself.
        let offer = s.clear_offer(c, c).unwrap();
        assert_eq!(offer.counts(), (offer.leftovers.len(), 0));
        s.apply_clear(offer, ClearMode::WithinOneStep);
        assert!(s.sculptor.edits().chunk(c).is_none());
        assert_eq!(others(&s), before);
    }

    #[test]
    fn a_drag_on_the_view_is_one_stroke() {
        let (session, _scratch) = session();
        let before = session.sculptor.edits().clone();
        let mut mode = TerrainMode {
            session: Some(Ok(session)),
            edit_protected: true,
            ..Default::default()
        };
        mode.look_at(sthepenhall());
        let ctx = egui::Context::default();
        let mut time = 0.0;
        let mut frame = |mode: &mut TerrainMode, events: Vec<egui::Event>| {
            time += 0.1;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 900.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut status = String::new();
            let mut output = ctx.run_ui(input, |ui| {
                panel(ui, mode, &[], &mut status);
                central(ui, mode);
            });
            output.textures_delta.clear();
        };
        let press = |at, pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut mode, Vec::new());
        let (a, b) = (egui::pos2(300.0, 600.0), egui::pos2(340.0, 620.0));
        frame(
            &mut mode,
            vec![egui::Event::PointerMoved(a), press(a, true)],
        );
        frame(&mut mode, vec![egui::Event::PointerMoved(b)]);
        frame(&mut mode, vec![press(b, false)]);
        frame(&mut mode, Vec::new());
        let Some(Ok(session)) = &mut mode.session else {
            panic!("the session is open");
        };
        assert!(session.unsaved());
        assert!(!session.undo().is_empty());
        assert!(*session.sculptor.edits() == before);
    }

    #[test]
    fn the_view_maps_points_to_cells() {
        let view = ChunkCoord::new(10, -3);
        assert_eq!(cell_at(view, 0.0, 0.0), view.origin());
        assert_eq!(cell_at(view, 1.0, 1.0), view.origin().offset(255, 255));
        assert_eq!(cell_at(view, 0.5, 0.25), view.origin().offset(128, 64));
    }
}
