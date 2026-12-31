//! The Rivers and Lakes tools: drawing water on the ground.
//!
//! A river is drawn like a road, by planting nodes from its source to its
//! mouth. Between two nodes it finds the way water would run
//! ([`varif_core::downhill_way`]), on another thread, and then it is laid into
//! the ground as a whole ([`varif_core::lay_river`]), since how high it stands
//! in one place depends on everything above it.
//!
//! A lake is the hollow under the pointer filled to a depth, or a shore drawn
//! by hand. Either way it is its corners, to pull about, and a height.
//!
//! Both go into the world's document, a step to undo each.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use bevy::math::DVec2;
use bevy::tasks::{block_on, futures_lite::future, AsyncComputeTaskPool, Task, TaskPool};
use bevy_egui::egui;
use varif_core::{
    downhill_way, flood, is_water, lake_level, lay_river, Bed, LakeData, RiverData, WaterData,
    WorldCell, MAX_RIVER_WIDTH,
};

use super::camera::{cell_point, cell_under, CELL};
use super::marks::Drape;
use super::roads::{off_way, pressed_off, road_ground, LINE_REACH, NODE_REACH, RIM, SEEKING};
use super::{length, WorldView};
use crate::editor::terrain_mode::{GroundNow, Session};
use crate::editor::world_doc::WorldDoc;
use crate::editor::world_mode::{WorldAction, WorldMode};

const PICKED: egui::Color32 = egui::Color32::from_rgb(150, 215, 255);

/// How far a hollow is filled either way at most, in cells: about 6 miles.
const WIDEST_LAKE: i32 = 5000;

/// A river cut deeper than this many metres into the ground is worth a word.
const DEEP_CUT: u32 = 30;

/// What the two tools hold.
pub struct WaterTool {
    /// The river or lake being changed, by its key.
    picked: Option<String>,
    river: Option<Plan>,
    shore: Option<Shore>,
    /// The node or corner in the hand, and the one picked.
    held: Option<usize>,
    node: Option<usize>,
    /// How wide a new river is at its source and its mouth, in cells.
    widths: (i32, i32),
    lake: LakeWay,
    /// How deep a hollow is filled, in metres over the point clicked.
    depth: i16,
}

/// How a lake is made.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LakeWay {
    Fill,
    Draw,
}

impl Default for WaterTool {
    fn default() -> WaterTool {
        WaterTool {
            picked: None,
            river: None,
            shore: None,
            held: None,
            node: None,
            // ASSUMPTION: from a stream 4 m across to a river of 32 m.
            widths: (2, 16),
            lake: LakeWay::Fill,
            depth: 10,
        }
    }
}

/// A river's nodes and the ways between them.
struct Plan {
    key: Option<String>,
    nodes: Vec<(WorldCell, i32)>,
    /// The ways found so far, by their two ends.
    ways: Vec<Vec<WorldCell>>,
    /// The river this was read from, to notice an undo.
    read: Option<RiverData>,
    bed: Option<Bed>,
    /// True once it differs from the document.
    changed: bool,
    /// True while nodes are still being planted.
    drawing: bool,
    task: Option<Task<Laid>>,
    stop: Arc<AtomicBool>,
    failed: bool,
}

struct Laid {
    ways: Vec<Vec<WorldCell>>,
    /// The course, once every way is found.
    river: Option<(Vec<varif_core::RiverPoint>, Bed)>,
}

impl Drop for Plan {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Plan {
    fn begin(at: WorldCell, width: i32) -> Plan {
        Plan {
            key: None,
            nodes: vec![(at, width)],
            ways: Vec::new(),
            read: None,
            bed: None,
            changed: false,
            drawing: true,
            task: None,
            stop: Arc::new(AtomicBool::new(false)),
            failed: false,
        }
    }

    fn of(river: &RiverData) -> Plan {
        let nodes: Vec<(WorldCell, i32)> = river
            .nodes
            .iter()
            .map(|&(x, y, width)| (WorldCell::new(x, y), width))
            .collect();
        let mut ways = Vec::new();
        let mut rest = river.course.iter().map(|p| p.cell).peekable();
        for pair in nodes.windows(2) {
            let mut way: Vec<WorldCell> = Vec::new();
            while let Some(&cell) = rest.peek() {
                way.push(cell);
                if way.len() > 1 && cell == pair[1].0 {
                    break;
                }
                rest.next();
            }
            ways.push(way);
        }
        Plan {
            key: Some(river.key.clone()),
            nodes,
            ways,
            read: Some(river.clone()),
            bed: None,
            changed: false,
            drawing: false,
            task: None,
            stop: Arc::new(AtomicBool::new(false)),
            failed: false,
        }
    }

    /// Takes new nodes, and stops looking for ways between the old ones.
    fn change(&mut self, nodes: Vec<(WorldCell, i32)>) {
        self.nodes = nodes;
        self.stop.store(true, Ordering::Relaxed);
        self.stop = Arc::new(AtomicBool::new(false));
        self.task = None;
        self.changed = true;
        self.failed = false;
    }

    fn way(&self, from: WorldCell, to: WorldCell) -> Option<&Vec<WorldCell>> {
        let ends = (Some(&from), Some(&to));
        self.ways.iter().find(|w| (w.first(), w.last()) == ends)
    }

    fn whole(&self) -> bool {
        (self.nodes.windows(2)).all(|pair| self.way(pair[0].0, pair[1].0).is_some())
    }

    /// Looks for the ways that are missing, and once the river is drawn, lays
    /// it. Returns its course when that is done.
    fn work(&mut self, ground: GroundNow, water: &WaterData) -> Option<Laid> {
        if let Some(task) = &mut self.task {
            let laid = block_on(future::poll_once(task))?;
            self.task = None;
            self.ways = laid.ways.clone();
            self.failed = !self.whole();
            return Some(laid);
        }
        if self.failed || self.nodes.len() < 2 || (self.drawing && self.whole()) {
            return None;
        }
        // The ground as it is without this river: its own old bed would hold
        // it where it was.
        let mut others = water.clone();
        others
            .rivers
            .retain(|river| Some(&river.key) != self.key.as_ref());
        let (nodes, stop) = (self.nodes.clone(), self.stop.clone());
        let (known, drawing) = (self.ways.clone(), self.drawing);
        self.task = Some(
            AsyncComputeTaskPool::get_or_init(TaskPool::new).spawn(async move {
                let ground = GroundNow {
                    maps: ground.maps.with_water(&others),
                    ..ground
                };
                let on = road_ground(&ground);
                let carry_on = || !stop.load(Ordering::Relaxed);
                let ways: Vec<Vec<WorldCell>> = nodes
                    .windows(2)
                    .filter_map(|pair| {
                        let (from, to) = (pair[0].0, pair[1].0);
                        let ends = (Some(&from), Some(&to));
                        let known = known.iter().find(|w| (w.first(), w.last()) == ends);
                        match known {
                            Some(way) => Some(way.clone()),
                            None => downhill_way(&on, from, to, &carry_on),
                        }
                    })
                    .collect();
                let river = (!drawing && ways.len() + 1 == nodes.len()).then(|| {
                    let mut line = vec![nodes[0].0];
                    line.extend(ways.iter().flat_map(|way| way.iter().skip(1)));
                    lay_river(&on, &listed(&nodes), &line)
                });
                Laid { ways, river }
            }),
        );
        None
    }
}

/// Nodes as the world file has them.
fn listed(nodes: &[(WorldCell, i32)]) -> Vec<(i32, i32, i32)> {
    nodes.iter().map(|&(c, width)| (c.x, c.y, width)).collect()
}

/// A lake's corners as they are being drawn or pulled about.
struct Shore {
    corners: Vec<WorldCell>,
    /// False until the last corner is joined to the first.
    closed: bool,
    changed: bool,
    read: Option<LakeData>,
}

impl Shore {
    fn of(lake: &LakeData) -> Shore {
        Shore {
            corners: (lake.shore.iter())
                .map(|&(x, y)| WorldCell::new(x, y))
                .collect(),
            closed: true,
            changed: false,
            read: Some(lake.clone()),
        }
    }

    fn list(&self) -> Vec<(i32, i32)> {
        self.corners.iter().map(|c| (c.x, c.y)).collect()
    }

    /// The side under the pointer, by the corner it starts at.
    fn side_under(&self, at: DVec2, metres: f64) -> Option<usize> {
        let next = self.corners.iter().cycle().skip(1);
        let sides = self.corners.iter().zip(next).enumerate();
        sides
            .map(|(i, (&a, &b))| (i, off_way(at, &[a, b])))
            .filter(|(_, off)| *off <= LINE_REACH * metres)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
}

/// A river or a lake's name, or its key where it has none.
fn called<'a>(name: &'a str, key: &'a str) -> &'a str {
    if name.is_empty() {
        key
    } else {
        name
    }
}

/// The nearest of some cells to the pointer, if any is near enough to take.
fn cell_near(cells: impl Iterator<Item = WorldCell>, at: DVec2, metres: f64) -> Option<usize> {
    cells
        .enumerate()
        .map(|(i, cell)| (i, cell_point(cell).distance(at)))
        .filter(|(_, off)| *off <= NODE_REACH * metres)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

impl WaterTool {
    /// Lets go of what is being drawn or changed, and keeps the settings.
    pub fn put_down(&mut self) {
        *self = WaterTool {
            widths: self.widths,
            lake: self.lake,
            depth: self.depth,
            ..WaterTool::default()
        };
    }

    /// Brings what is held up to date with the document, moves the search on,
    /// and puts a river that is found in the document.
    pub fn keep_up(&mut self, world: &mut WorldMode, session: &Session, status: &mut String) {
        self.read_again(&world.doc);
        let water = &world.doc.world().water;
        let Some(plan) = &mut self.river else { return };
        if self.held.is_some() || !(plan.changed || plan.drawing) {
            return;
        }
        let laid = plan.work(session.ground(), water);
        if plan.failed {
            *status = "There is no way there on the map. Move the node.".to_string();
        }
        let Some((course, bed)) = laid.and_then(|laid| laid.river) else {
            return;
        };
        plan.changed = false;
        let river = RiverData {
            key: match &plan.key {
                Some(key) => key.clone(),
                None => world.doc.new_water_key("river"),
            },
            name: plan.read.as_ref().map_or(String::new(), |r| r.name.clone()),
            notes: plan
                .read
                .as_ref()
                .map_or(String::new(), |r| r.notes.clone()),
            nodes: listed(&plan.nodes),
            course,
        };
        match world.doc.put_river(river.clone()) {
            Ok(()) => {
                *status = format!(
                    "Laid the river, {} long. It is not saved yet.",
                    length(f64::from(bed.cells) * CELL)
                );
                (plan.key, plan.bed) = (Some(river.key.clone()), Some(bed));
                self.picked = Some(river.key.clone());
                plan.read = Some(river);
            }
            Err(message) => *status = message,
        }
    }

    /// Reads the picked river or lake again if it is not as it was: an undo.
    fn read_again(&mut self, doc: &WorldDoc) {
        let Some(key) = &self.picked else { return };
        let water = &doc.world().water;
        if let Some(river) = water.rivers.iter().find(|r| &r.key == key) {
            let read = self.river.as_ref().and_then(|plan| plan.read.as_ref());
            if read != Some(river) {
                (self.river, self.shore) = (Some(Plan::of(river)), None);
                self.held = None;
            }
        } else if let Some(lake) = water.lakes.iter().find(|l| &l.key == key) {
            let read = self.shore.as_ref().and_then(|shore| shore.read.as_ref());
            if read != Some(lake) {
                (self.river, self.shore) = (None, Some(Shore::of(lake)));
                self.held = None;
            }
        } else {
            self.put_down();
        }
    }

    fn pick(&mut self, key: &str, doc: &WorldDoc) {
        self.put_down();
        self.picked = Some(key.to_string());
        self.read_again(doc);
    }

    /// What the pointer does. `lakes` says which of the two tools is in the
    /// hand. Returns true when it holds something, so that the view does not
    /// move with it.
    pub fn point(
        &mut self,
        view: &WorldView,
        lakes: bool,
        world: &mut WorldMode,
        session: &Session,
        response: &egui::Response,
        status: &mut String,
    ) -> bool {
        let Some(at) = view.hover else {
            return self.held.is_some();
        };
        let cell = cell_under(at);
        let tall = f64::from(response.rect.height()).max(1.0);
        let metres = view.drawn.metres_per_pixel(view.drawn.distance, tall);
        let primary = egui::PointerButton::Primary;
        if self.held.is_none() && response.drag_started_by(primary) {
            self.held = self.take(at - pressed_off(view, response), metres);
            self.node = self.held.or(self.node);
        }
        if let Some(held) = self.held {
            let released = !response.dragged_by(primary);
            if !released {
                self.pull(held, cell);
            } else {
                self.held = None;
                self.lay_shore(world, session, status);
            }
            return true;
        }
        if response.clicked_by(primary) {
            self.click(at, metres, lakes, world, session, status);
            if response.double_clicked() {
                self.finish(world, session, status);
            }
        }
        if response.secondary_clicked() {
            self.take_out(at, metres);
            self.lay_shore(world, session, status);
        }
        false
    }

    /// Takes up what is under the pointer: a node or a corner, or a new one
    /// where the river or the shore itself is.
    fn take(&mut self, at: DVec2, metres: f64) -> Option<usize> {
        if let Some(plan) = &mut self.river {
            let node = cell_near(plan.nodes.iter().map(|n| n.0), at, metres);
            if node.is_some() || plan.drawing {
                return node;
            }
            let stretch = plan.stretch_under(at, metres)?;
            plan.insert(stretch + 1, cell_under(at));
            return Some(stretch + 1);
        }
        let shore = self.shore.as_mut()?;
        let corner = cell_near(shore.corners.iter().copied(), at, metres);
        if corner.is_some() || !shore.closed {
            return corner;
        }
        let side = shore.side_under(at, metres)?;
        shore.corners.insert(side + 1, cell_under(at));
        Some(side + 1)
    }

    fn pull(&mut self, held: usize, cell: WorldCell) {
        if let Some(plan) = &mut self.river {
            let mut nodes = plan.nodes.clone();
            if let Some(node) = nodes.get_mut(held).filter(|node| node.0 != cell) {
                node.0 = cell;
                plan.change(nodes);
            }
        } else if let Some(shore) = &mut self.shore {
            if let Some(corner) = shore.corners.get_mut(held).filter(|c| **c != cell) {
                *corner = cell;
                shore.changed = true;
            }
        }
    }

    fn take_out(&mut self, at: DVec2, metres: f64) {
        if let Some(plan) = &mut self.river {
            let node = cell_near(plan.nodes.iter().map(|n| n.0), at, metres);
            if let Some(node) = node.filter(|_| plan.nodes.len() > 2) {
                let mut nodes = plan.nodes.clone();
                nodes.remove(node);
                plan.change(nodes);
                self.node = None;
            }
        } else if let Some(shore) = &mut self.shore {
            let corner = cell_near(shore.corners.iter().copied(), at, metres);
            if let Some(corner) = corner.filter(|_| shore.corners.len() > 3) {
                shore.corners.remove(corner);
                shore.changed = true;
            }
        }
    }

    pub(super) fn click(
        &mut self,
        at: DVec2,
        metres: f64,
        lakes: bool,
        world: &mut WorldMode,
        session: &Session,
        status: &mut String,
    ) {
        let cell = cell_under(at);
        let water = &world.doc.world().water;
        // Going on with what is being drawn.
        if let Some(plan) = self.river.as_mut().filter(|plan| plan.drawing) {
            if plan.nodes.last().is_some_and(|last| last.0 == cell) {
                return;
            }
            let mut nodes = plan.nodes.clone();
            nodes.push((cell, self.widths.1));
            plan.change(nodes);
            // Water that is there already is where a river ends.
            if is_water(cell, &session.ground().maps) {
                self.finish(world, session, status);
            }
            return;
        }
        if let Some(shore) = self.shore.as_mut().filter(|shore| !shore.closed) {
            let first = cell_near(shore.corners.iter().copied().take(1), at, metres);
            if first.is_some() && shore.corners.len() > 2 {
                self.finish(world, session, status);
            } else {
                shore.corners.push(cell);
            }
            return;
        }
        // Then what is picked, and what could be.
        if let Some(plan) = &self.river {
            self.node = cell_near(plan.nodes.iter().map(|n| n.0), at, metres);
            if self.node.is_some() || plan.stretch_under(at, metres).is_some() {
                return;
            }
        }
        if let Some(shore) = &self.shore {
            let corners = shore.corners.iter().copied();
            if cell_near(corners, at, metres).is_some() || shore.side_under(at, metres).is_some() {
                return;
            }
        }
        let river = water.rivers.iter().find(|river| {
            let line: Vec<WorldCell> = river.course.iter().map(|p| p.cell).collect();
            let wide = river.course.iter().map(|p| p.width).max().unwrap_or(0);
            off_way(at, &line) <= (LINE_REACH * metres).max(f64::from(wide) * CELL / 2.0)
        });
        let lake = water
            .lakes
            .iter()
            .find(|lake| lake.holds(cell) || Shore::of(lake).side_under(at, metres).is_some());
        let found = river
            .map(|r| r.key.clone())
            .filter(|_| !lakes)
            .or(lake.map(|l| l.key.clone()).filter(|_| lakes));
        if let Some(key) = found {
            self.pick(&key, &world.doc);
            return;
        }
        if self.picked.is_some() {
            // A click away lets go; the next one begins something new.
            self.put_down();
            return;
        }
        match (lakes, self.lake) {
            (false, _) => {
                self.river = Some(Plan::begin(cell, self.widths.0));
                *status = "The source of a river: click on down to its mouth.".to_string();
            }
            (true, LakeWay::Draw) => {
                self.shore = Some(Shore {
                    corners: vec![cell],
                    closed: false,
                    changed: false,
                    read: None,
                });
                *status =
                    "Click the corners of its shore, and the first again to close it.".to_string();
            }
            (true, LakeWay::Fill) => self.fill(cell, world, session, status),
        }
    }

    /// Fills the hollow a cell is in.
    fn fill(
        &mut self,
        cell: WorldCell,
        world: &mut WorldMode,
        session: &Session,
        status: &mut String,
    ) {
        let ground = session.ground();
        let on = road_ground(&ground);
        let level = ground.stamps.height(cell, &ground.maps) + self.depth;
        // From the smallest reach that holds it, for the finest shore.
        let reaches = [150, 600, 2000, WIDEST_LAKE];
        let shore = (reaches.into_iter()).find_map(|reach| flood(&on, cell, level, reach));
        let Some(shore) = shore else {
            *status = format!(
                "Water {} m deep there would run away. Try shallower, or draw the shore.",
                self.depth
            );
            return;
        };
        let lake = LakeData {
            key: world.doc.new_water_key("lake"),
            name: String::new(),
            notes: String::new(),
            level: level.max(0),
            shore,
        };
        self.put(lake, world, status);
    }

    fn put(&mut self, lake: LakeData, world: &mut WorldMode, status: &mut String) {
        let key = lake.key.clone();
        match world.doc.put_lake(lake) {
            Ok(()) => {
                *status = "Laid the lake. It is not saved yet.".to_string();
                self.pick(&key, &world.doc);
            }
            Err(message) => *status = message,
        }
    }

    /// Ends the river or the shore being drawn.
    pub(super) fn finish(&mut self, world: &mut WorldMode, session: &Session, status: &mut String) {
        if let Some(plan) = self.river.as_mut().filter(|plan| plan.drawing) {
            if plan.nodes.len() < 2 {
                return;
            }
            let last = plan.nodes.len() as i32 - 1;
            let (from, to) = self.widths;
            let nodes = plan.nodes.iter().zip(0..);
            let nodes = nodes
                .map(|(&(cell, _), i)| (cell, from + (to - from) * i / last))
                .collect();
            plan.change(nodes);
            plan.drawing = false;
            *status = "Finding the river's way\u{2026}".to_string();
        } else if let Some(shore) = self.shore.as_mut().filter(|shore| !shore.closed) {
            if shore.corners.len() > 2 {
                (shore.closed, shore.changed) = (true, true);
                self.lay_shore(world, session, status);
            }
        }
    }

    /// Puts the lake in the document as its corners stand.
    fn lay_shore(&mut self, world: &mut WorldMode, session: &Session, status: &mut String) {
        let Some(shore) = self.shore.as_mut().filter(|s| s.changed && s.closed) else {
            return;
        };
        shore.changed = false;
        let corners = shore.list();
        let lake = match &shore.read {
            Some(lake) => LakeData {
                shore: corners,
                ..lake.clone()
            },
            None => {
                let ground = session.ground();
                LakeData {
                    key: world.doc.new_water_key("lake"),
                    name: String::new(),
                    notes: String::new(),
                    level: lake_level(&road_ground(&ground), &corners),
                    shore: corners,
                }
            }
        };
        self.put(lake, world, status);
    }

    /// The keys: Escape lets go, Enter finishes, Backspace takes back the
    /// last point.
    pub fn keys(
        &mut self,
        ui: &egui::Ui,
        world: &mut WorldMode,
        session: &Session,
        status: &mut String,
    ) {
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let pressed = |key| ui.input(|input| input.key_pressed(key));
        if pressed(egui::Key::Escape) {
            self.put_down();
        }
        if pressed(egui::Key::Enter) {
            self.finish(world, session, status);
        }
        if pressed(egui::Key::Backspace) {
            if let Some(plan) = self.river.as_mut().filter(|plan| plan.drawing) {
                let mut nodes = plan.nodes.clone();
                nodes.pop();
                if nodes.is_empty() {
                    self.river = None;
                } else {
                    plan.change(nodes);
                }
            } else if let Some(shore) = self.shore.as_mut().filter(|shore| !shore.closed) {
                shore.corners.pop();
                if shore.corners.is_empty() {
                    self.shore = None;
                }
            }
        }
    }

    /// The tools' part of the left panel. Returns where to look, and how wide.
    pub fn panel(
        &mut self,
        ui: &mut egui::Ui,
        lakes: bool,
        world: &mut WorldMode,
        status: &mut String,
        actions: &mut Vec<WorldAction>,
    ) -> Option<(DVec2, f64)> {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Undo").clicked() {
                self.held = None;
                actions.push(WorldAction::Undo);
            }
            if ui.button("Redo").clicked() {
                actions.push(WorldAction::Redo);
            }
            let save = egui::Button::new("Save water");
            if ui.add_enabled(world.doc.is_dirty(), save).clicked() {
                actions.push(WorldAction::Save);
            }
        });
        if self.river.is_some() {
            self.about_river(ui, world, status);
        } else if self.shore.is_some() {
            self.about_lake(ui, world, status);
        } else if lakes {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.lake, LakeWay::Fill, "Fill a hollow");
                ui.selectable_value(&mut self.lake, LakeWay::Draw, "Draw a shore");
            });
            match self.lake {
                LakeWay::Fill => {
                    ui.add(egui::Slider::new(&mut self.depth, 1..=300).text("Depth there, m"));
                    ui.weak("Click the lowest ground of a hollow to fill it.");
                }
                LakeWay::Draw => {
                    ui.weak("Click the corners of its shore, and the first again to close it.");
                }
            }
        } else {
            width_slider(ui, &mut self.widths.0, "Width at the source");
            width_slider(ui, &mut self.widths.1, "Width at the mouth");
            ui.label("Click where a river rises, or a river to change it.");
        }
        if self.river.is_some() || self.shore.is_some() {
            return None;
        }
        self.list(ui, lakes, world)
    }

    /// Every river or lake there is, to go to and pick.
    fn list(&mut self, ui: &mut egui::Ui, lakes: bool, world: &WorldMode) -> Option<(DVec2, f64)> {
        let water = &world.doc.world().water;
        let all: Vec<(&str, &str, Vec<WorldCell>)> = if lakes {
            let shore = |l: &LakeData| Shore::of(l).corners;
            let lakes = water.lakes.iter();
            lakes.map(|l| (&*l.name, &*l.key, shore(l))).collect()
        } else {
            let course = |r: &RiverData| r.course.iter().map(|p| p.cell).collect();
            let rivers = water.rivers.iter();
            rivers.map(|r| (&*r.name, &*r.key, course(r))).collect()
        };
        let mut go = None;
        for (name, key, cells) in all {
            if ui.button(called(name, key)).clicked() {
                self.pick(key, &world.doc);
                let points = cells.iter().map(|&cell| cell_point(cell));
                let low = points.clone().fold(DVec2::MAX, DVec2::min);
                let high = points.fold(DVec2::MIN, DVec2::max);
                let across = ((high - low).max_element() * 1.6).max(500.0);
                go = Some(((low + high) / 2.0, across));
            }
        }
        go
    }

    fn about_river(&mut self, ui: &mut egui::Ui, world: &mut WorldMode, status: &mut String) {
        let Some(plan) = &mut self.river else { return };
        if plan.drawing {
            ui.label(
                "Click on down the river. Enter, a double click, or a click on water ends it.",
            );
            ui.weak("Backspace takes back the last node. Escape gives up.");
            return;
        }
        if plan.changed {
            ui.label("Finding the river's way\u{2026}");
        }
        let Some(river) = plan.read.clone() else {
            return;
        };
        let mut after = river.clone();
        name_field(ui, &mut world.doc, &mut after.name, &river.key);
        if after != river {
            match world.doc.put_river(after.clone()) {
                Ok(()) => plan.read = Some(after),
                Err(message) => *status = message,
            }
        }
        if let Some(bed) = &plan.bed {
            ui.label(format!(
                "{} long, falling {} m.",
                length(f64::from(bed.cells) * CELL),
                bed.falls
            ));
            if let Some(at) = bed.cut_at.filter(|_| bed.cut > DEEP_CUT) {
                ui.label(format!(
                    "It is cut {} m deep near cell {}, {}, where the ground rises ahead of it. \
                     A node in a lower gap would help.",
                    bed.cut, at.x, at.y
                ));
            }
        }
        if let Some(node) = self.node.filter(|&node| node < plan.nodes.len()) {
            // The river is laid again when the slider is let go.
            if width_slider(ui, &mut plan.nodes[node].1, "Width at this node") {
                plan.change(plan.nodes.clone());
            }
        }
        ui.weak(
            "Drag a node, or the river itself, to pull it another way. Click a node to set its \
             width, right-click it to take it out.",
        );
        ui.horizontal_wrapped(|ui| {
            let again = ui.button("Find it all again").on_hover_text(
                "Finds its way between its nodes, and lays its bed, on the ground as it is now",
            );
            if again.clicked() {
                plan.ways.clear();
                plan.change(plan.nodes.clone());
            }
            if ui.button("Delete river").clicked() {
                if let Err(message) = world.doc.delete_water(&river.key) {
                    *status = message;
                }
            }
        });
    }

    fn about_lake(&mut self, ui: &mut egui::Ui, world: &mut WorldMode, status: &mut String) {
        let Some(shore) = &mut self.shore else { return };
        let Some(lake) = shore.read.clone() else {
            ui.label("Click the corners of its shore. Enter, or the first corner again, ends it.");
            ui.weak("Backspace takes back the last corner. Escape gives up.");
            return;
        };
        let mut after = lake.clone();
        name_field(ui, &mut world.doc, &mut after.name, &lake.key);
        ui.horizontal(|ui| {
            ui.label("Water stands at");
            let level = egui::DragValue::new(&mut after.level)
                .range(0..=12_000)
                .suffix(" m");
            one_step(&ui.add(level), &mut world.doc);
        });
        if after != lake {
            match world.doc.put_lake(after.clone()) {
                Ok(()) => shore.read = Some(after),
                Err(message) => *status = message,
            }
        }
        ui.weak(
            "Drag a corner, or the shore between two, to move it. Right-click a corner to take \
             it out. The ground comes down or up to the water.",
        );
        if ui.button("Delete lake").clicked() {
            if let Err(message) = world.doc.delete_water(&lake.key) {
                *status = message;
            }
        }
    }

    /// Draws what is held over the ground.
    pub(super) fn paint(&self, painter: &egui::Painter, drape: &Drape, hover: Option<DVec2>) {
        let line = |points: Vec<DVec2>, wide: f32, colour: egui::Color32| {
            for piece in drape.line(points) {
                painter.add(egui::Shape::line(piece, egui::Stroke::new(wide, colour)));
            }
        };
        let points = |cells: &[WorldCell]| cells.iter().map(|&c| cell_point(c)).collect::<Vec<_>>();
        let mut knobs: Vec<WorldCell> = Vec::new();
        let mut open = None;
        if let Some(plan) = &self.river {
            for pair in plan.nodes.windows(2) {
                match plan.way(pair[0].0, pair[1].0) {
                    Some(way) => {
                        line(points(way), 4.0, RIM.gamma_multiply(0.6));
                        line(points(way), 2.0, PICKED);
                    }
                    None => {
                        let straight = points(&[pair[0].0, pair[1].0]);
                        line(straight, 1.0, SEEKING.gamma_multiply(0.6));
                    }
                }
            }
            knobs.extend(plan.nodes.iter().map(|n| n.0));
            open = plan.drawing.then(|| plan.nodes.last().map(|n| n.0));
        } else if let Some(shore) = &self.shore {
            let mut ring = shore.corners.clone();
            if shore.closed {
                ring.extend(shore.corners.first());
            }
            line(points(&ring), 4.0, RIM.gamma_multiply(0.6));
            line(points(&ring), 2.0, PICKED);
            knobs.extend(&shore.corners);
            open = (!shore.closed).then(|| shore.corners.last().copied());
        }
        if let (Some(last), Some(at)) = (open.flatten(), hover) {
            line(vec![cell_point(last), at], 1.0, SEEKING.gamma_multiply(0.4));
        }
        for (i, &knob) in knobs.iter().enumerate() {
            if let Some(at) = drape.point(cell_point(knob)) {
                let picked = self.held == Some(i) || self.node == Some(i);
                let wide = if picked { 6.5 } else { 4.5 };
                painter.circle(at, wide, PICKED, egui::Stroke::new(2.0, RIM));
            }
        }
    }
}

impl Plan {
    /// The stretch of the river under the pointer, by the node it starts at.
    fn stretch_under(&self, at: DVec2, metres: f64) -> Option<usize> {
        let stretches = self.nodes.windows(2).enumerate();
        stretches
            .filter_map(|(i, pair)| Some((i, off_way(at, self.way(pair[0].0, pair[1].0)?))))
            .filter(|(_, off)| *off <= LINE_REACH * metres)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// Plants a node between two others, as wide as halfway between them.
    fn insert(&mut self, at: usize, cell: WorldCell) {
        let mut nodes = self.nodes.clone();
        let width = (nodes[at - 1].1 + nodes[at].1) / 2;
        nodes.insert(at, (cell, width));
        self.change(nodes);
    }
}

/// Makes everything done with a field, from taking it up to letting it go, one
/// step to undo.
fn one_step(field: &egui::Response, doc: &mut WorldDoc) {
    if field.gained_focus() || field.drag_started() {
        doc.begin_typing();
    }
    if field.lost_focus() || field.drag_stopped() {
        doc.end_typing();
    }
}

fn name_field(ui: &mut egui::Ui, doc: &mut WorldDoc, name: &mut String, key: &str) {
    ui.horizontal(|ui| {
        ui.label("Name");
        let field = ui.add(egui::TextEdit::singleline(name).hint_text(key));
        one_step(&field, doc);
    });
}

/// A slider for a width in cells, shown in metres. Returns true when it is let
/// go at a new width.
fn width_slider(ui: &mut egui::Ui, width: &mut i32, label: &str) -> bool {
    let metre = CELL as i32;
    let mut metres = *width * metre;
    let slider = egui::Slider::new(&mut metres, metre..=MAX_RIVER_WIDTH * metre)
        .logarithmic(true)
        .step_by(CELL)
        .suffix(" m")
        .text(label);
    let slider = ui.add(slider);
    *width = (metres / metre).clamp(1, MAX_RIVER_WIDTH);
    slider.drag_stopped() || (slider.changed() && !slider.dragged())
}

#[cfg(test)]
impl WaterTool {
    /// The key of what is picked, once there is nothing left to find.
    pub fn settled(&self) -> Option<&str> {
        let busy = |plan: &Plan| plan.changed || plan.drawing;
        let picked = self.picked.as_deref();
        picked.filter(|_| !self.river.as_ref().is_some_and(busy))
    }

    pub fn draw_shores(&mut self) {
        self.lake = LakeWay::Draw;
    }
}
