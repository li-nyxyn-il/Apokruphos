//! The editor's 3D ground preview (Pixel Vista roadmap step 69): the
//! generated ground around a spot, with its roads and town stamps, drawn as
//! a small oblique 3D picture in a window.
//!
//! World mode shows the ground around the picked road point, town or place,
//! built from the world as it is being edited (saved or not), so bending a
//! road or switching a town between terraced and draped shows on the ground
//! at once. Terrain mode shows the ground around the middle of its view as
//! it is sculpted.
//!
//! The picture is drawn on the CPU, a cell at a time from the back to the
//! front, so it needs no GPU pass in the editor and can be tested: each
//! cell is a small diamond at its height, with its two front faces dropping
//! to the cells in front. It is a preview, not the game's Pixel Vista look;
//! the game's 3D view (`--view 3d`) stands on the same ground.

use std::path::Path;

use bevy_egui::egui;
use varif_core::{
    map_cell_centre, Chunk, ChunkCoord, MapCell, TerrainEdits, WorldCell, WorldFile, WorldGen,
    WorldMaps, CHUNK_SIZE, CLIFF, EDITS_DIR, ROAD, STAIRS, STAMP, WATER,
};

use super::world_map;
use super::world_mode::WorldMode;

/// Chunks along each side of the preview.
pub const PREVIEW_CHUNKS: i32 = 4;

/// The heights and flags of a square of cells, from the north-west.
pub struct CellGrid {
    pub side: usize,
    pub heights: Vec<i16>,
    pub flags: Vec<u8>,
}

impl CellGrid {
    /// The `PREVIEW_CHUNKS` square of chunks centred on `centre`, from
    /// `chunk_of`.
    pub fn around(centre: WorldCell, mut chunk_of: impl FnMut(ChunkCoord) -> Chunk) -> CellGrid {
        let c = centre.chunk();
        let first = ChunkCoord::new(c.x - PREVIEW_CHUNKS / 2, c.y - PREVIEW_CHUNKS / 2);
        let size = CHUNK_SIZE as usize;
        let side = PREVIEW_CHUNKS as usize * size;
        let mut grid = CellGrid {
            side,
            heights: vec![0; side * side],
            flags: vec![0; side * side],
        };
        for cy in 0..PREVIEW_CHUNKS {
            for cx in 0..PREVIEW_CHUNKS {
                let chunk = chunk_of(ChunkCoord::new(first.x + cx, first.y + cy));
                for y in 0..size {
                    for x in 0..size {
                        let i = (cy as usize * size + y) * side + cx as usize * size + x;
                        grid.heights[i] = chunk.height(x as u32, y as u32);
                        grid.flags[i] = chunk.flags(x as u32, y as u32);
                    }
                }
            }
        }
        grid
    }

    /// The cell `(x, y)` seen turned by `rotation` quarter turns.
    fn at(&self, rotation: u8, x: usize, y: usize) -> usize {
        let n = self.side - 1;
        let (x, y) = match rotation % 4 {
            0 => (x, y),
            1 => (y, n - x),
            2 => (n - x, n - y),
            _ => (n - y, x),
        };
        y * self.side + x
    }
}

/// The oblique picture of `grid`, turned by `rotation` quarter turns, with
/// `lift` pixels a height step.
pub fn render(grid: &CellGrid, rotation: u8, lift: i32) -> egui::ColorImage {
    let n = grid.side;
    let lowest = grid.heights.iter().copied().min().unwrap_or(0) as i32;
    let highest = grid.heights.iter().copied().max().unwrap_or(0) as i32;
    let width = 4 * n + 4;
    let height = 2 * n + ((highest - lowest) * lift) as usize + 6;
    let mut pixels = vec![egui::Color32::from_rgb(24, 22, 30); width * height];
    let mut put = |x: i32, y: i32, colour: egui::Color32| {
        if x >= 0 && y >= 0 && (x as usize) < width && (y as usize) < height {
            pixels[y as usize * width + x as usize] = colour;
        }
    };
    let shade = |c: egui::Color32, k: u32| {
        egui::Color32::from_rgb(
            (u32::from(c.r()) * k / 10) as u8,
            (u32::from(c.g()) * k / 10) as u8,
            (u32::from(c.b()) * k / 10) as u8,
        )
    };
    // Back to front: the viewer looks from the south-east of the turned grid.
    for sum in 0..(2 * n - 1) {
        for x in sum.saturating_sub(n - 1)..=sum.min(n - 1) {
            let y = sum - x;
            let i = grid.at(rotation, x, y);
            let h = i32::from(grid.heights[i]);
            let flags = grid.flags[i];
            let top = cell_colour(h, flags);
            let behind = if x > 0 && y > 0 {
                i32::from(grid.heights[grid.at(rotation, x - 1, y - 1)])
            } else {
                h
            };
            let top = shade(
                top,
                (10 + (h - behind).clamp(-3, 3)).clamp(6, 12) as u32 * 10 / 12,
            );
            let px = 2 * (x as i32 - y as i32) + 2 * n as i32 + 2;
            let py = (x + y) as i32 + (highest - h) * lift + 2;
            // The top: a diamond two rows high.
            for dx in -1..=0 {
                put(px + dx, py, top);
            }
            for dx in -2..=1 {
                put(px + dx, py + 1, top);
            }
            // The two front faces, down to the cell in front of each.
            let front = |fx: usize, fy: usize| {
                if fx < n && fy < n {
                    i32::from(grid.heights[grid.at(rotation, fx, fy)])
                } else {
                    lowest
                }
            };
            let side = shade(cell_colour(h, flags & !ROAD), 7);
            let left_drop = (h - front(x, y + 1)).max(0) * lift;
            let right_drop = (h - front(x + 1, y)).max(0) * lift;
            for dy in 0..left_drop {
                put(px - 2, py + 2 + dy, side);
                put(px - 1, py + 2 + dy, side);
            }
            let side = shade(side, 8);
            for dy in 0..right_drop {
                put(px, py + 2 + dy, side);
                put(px + 1, py + 2 + dy, side);
            }
        }
    }
    egui::ColorImage::new([width, height], pixels)
}

/// A cell's colour by what it is: water, road, town, cliff or ground (in
/// bands of 8 steps, so slopes read).
fn cell_colour(h: i32, flags: u8) -> egui::Color32 {
    if flags & WATER != 0 {
        egui::Color32::from_rgb(52, 92, 160)
    } else if flags & ROAD != 0 {
        egui::Color32::from_rgb(196, 160, 100)
    } else if flags & (STAMP | STAIRS) != 0 {
        egui::Color32::from_rgb(170, 160, 150)
    } else if flags & CLIFF != 0 {
        egui::Color32::from_rgb(130, 120, 110)
    } else if h.rem_euclid(16) < 8 {
        egui::Color32::from_rgb(110, 150, 80)
    } else {
        egui::Color32::from_rgb(96, 136, 72)
    }
}

/// The preview window's own state.
pub struct GroundPreview {
    pub open: bool,
    pub rotation: u8,
    pub lift: i32,
    /// The world folder's maps with their edits, read the first time.
    maps: Option<Result<WorldMaps, String>>,
    /// The ground of the world last built, and that world.
    gen: Option<(WorldFile, WorldGen)>,
    /// What the picture was drawn for: the spot, the turn and the lift.
    drawn: Option<(WorldCell, u8, i32)>,
    texture: Option<egui::TextureHandle>,
}

impl Default for GroundPreview {
    fn default() -> Self {
        GroundPreview {
            open: false,
            rotation: 0,
            lift: 2,
            maps: None,
            gen: None,
            drawn: None,
            texture: None,
        }
    }
}

impl GroundPreview {
    /// Builds the ground of `world` on the world folder's maps for `seed`,
    /// again only when the world has changed. Returns whether it changed.
    pub fn rebuild(
        &mut self,
        world_dir: &Path,
        world: &WorldFile,
        seed: u64,
    ) -> Result<bool, String> {
        let maps = self
            .maps
            .get_or_insert_with(|| read_maps(world_dir))
            .as_ref()
            .map_err(Clone::clone)?;
        if self.gen.as_ref().is_some_and(|(built, _)| built == world) {
            return Ok(false);
        }
        self.gen = Some((world.clone(), WorldGen::new(seed, world, maps.clone())));
        self.drawn = None;
        Ok(true)
    }

    /// The cells around `centre` on the ground last built.
    pub fn cells(&self, centre: WorldCell) -> Option<CellGrid> {
        let (_, gen) = self.gen.as_ref()?;
        Some(CellGrid::around(centre, |c| gen.chunk(c)))
    }

    /// Draws `grid` into the window's texture when the spot, the turn or
    /// the lift changed, or `force` says the ground did.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        centre: WorldCell,
        force: bool,
        grid: impl FnOnce() -> Option<CellGrid>,
    ) {
        let key = (centre, self.rotation, self.lift);
        if force || self.drawn != Some(key) || self.texture.is_none() {
            if let Some(grid) = grid() {
                let image = render(&grid, self.rotation, self.lift);
                match &mut self.texture {
                    Some(texture) => texture.set(image, egui::TextureOptions::NEAREST),
                    None => {
                        self.texture = Some(ui.ctx().load_texture(
                            "ground_preview",
                            image,
                            egui::TextureOptions::NEAREST,
                        ))
                    }
                }
                self.drawn = Some(key);
            }
        }
        if let Some(texture) = &self.texture {
            let size = texture.size_vec2();
            let scale = (ui.available_width() / size.x).clamp(0.5, 2.0);
            ui.image((texture.id(), size * scale));
        }
    }

    /// The turn and lift controls.
    pub fn controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button("Turn ⟲").clicked() {
                self.rotation = (self.rotation + 3) % 4;
            }
            if ui.button("Turn ⟳").clicked() {
                self.rotation = (self.rotation + 1) % 4;
            }
            ui.add(egui::Slider::new(&mut self.lift, 1..=4).text("Height ×"));
        });
    }
}

fn read_maps(world_dir: &Path) -> Result<WorldMaps, String> {
    let maps = WorldMaps::read(&world_dir.join("maps")).map_err(|e| format!("world/maps: {e}"))?;
    let edits = TerrainEdits::read(&world_dir.join(EDITS_DIR), &maps.table)
        .map_err(|e| format!("world/{EDITS_DIR}: {e}"))?;
    Ok(maps.with_edits(edits))
}

/// Where World mode's preview looks: the picked road point, else the
/// picked place's town grid, else the picked place's spot on the map.
pub fn world_focus(world: &WorldMode) -> Option<WorldCell> {
    let file = world.doc.world();
    if let Some((road, point)) = world.map.point {
        if let Some(&(x, y)) = file.roads.get(road).and_then(|r| r.shape.get(point)) {
            return Some(map_cell_centre(MapCell::new(x, y)));
        }
    }
    let place = file.places.get(world.place?)?;
    if let Some(grid) = file.towns.iter().find(|t| t.place == place.key) {
        let o = grid.origin_cell();
        return Some(o.offset(grid.width() as i32 / 2, grid.depth() as i32 / 2));
    }
    let spot = world_map::spots(world)
        .get(world.place?)
        .copied()
        .flatten()?;
    Some(map_cell_centre(MapCell::new(spot.0 as i32, spot.1 as i32)))
}

/// World mode's preview window.
pub fn world_window(ctx: &egui::Context, world: &mut WorldMode) {
    let seed = world.doc.world().start.seed;
    if !world.preview.open {
        return;
    }
    let focus = world_focus(world);
    let mut open = true;
    egui::Window::new("Ground preview")
        .open(&mut open)
        .default_width(520.0)
        .show(ctx, |ui| {
            let Some(dir) = world.dir.clone() else {
                ui.label("The preview needs the editor opened on a world folder (data/world).");
                return;
            };
            let changed = match world.preview.rebuild(&dir, world.doc.world(), seed) {
                Ok(changed) => changed,
                Err(message) => {
                    ui.label(message);
                    return;
                }
            };
            world.preview.controls(ui);
            let Some(centre) = focus else {
                ui.label(
                    "Pick a place, or a point of a picked road's shape, to see the ground there.",
                );
                return;
            };
            ui.weak(format!(
                "Around cell ({}, {}), as edited (saved or not).",
                centre.x, centre.y
            ));
            let preview = &mut world.preview;
            let grid = preview.cells(centre);
            preview.show(ui, centre, changed, || grid);
        });
    if !open {
        world.preview.open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 64 x 64 grid of flat ground with one cell raised 10 steps.
    fn grid() -> CellGrid {
        let mut heights = vec![10i16; 64 * 64];
        heights[5 * 64 + 7] = 20;
        CellGrid {
            side: 64,
            heights,
            flags: vec![0; 64 * 64],
        }
    }

    #[test]
    fn switching_a_town_to_draped_shows_on_the_ground() {
        use crate::editor::world_doc::WorldDoc;
        use varif_core::{parse_world_file, read_world_dir, StampMode};
        let scratch = crate::editor::logic::world_copy();
        let dir = scratch.join("data").join("world");
        let mut doc = WorldDoc::new(parse_world_file(&read_world_dir(&dir).unwrap()).unwrap());
        let mut preview = GroundPreview::default();
        let seed = doc.world().start.seed;
        assert_eq!(preview.rebuild(&dir, doc.world(), seed), Ok(true));
        assert_eq!(preview.rebuild(&dir, doc.world(), seed), Ok(false));
        let town = doc.town_of("yhlgrym").unwrap();
        let grid = doc.world().towns[town].clone();
        let centre = grid
            .origin_cell()
            .offset(grid.width() as i32 / 2, grid.depth() as i32 / 2);
        let before = preview.cells(centre).unwrap().heights;
        let mut after = grid.clone();
        after.stamp = StampMode::Draped;
        doc.set_town(town, after).unwrap();
        assert_eq!(preview.rebuild(&dir, doc.world(), seed), Ok(true));
        assert_ne!(preview.cells(centre).unwrap().heights, before);
    }

    #[test]
    fn the_picture_is_sized_by_the_ground_and_turns() {
        let g = grid();
        let flat = render(&g, 0, 2);
        // 4 px a cell across; 2 rows a cell down, plus the 10 steps of the
        // raised cell at 2 px a step.
        assert_eq!(flat.size, [4 * 64 + 4, 2 * 64 + 20 + 6]);
        let turned = render(&g, 1, 2);
        assert_eq!(turned.size, flat.size);
        assert_ne!(turned.pixels, flat.pixels);
        assert_eq!(render(&g, 4, 2).pixels, flat.pixels);
    }
}
