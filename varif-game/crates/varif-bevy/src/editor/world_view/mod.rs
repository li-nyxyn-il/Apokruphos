//! World view: flying over the real ground, from the whole map down to one
//! chunk, and working on it where it lies.
//!
//! - **The ground** is the generator's own, with the terrain edits, roads and
//!   towns on it, drawn in tiles that get finer as the view closes in
//!   ([`tiles`]). The Detail setting says how fine, and so how much the
//!   graphics card is given to draw.
//! - **Getting about:** drag to move, right-drag to turn and tip, the wheel to
//!   close in on what is under the pointer. "Go to" finds a place, a road, a
//!   chunk or a cell by name or number.
//! - **Tools** work on the ground under the pointer. Terrain and Paint biome
//!   are Terrain mode's brushes, on the same ground and with the same undo
//!   and files. Roads ([`roads`]), Rivers and Lakes ([`water`]) and Towns
//!   ([`towns`]) change the world file, as World mode does, with its undo and files.
//!
//! [`camera`] is the arithmetic of the view, [`scene`] draws the picture and
//! [`marks`] what is drawn over it.

mod camera;
mod marks;
mod painted;
mod roads;
pub mod scene;
mod tiles;
mod towns;
mod water;

use bevy::math::{DVec2, UVec2};
use bevy_egui::egui;
use varif_core::{Brush, ChunkCoord, WorldCell, CHUNK_SIZE};

use super::terrain_mode::{self, Session, TerrainMode};
use super::world_mode::{WorldAction, WorldMode};
use camera::{cell_point, cell_under, world_size, ViewCamera, CELL};
pub use tiles::CLOSE_LEVEL;
use tiles::{Detail, Look, TOP_LEVEL};

/// Metres to a mile.
const MILE: f64 = 1609.344;

/// What a drag with the left button does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    /// Moves the view.
    #[default]
    Move,
    /// Sculpts the ground, or paints its biome, with Terrain mode's brush.
    Brush,
    /// Plants and moves the nodes of roads.
    Roads,
    /// Plants and moves the nodes of rivers.
    Rivers,
    /// Fills hollows, and draws and moves the shores of lakes.
    Lakes,
    /// Builds towns.
    Towns,
}

/// Where the view looks, what it shows and what is in the hand.
pub struct WorldView {
    pub camera: ViewCamera,
    /// The camera the picture on the screen was drawn from, a frame behind
    /// [`WorldView::camera`]. What is drawn over the picture, and what is
    /// under the pointer, go by this one.
    drawn: ViewCamera,
    drawn_tall: f64,
    /// The picture's size in the screen's own pixels.
    size: UVec2,
    texture: Option<egui::TextureId>,
    pub detail: Detail,
    pub look: Look,
    /// How many times over heights are drawn; `None` picks by how far off the
    /// ground is.
    tall_by_hand: Option<f64>,
    pub tool: Tool,
    /// The tool as of the last frame, to let go of one that is put down.
    worked_with: Tool,
    pub roads: roads::RoadTool,
    pub water: water::WaterTool,
    pub towns: towns::TownTool,
    show: Show,
    /// What is typed into "Go to".
    find: String,
    /// The world point under the pointer.
    pub hover: Option<DVec2>,
    /// The same where a building is in the way, for the Towns tool.
    roof: Option<DVec2>,
    /// When the held brush last dabbed, in the interface's seconds, and where.
    dabbed: Option<(f64, WorldCell)>,
    marks: marks::Marks,
    /// How the picture is made up, for the panel: the finest level drawn, the
    /// tiles, and those still being made.
    finest: u8,
    tiles: usize,
    waiting: usize,
    /// False until the view first opens on the whole map.
    placed: bool,
}

/// What is drawn over the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Show {
    places: bool,
    roads: bool,
    rivers: bool,
    towns: bool,
    chunks: bool,
}

impl Default for WorldView {
    fn default() -> WorldView {
        WorldView {
            camera: ViewCamera::default(),
            drawn: ViewCamera::default(),
            drawn_tall: 1.0,
            size: UVec2::ZERO,
            texture: None,
            detail: Detail::default(),
            look: Look::default(),
            tall_by_hand: None,
            tool: Tool::default(),
            worked_with: Tool::default(),
            roads: roads::RoadTool::default(),
            water: water::WaterTool::default(),
            towns: towns::TownTool::default(),
            show: Show {
                places: true,
                roads: true,
                rivers: true,
                towns: true,
                chunks: true,
            },
            find: String::new(),
            hover: None,
            roof: None,
            dabbed: None,
            marks: marks::Marks::default(),
            finest: 0,
            tiles: 0,
            waiting: 0,
            placed: false,
        }
    }
}

/// The level whose cells are about a pixel wide from this camera.
fn level_for(camera: &ViewCamera) -> u8 {
    let cells = camera.metres_per_pixel(camera.distance, 1000.0) / CELL;
    (cells.max(1.0).log2().round() as u8).min(TOP_LEVEL)
}

impl WorldView {
    /// How many times over heights are drawn: true to life near the ground,
    /// and more from far off, where the highest mountains are a thousandth of
    /// the view.
    fn tall(&self) -> f64 {
        self.tall_by_hand
            .unwrap_or_else(|| (self.camera.across() / 60_000.0).sqrt().clamp(1.0, 6.0))
    }

    /// Looks at a point from where the view is `across` metres from side to
    /// side.
    pub fn look_at(&mut self, point: DVec2, across: f64) {
        self.camera.focus = point;
        self.camera.set_across(across);
    }

    fn whole_world(&mut self) {
        let size = world_size();
        self.camera.pitch = std::f64::consts::FRAC_PI_2;
        self.camera.yaw = 0.0;
        self.camera.focus = size / 2.0;
        self.camera
            .set_across((size.x * 1.05).max(size.y * 1.05 * self.camera.aspect));
    }
}

/// Somewhere "Go to" can go: its name, the point, and how wide a view holds
/// it.
#[derive(Clone, Debug, PartialEq)]
struct Goal {
    name: String,
    point: DVec2,
    across: f64,
}

/// What `text` may mean: places and roads whose names hold it, or a chunk or
/// a cell by its two numbers.
fn goals(text: &str, session: &Session, places: &[marks::PlaceMark]) -> Vec<Goal> {
    let text = text.trim().to_lowercase();
    if text.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    let numbers: Vec<i32> = text
        .split(|c: char| !c.is_ascii_digit() && c != '-')
        .filter_map(|part| part.parse().ok())
        .collect();
    if let [x, y] = numbers[..] {
        let chunk = ChunkCoord::new(x, y);
        let (cells, _) = tiles::map_cells();
        if !text.starts_with("cell") && x < cells / CHUNK_SIZE {
            found.push(Goal {
                name: format!("Chunk {x}, {y}"),
                point: cell_point(chunk.cell(16, 16)),
                across: 200.0,
            });
        }
        if !text.starts_with("chunk") {
            found.push(Goal {
                name: format!("Cell {x}, {y}"),
                point: cell_point(WorldCell::new(x, y)),
                across: 200.0,
            });
        }
        return found;
    }
    found.extend(
        places
            .iter()
            .filter(|place| place.name.to_lowercase().contains(&text) || place.key.contains(&text))
            .map(|place| Goal {
                name: place.name.clone(),
                point: place.point,
                across: place.across,
            }),
    );
    let name_of = |key: &str| {
        places
            .iter()
            .find(|place| place.key == key)
            .map_or(key.to_string(), |place| place.name.clone())
    };
    for line in session.roads.lines() {
        let name = format!("Road: {} to {}", name_of(&line.from), name_of(&line.to));
        if !name.to_lowercase().contains(&text) {
            continue;
        }
        let points = line.points.iter().map(|&cell| cell_point(cell));
        let low = points.clone().fold(DVec2::MAX, DVec2::min);
        let high = points.fold(DVec2::MIN, DVec2::max);
        found.push(Goal {
            name,
            point: (low + high) / 2.0,
            across: ((high - low).max_element() * 1.6).max(1000.0),
        });
    }
    found
}

/// The left panel: the tools, what is shown, and getting about.
pub fn panel(
    ui: &mut egui::Ui,
    view: &mut WorldView,
    terrain: &mut TerrainMode,
    world: &mut WorldMode,
    status: &mut String,
    actions: &mut Vec<WorldAction>,
) {
    ui.heading("World view");
    match &terrain.session {
        Some(Err(message)) => {
            ui.label(message.as_str());
            return;
        }
        None => return,
        Some(Ok(_)) => {}
    }
    egui::ScrollArea::vertical().show(ui, |ui| {
        go_to(ui, view, terrain, world);
        ui.separator();
        ui.label("Tool");
        ui.horizontal_wrapped(|ui| {
            for (tool, label) in [
                (Tool::Move, "Move"),
                (Tool::Brush, "Terrain and biomes"),
                (Tool::Roads, "Roads"),
                (Tool::Rivers, "Rivers"),
                (Tool::Lakes, "Lakes"),
                (Tool::Towns, "Towns"),
            ] {
                ui.selectable_value(&mut view.tool, tool, label);
            }
        });
        match view.tool {
            Tool::Move => {
                ui.weak(
                    "Drag to move, right-drag to turn and tip, wheel to zoom. \
                     W A S D and Q E work too. Double-click to close in.",
                );
            }
            Tool::Brush => {
                terrain_mode::brush_controls(ui, terrain);
                ui.weak("Drag with the middle button to move.");
                ui.separator();
                let region = view.chunks_in_view();
                terrain_mode::file_controls(ui, terrain, region, status);
            }
            Tool::Rivers | Tool::Lakes => {
                let lakes = view.tool == Tool::Lakes;
                let go = view.water.panel(ui, lakes, world, status, actions);
                if let Some((point, across)) = go {
                    view.look_at(point, across);
                }
            }
            Tool::Towns => {
                if let Some(Ok(session)) = &terrain.session {
                    let go = view.towns.panel(ui, world, session, status, actions);
                    if let Some((point, across)) = go {
                        view.look_at(point, across);
                        view.camera.pitch = view.camera.pitch.min(1.0);
                    }
                }
            }
            Tool::Roads => {
                if let Some(Ok(session)) = &terrain.session {
                    let go = view.roads.panel(ui, world, session, status, actions);
                    if let Some((point, across)) = go {
                        view.look_at(point, across);
                    }
                }
            }
        }
        ui.separator();
        shown(ui, view);
    });
}

fn go_to(ui: &mut egui::Ui, view: &mut WorldView, terrain: &TerrainMode, world: &WorldMode) {
    let Some(Ok(session)) = &terrain.session else {
        return;
    };
    ui.label("Go to");
    let typed = ui.add(
        egui::TextEdit::singleline(&mut view.find)
            .hint_text("a place, a road, or a chunk like 25973 30300"),
    );
    let found = if view.find.trim().is_empty() {
        Vec::new()
    } else {
        goals(&view.find, session, &marks::place_marks(world, session))
    };
    let entered = typed.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
    let mut gone = found.first().filter(|_| entered).cloned();
    for goal in found.iter().take(8) {
        if ui.button(&goal.name).clicked() {
            gone = Some(goal.clone());
        }
    }
    if found.len() > 8 {
        ui.weak(format!("and {} more", found.len() - 8));
    }
    if let Some(goal) = gone {
        view.look_at(goal.point, goal.across);
        view.camera.pitch = view.camera.pitch.min(1.0);
        view.find.clear();
    }
    ui.horizontal_wrapped(|ui| {
        if ui.button("Whole world").clicked() {
            view.whole_world();
        }
        for (label, miles) in [
            ("1000 mi", 1000.0),
            ("100 mi", 100.0),
            ("10 mi", 10.0),
            ("1 mi", 1.0),
            ("Chunk", 0.08),
        ] {
            if ui
                .button(label)
                .on_hover_text("How much of the world the view is across")
                .clicked()
            {
                view.camera.set_across(miles * MILE);
            }
        }
    });
}

fn shown(ui: &mut egui::Ui, view: &mut WorldView) {
    ui.label("Colours");
    ui.horizontal_wrapped(|ui| {
        for look in Look::ALL {
            ui.selectable_value(&mut view.look, look, look.label());
        }
    });
    ui.label("Show");
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut view.show.places, "Places");
        ui.checkbox(&mut view.show.roads, "Roads");
        ui.checkbox(&mut view.show.rivers, "Rivers");
        ui.checkbox(&mut view.show.towns, "Town edges");
        ui.checkbox(&mut view.show.chunks, "Chunk grid");
    });
    ui.label("Detail");
    ui.horizontal_wrapped(|ui| {
        for detail in Detail::ALL {
            ui.selectable_value(&mut view.detail, detail, detail.label());
        }
    });
    let mut auto = view.tall_by_hand.is_none();
    let now = view.tall();
    if ui
        .checkbox(&mut auto, "Raise heights from far off")
        .changed()
    {
        view.tall_by_hand = (!auto).then_some(now);
    }
    if let Some(tall) = &mut view.tall_by_hand {
        ui.add(egui::Slider::new(tall, 1.0..=20.0).text("Height, times over"));
    }
    ui.weak(format!(
        "{:.0} thousand triangles in {} pieces, a point of ground every {}.{}",
        view.tiles as f64 * 8.448,
        view.tiles,
        length(CELL * f64::from(1 << view.finest)),
        if view.waiting > 0 {
            " Making finer ground\u{2026}"
        } else {
            ""
        }
    ));
}

/// A length for people: metres, or miles from a mile up.
fn length(metres: f64) -> String {
    let miles = metres / MILE;
    if metres < 1000.0 {
        format!("{metres:.0} m")
    } else if miles < 10.0 {
        format!("{miles:.1} miles")
    } else {
        format!("{miles:.0} miles")
    }
}

impl WorldView {
    /// The chunks in view, first and last: those under the picture's corners,
    /// or out to the map's edge where a corner is sky.
    fn chunks_in_view(&self) -> (ChunkCoord, ChunkCoord) {
        let flat = |_: DVec2| self.drawn.ground;
        let hits: Vec<Option<DVec2>> = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
            .map(|at| self.drawn.pick(DVec2::from(at), flat, self.drawn.ground))
            .into();
        let size = world_size();
        let (mut low, mut high) = (size, DVec2::ZERO);
        for hit in hits {
            match hit {
                Some(at) => (low, high) = (low.min(at), high.max(at)),
                None => (low, high) = (DVec2::ZERO, size),
            }
        }
        let on_map = |at: DVec2| cell_under(at.clamp(DVec2::ZERO, size)).chunk();
        (on_map(low), on_map(high))
    }
}

/// The view: the picture, what is drawn over it, and what the pointer does.
pub fn central(
    ui: &mut egui::Ui,
    view: &mut WorldView,
    terrain: &mut TerrainMode,
    world: &mut WorldMode,
    status: &mut String,
    actions: &mut Vec<WorldAction>,
) {
    if !matches!(terrain.session, Some(Ok(_))) {
        return;
    }
    let (rect, response) =
        ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
    let scale = ui.ctx().pixels_per_point();
    let size = rect.size() * scale;
    view.size = UVec2::new(size.x.max(16.0) as u32, size.y.max(16.0) as u32);
    view.camera.aspect = f64::from(view.size.x) / f64::from(view.size.y);
    if !view.placed {
        view.placed = true;
        view.whole_world();
    }

    // Under the pointer, on the ground as it is drawn.
    let share = |at: egui::Pos2| {
        DVec2::new(
            f64::from((at.x - rect.left()) / rect.width()),
            f64::from((at.y - rect.top()) / rect.height()),
        )
    };
    let pointer = response
        .interact_pointer_pos()
        .or(response.hover_pos())
        .filter(|at| rect.contains(*at));
    if let Some(Ok(session)) = &terrain.session {
        let ground = session.ground();
        let (level, tall) = (level_for(&view.drawn), view.drawn_tall);
        view.hover = pointer.and_then(|at| {
            view.drawn.pick(
                share(at),
                |p| f64::from(ground.metres(cell_under(p), level)).max(0.0) * tall,
                HIGHEST * tall,
            )
        });
        let built = |p: DVec2| {
            let cell = cell_under(p);
            let rises = tiles::rises(&ground, cell);
            f64::from(ground.metres(cell, level).max(0.0) + rises) * tall
        };
        view.roof = pointer
            .filter(|_| view.tool == Tool::Towns)
            .and_then(|at| view.drawn.pick(share(at), built, HIGHEST * tall));
    }

    if view.tool != Tool::Roads {
        view.roads.put_down();
    }
    if view.worked_with != view.tool {
        view.worked_with = view.tool;
        view.water.put_down();
        view.towns.put_down();
    }
    let held = match (view.tool, &terrain.session) {
        (Tool::Rivers | Tool::Lakes, Some(Ok(session))) => {
            let mut tool = std::mem::take(&mut view.water);
            let lakes = view.tool == Tool::Lakes;
            tool.keys(ui, world, session, status);
            let held = tool.point(view, lakes, world, session, &response, status);
            tool.keep_up(world, session, status);
            view.water = tool;
            held
        }
        (Tool::Towns, Some(Ok(session))) => {
            let mut tool = std::mem::take(&mut view.towns);
            tool.keys(ui, world, session, status, actions);
            let held = tool.point(view, world, session, &response, status);
            view.towns = tool;
            held
        }
        (Tool::Roads, Some(Ok(session))) => {
            let mut tool = std::mem::take(&mut view.roads);
            tool.keys(ui);
            let held = tool.point(view, world, session, &response, status);
            tool.keep_up(world, session, status);
            view.roads = tool;
            held
        }
        _ => false,
    };
    get_about(ui, view, &response, share, held);
    if view.tool == Tool::Brush {
        brush(ui, view, terrain, &response);
    } else {
        terrain.end_stroke();
    }

    let painter = ui.painter_at(rect);
    match view.texture {
        Some(texture) => {
            let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(texture, rect, whole, egui::Color32::WHITE);
        }
        None => return,
    }
    if let Some(Ok(session)) = &terrain.session {
        let reach = (view.tool == Tool::Brush).then_some(terrain.radius);
        marks::paint(&painter, rect, view, session, world, reach);
    }
}

/// Above the highest ground there is, in metres.
const HIGHEST: f64 = 12_000.0;

/// Moves the camera with the pointer and the keys.
fn get_about(
    ui: &egui::Ui,
    view: &mut WorldView,
    response: &egui::Response,
    share: impl Fn(egui::Pos2) -> DVec2,
    held: bool,
) {
    let moving = response.dragged_by(egui::PointerButton::Middle)
        || (view.tool != Tool::Brush && !held && response.dragged_by(egui::PointerButton::Primary));
    if let (true, Some(at)) = (moving, response.interact_pointer_pos()) {
        view.camera
            .drag(share(at - response.drag_delta()), share(at));
    }
    if response.dragged_by(egui::PointerButton::Secondary) {
        let by = response.drag_delta();
        view.camera
            .turn(f64::from(by.x) * 0.005, f64::from(by.y) * 0.005);
    }
    if response.hovered() {
        let (wheel, pinch) = ui.input(|input| (input.smooth_scroll_delta().y, input.zoom_delta()));
        let factor = (-f64::from(wheel) * 0.004).exp() / f64::from(pinch);
        if (factor - 1.0).abs() > 1e-6 {
            view.camera.zoom(factor, view.hover);
        }
    }
    if let (true, Tool::Move, Some(at)) = (response.double_clicked(), view.tool, view.hover) {
        view.look_at(at, view.camera.across() / 4.0);
    }
    if ui.ctx().egui_wants_keyboard_input() {
        return;
    }
    let (keys, step, fast) = ui.input(|input| {
        let down = |key| f64::from(u8::from(input.key_down(key)));
        // Ctrl and S together are for saving, not for backing off.
        let free = f64::from(u8::from(!input.modifiers.command));
        (
            [
                down(egui::Key::D) - down(egui::Key::A),
                down(egui::Key::W) - down(egui::Key::S),
                down(egui::Key::E) - down(egui::Key::Q),
            ]
            .map(|key| key * free),
            f64::from(input.stable_dt.min(0.1)),
            input.modifiers.shift,
        )
    });
    let step = if fast { step * 3.0 } else { step };
    if keys[0] != 0.0 || keys[1] != 0.0 {
        view.camera
            .slide(keys[0] * step * 0.7, keys[1] * step * 0.7);
    }
    if keys[2] != 0.0 {
        view.camera.turn(keys[2] * step, 0.0);
    }
}

/// Seconds between the dabs of a brush held still.
const DAB_EVERY: f64 = 0.08;

/// Works the terrain brush under the pointer.
fn brush(
    ui: &egui::Ui,
    view: &mut WorldView,
    terrain: &mut TerrainMode,
    response: &egui::Response,
) {
    let held = response.is_pointer_button_down_on()
        && ui.input(|input| input.pointer.button_down(egui::PointerButton::Primary));
    let Some(at) = view.hover.filter(|_| held).map(cell_under) else {
        if !held {
            terrain.end_stroke();
            view.dabbed = None;
        }
        return;
    };
    let now = ui.input(|input| input.time);
    let due = match view.dabbed {
        None => vec![at],
        // A held brush goes on raising or lowering, but does not repaint.
        Some((when, last)) if last == at => {
            let again = now - when >= DAB_EVERY && !matches!(terrain.brush, Brush::PaintBiome(_));
            if again {
                vec![at]
            } else {
                return;
            }
        }
        Some((_, last)) => between(last, at, terrain.radius),
    };
    for cell in due {
        terrain.brush_dab(cell);
    }
    view.dabbed = Some((now, at));
}

/// The cells to dab at to carry a brush from one cell to another with no
/// gaps, leaving out the first.
fn between(from: WorldCell, to: WorldCell, radius: u32) -> Vec<WorldCell> {
    let (dx, dy) = (f64::from(to.x - from.x), f64::from(to.y - from.y));
    let stride = f64::from(radius.max(1));
    let steps = ((dx.hypot(dy) / stride).ceil() as i32).clamp(1, 24);
    (1..=steps)
        .map(|n| {
            let t = f64::from(n) / f64::from(steps);
            from.offset((dx * t).round() as i32, (dy * t).round() as i32)
        })
        .collect()
}

#[cfg(test)]
mod tests;
