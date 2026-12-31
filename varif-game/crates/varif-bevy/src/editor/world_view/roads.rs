//! The Roads tool: planting a road's nodes on the ground. Between one node
//! and the next the most walkable way is found on another thread
//! ([`varif_core::walkable_way`]) and becomes the road. Moving, adding or
//! taking out a node finds again only the stretches that touch it.
//!
//! The nodes on the screen are a [`Plan`]: a road being drawn, or the picked
//! road being changed. A plan goes into the world's document as one step to
//! undo, once every one of its stretches is found.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use bevy::math::DVec2;
use bevy::tasks::{block_on, futures_lite::future, AsyncComputeTaskPool, Task, TaskPool};
use bevy_egui::egui;
use varif_core::{
    crossed, easy_ground, lay_by_hand, road_end, stretches, walkable_way, Distance, MapCell,
    OnTheWay, RoadData, RoadGround, WorldCell, CELLS_PER_MAP_CELL,
};

use super::camera::{cell_point, cell_under, CELL};
use super::marks::{place_marks, Drape, PlaceMark};
use super::{length, WorldView};
use crate::editor::terrain_mode::{GroundNow, Session};
use crate::editor::world_doc::WorldDoc;
use crate::editor::world_map;
use crate::editor::world_mode::{WorldAction, WorldMode};

/// How near the pointer has to be, in points of the screen.
pub(super) const NODE_REACH: f64 = 10.0;
const PLACE_REACH: f64 = 14.0;
pub(super) const LINE_REACH: f64 = 8.0;

/// How far a node taken from the strategic map may look for easier ground: a
/// whole map cell either way.
const MAP_NODE_REACH: i32 = CELLS_PER_MAP_CELL;

/// How far, in map cells, nodes taken from the strategic map may stand off
/// the road's line there. ASSUMPTION: 3 (about 3 miles), so that the road
/// keeps to its line on the map and still finds its own way between.
const MAP_TOLERANCE: i64 = 3;

pub(super) const PICKED: egui::Color32 = egui::Color32::from_rgb(120, 220, 255);
pub(super) const SEEKING: egui::Color32 = egui::Color32::from_rgb(255, 255, 255);
pub(super) const RIM: egui::Color32 = egui::Color32::from_rgb(15, 20, 28);

/// What the tool holds.
#[derive(Default)]
pub struct RoadTool {
    /// The road being changed, by its two ends.
    picked: Option<(String, String)>,
    plan: Option<Plan>,
    /// The node in the hand.
    held: Option<usize>,
}

/// A road's nodes and the stretches between them.
struct Plan {
    from: String,
    /// `None` until a road being drawn reaches its other place.
    to: Option<String>,
    start: WorldCell,
    end: Option<WorldCell>,
    nodes: Vec<WorldCell>,
    stretches: Vec<Stretch>,
    /// The road this was read from, to notice an undo.
    read: Option<RoadData>,
    /// True once it differs from the document.
    changed: bool,
}

type Found = Option<(Vec<WorldCell>, OnTheWay)>;

/// The way from one node to the next.
struct Stretch {
    from: WorldCell,
    to: WorldCell,
    way: Option<Vec<WorldCell>>,
    sum: Option<OnTheWay>,
    task: Option<Task<Found>>,
    stop: Arc<AtomicBool>,
    failed: bool,
}

impl Drop for Stretch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Stretch {
    fn new(from: WorldCell, to: WorldCell, way: Option<Vec<WorldCell>>) -> Stretch {
        Stretch {
            from,
            to,
            way,
            sum: None,
            task: None,
            stop: Arc::new(AtomicBool::new(false)),
            failed: false,
        }
    }

    /// Starts finding what is not known yet, and takes in what is found.
    fn work(&mut self, ground: &GroundNow, find: bool) {
        if let Some(task) = &mut self.task {
            let Some(found) = block_on(future::poll_once(task)) else {
                return;
            };
            self.task = None;
            match found {
                Some((way, sum)) => (self.way, self.sum) = (Some(way), Some(sum)),
                None => self.failed = true,
            }
            return;
        }
        let known = self.way.clone();
        if self.failed || self.sum.is_some() || (known.is_none() && !find) {
            return;
        }
        let (from, to, stop, ground) = (self.from, self.to, self.stop.clone(), ground.clone());
        self.task = Some(
            AsyncComputeTaskPool::get_or_init(TaskPool::new).spawn(async move {
                let on = road_ground(&ground);
                let way = known
                    .or_else(|| walkable_way(&on, from, to, &|| !stop.load(Ordering::Relaxed)))?;
                let sum = crossed(&on, &way);
                Some((way, sum))
            }),
        );
    }
}

pub(super) fn road_ground(ground: &GroundNow) -> RoadGround<'_> {
    RoadGround {
        seed: ground.seed,
        maps: &ground.maps,
        stamps: &ground.stamps,
    }
}

impl Plan {
    /// A road just begun at a place.
    fn begin(from: String, start: WorldCell) -> Plan {
        Plan {
            from,
            to: None,
            start,
            end: None,
            nodes: Vec::new(),
            stretches: Vec::new(),
            read: None,
            changed: false,
        }
    }

    /// A road of the document, with the ways it has. `None` when a place it
    /// joins is nowhere on the map.
    fn of(road: &RoadData, world: &WorldMode) -> Option<Plan> {
        let mut plan = Plan {
            from: road.from.clone(),
            to: Some(road.to.clone()),
            start: end_of(world, &road.from, &road.to)?,
            end: Some(end_of(world, &road.to, &road.from)?),
            nodes: road
                .nodes
                .iter()
                .map(|&(x, y)| WorldCell::new(x, y))
                .collect(),
            stretches: Vec::new(),
            read: Some(road.clone()),
            changed: false,
        };
        if road.line.len() >= 2 {
            let ways = stretches(road).unwrap_or_default();
            plan.stretches = ways
                .into_iter()
                .filter_map(|way| Some(Stretch::new(*way.first()?, *way.last()?, Some(way))))
                .collect();
        }
        plan.fit();
        Some(plan)
    }

    /// The ends and the nodes, in order.
    fn points(&self) -> Vec<WorldCell> {
        std::iter::once(self.start)
            .chain(self.nodes.iter().copied())
            .chain(self.end)
            .collect()
    }

    /// Makes the stretches those between the nodes as they stand, keeping
    /// each whose two ends have not moved.
    fn fit(&mut self) {
        let mut old = std::mem::take(&mut self.stretches);
        let points = self.points();
        self.stretches = points
            .windows(2)
            .map(|pair| {
                let same = old
                    .iter()
                    .position(|s| (s.from, s.to) == (pair[0], pair[1]));
                match same {
                    Some(at) => old.swap_remove(at),
                    None => Stretch::new(pair[0], pair[1], None),
                }
            })
            .collect();
    }

    fn change(&mut self, nodes: Vec<WorldCell>) {
        self.nodes = nodes;
        self.changed = true;
        self.fit();
    }

    /// True while some stretch is still being found.
    fn seeking(&self) -> bool {
        self.stretches.iter().any(|s| s.way.is_none() && !s.failed)
    }

    /// The whole line, when every stretch is found and both ends are set.
    fn line(&self) -> Option<Vec<WorldCell>> {
        self.end?;
        let mut line = vec![self.start];
        for stretch in &self.stretches {
            line.extend(stretch.way.as_ref()?.iter().skip(1));
        }
        Some(line)
    }

    fn sum(&self) -> Option<OnTheWay> {
        self.stretches
            .iter()
            .map(|s| s.sum)
            .try_fold(OnTheWay::default(), |all, one| Some(all.and(one?)))
    }
}

/// A place's name, by its key.
fn name_of(world: &WorldMode, key: &str) -> String {
    let places = &world.doc.world().places;
    let place = places.iter().find(|place| place.key == key);
    place.map_or(key.to_string(), |place| place.name.clone())
}

/// A place's spot on the strategic map, in map cells.
fn spot_of(world: &WorldMode, key: &str) -> Option<(i32, i32)> {
    let at = world.doc.world().places.iter().position(|p| p.key == key)?;
    let (x, y) = world_map::spots(world).get(at).copied().flatten()?;
    Some((x.round() as i32, y.round() as i32))
}

/// Where a road's line meets the place `place`, on its way to `other`.
fn end_of(world: &WorldMode, place: &str, other: &str) -> Option<WorldCell> {
    road_end(world.doc.world(), place, other, spot_of(world, place))
}

fn road_at(doc: &WorldDoc, ends: &(String, String)) -> Option<usize> {
    doc.world().roads.iter().position(|road| {
        (&road.from, &road.to) == (&ends.0, &ends.1) || (&road.from, &road.to) == (&ends.1, &ends.0)
    })
}

/// How far a point is from a stretch of line, and how far along it.
fn off_line(at: DVec2, a: DVec2, b: DVec2) -> f64 {
    let along = b - a;
    let share = if along == DVec2::ZERO {
        0.0
    } else {
        ((at - a).dot(along) / along.length_squared()).clamp(0.0, 1.0)
    };
    at.distance(a + along * share)
}

pub(super) fn off_way(at: DVec2, way: &[WorldCell]) -> f64 {
    way.windows(2)
        .map(|pair| off_line(at, cell_point(pair[0]), cell_point(pair[1])))
        .fold(f64::MAX, f64::min)
}

impl RoadTool {
    /// Lets go of everything, as when another tool is taken up.
    pub fn put_down(&mut self) {
        *self = RoadTool::default();
    }

    /// Picks a road to change.
    pub fn pick(&mut self, road: &RoadData) {
        *self = RoadTool {
            picked: Some((road.from.clone(), road.to.clone())),
            ..RoadTool::default()
        };
    }

    /// True while a road is being drawn from a place and has no end yet.
    fn drawing(&self) -> bool {
        self.plan.as_ref().is_some_and(|plan| plan.to.is_none())
    }

    /// Brings the plan up to date with the document, moves its search on, and
    /// puts it in the document once it is whole.
    pub fn keep_up(&mut self, world: &mut WorldMode, session: &Session, status: &mut String) {
        if let Some(ends) = &self.picked {
            let Some(at) = road_at(&world.doc, ends) else {
                self.put_down();
                return;
            };
            let road = &world.doc.world().roads[at];
            let stale = match &self.plan {
                Some(plan) => plan.read.as_ref() != Some(road),
                None => true,
            };
            if stale {
                // An undo, or a change made in World mode.
                self.held = None;
                self.plan = Plan::of(road, world);
                if self.plan.is_none() {
                    *status = "One of this road's places has no spot on the map. \
                               Place it in World mode's map first."
                        .to_string();
                    self.picked = None;
                }
            }
        }
        let Some(plan) = &mut self.plan else {
            return;
        };
        let ground = session.ground();
        let find = plan.changed || plan.to.is_none();
        for stretch in &mut plan.stretches {
            stretch.work(&ground, find && self.held.is_none());
        }
        if plan.changed && self.held.is_none() {
            if let Some(line) = plan.line() {
                self.lay(world, &line, status);
            } else if plan.stretches.iter().any(|s| s.failed) {
                *status = "There is no way there on the map. Move the node.".to_string();
            }
        }
    }

    /// Puts the plan's road in the document, as one step to undo.
    fn lay(&mut self, world: &mut WorldMode, line: &[WorldCell], status: &mut String) {
        let Some(plan) = &mut self.plan else { return };
        let Some(to) = plan.to.clone() else { return };
        plan.changed = false;
        if line.len() < 2 {
            *status = "A road needs some length.".to_string();
            return;
        }
        let ends = (plan.from.clone(), to);
        let spots = [spot_of(world, &ends.0), spot_of(world, &ends.1)];
        world.doc.begin_typing();
        let at = match road_at(&world.doc, &ends) {
            Some(at) => Ok(at),
            None => {
                let places = &world.doc.world().places;
                let place = |key: &str| places.iter().position(|p| p.key == key);
                match (place(&ends.0), place(&ends.1)) {
                    (Some(a), Some(b)) => {
                        world.doc.new_road_between(a, b, Distance::from_leagues(1))
                    }
                    _ => Err("One of the road's places is gone.".to_string()),
                }
            }
        };
        let laid = at.and_then(|at| {
            let mut road = world.doc.world().roads[at].clone();
            let (mut line, mut nodes, mut spots) = (line.to_vec(), plan.nodes.clone(), spots);
            if road.from != ends.0 {
                // The road is written the other way about: keep it so, since
                // what stands along it counts from its first place.
                line.reverse();
                nodes.reverse();
                spots.reverse();
            }
            lay_by_hand(&mut road, nodes, &line, spots);
            world.doc.set_road(at, road)?;
            Ok(at)
        });
        world.doc.end_typing();
        match laid {
            Ok(at) => {
                let road = &world.doc.world().roads[at];
                *status = format!(
                    "Laid the road from {} to {}, {:.1} leagues. It is not saved yet.",
                    name_of(world, &road.from),
                    name_of(world, &road.to),
                    road.leagues.leagues()
                );
                let (from, to) = (road.from.clone(), road.to.clone());
                world.road = Some(at);
                self.picked = Some((from, to));
                self.plan = Plan::of(&world.doc.world().roads[at], world);
            }
            Err(message) => *status = message,
        }
    }

    /// The node under the pointer.
    fn node_under(&self, at: DVec2, metres: f64) -> Option<usize> {
        let nodes = self.plan.as_ref()?.nodes.iter().enumerate();
        nodes
            .map(|(i, &node)| (i, cell_point(node).distance(at)))
            .filter(|(_, off)| *off <= NODE_REACH * metres)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// The stretch of the picked road under the pointer.
    fn stretch_under(&self, at: DVec2, metres: f64) -> Option<usize> {
        let plan = self.plan.as_ref().filter(|plan| plan.to.is_some())?;
        let near = plan.stretches.iter().enumerate().filter_map(|(i, s)| {
            let off = off_way(at, s.way.as_ref()?);
            (off <= LINE_REACH * metres).then_some((i, off))
        });
        near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
    }

    /// What the pointer does. Returns true when it holds a node, so that the
    /// view does not move with it.
    pub fn point(
        &mut self,
        view: &WorldView,
        world: &WorldMode,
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
            // By where the button went down, not where the drag was noticed.
            let from = at - pressed_off(view, response);
            self.held = self.node_under(from, metres).or_else(|| {
                let stretch = self.stretch_under(from, metres)?;
                self.plan.as_mut()?.nodes.insert(stretch, cell_under(from));
                Some(stretch)
            });
        }
        if let Some(node) = self.held {
            let released = !response.dragged_by(primary);
            if let Some(plan) = &mut self.plan {
                let mut nodes = plan.nodes.clone();
                if let Some(held) = nodes.get_mut(node) {
                    if !released {
                        *held = cell;
                    }
                    plan.change(nodes);
                }
            }
            if released {
                self.held = None;
            }
            return true;
        }
        if response.clicked_by(primary) {
            self.click(at, cell, metres, world, session, status);
        }
        if response.secondary_clicked() {
            if let Some(node) = self.node_under(at, metres) {
                if let Some(plan) = &mut self.plan {
                    let mut nodes = plan.nodes.clone();
                    nodes.remove(node);
                    plan.change(nodes);
                }
            }
        }
        false
    }

    pub(super) fn click(
        &mut self,
        at: DVec2,
        cell: WorldCell,
        metres: f64,
        world: &WorldMode,
        session: &Session,
        status: &mut String,
    ) {
        let place = place_marks(world, session)
            .into_iter()
            .map(|mark| (off_place(at, cell, &mark, session), mark))
            .filter(|(off, _)| *off <= PLACE_REACH * metres)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, mark)| mark);
        if self.drawing() {
            match place {
                Some(place) => self.finish(place, world, status),
                None => {
                    if let Some(plan) = &mut self.plan {
                        let mut nodes = plan.nodes.clone();
                        nodes.push(cell);
                        plan.change(nodes);
                        plan.changed = false;
                    }
                }
            }
            return;
        }
        if self.node_under(at, metres).is_some() {
            return;
        }
        if let Some(stretch) = self.stretch_under(at, metres) {
            if let Some(plan) = &mut self.plan {
                let mut nodes = plan.nodes.clone();
                nodes.insert(stretch, cell);
                plan.change(nodes);
            }
            return;
        }
        if let Some(place) = place {
            // Any place will do to begin with; the gate is chosen once the
            // other end is known.
            let start = end_of(world, &place.key, "").unwrap_or(cell_under(place.point));
            *status = format!(
                "A road from {}: click the ground to plant nodes, and another place to finish.",
                place.name
            );
            self.put_down();
            self.plan = Some(Plan::begin(place.key, start));
            return;
        }
        let road = world
            .doc
            .world()
            .roads
            .iter()
            .filter_map(|road| {
                let line = session.roads.line(&road.from, &road.to)?;
                Some((off_way(at, &line.points), road))
            })
            .filter(|(off, _)| *off <= LINE_REACH * metres)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        match road {
            Some((_, road)) => self.pick(road),
            None => self.put_down(),
        }
    }

    /// Ends the road being drawn at a place.
    fn finish(&mut self, place: PlaceMark, world: &WorldMode, status: &mut String) {
        let Some(plan) = &mut self.plan else { return };
        if place.key == plan.from {
            *status = "A road joins two different places.".to_string();
            return;
        }
        let ends = (
            end_of(world, &plan.from, &place.key),
            end_of(world, &place.key, &plan.from),
        );
        let (Some(start), Some(end)) = ends else {
            *status = format!("{} has no spot on the map.", place.name);
            return;
        };
        (plan.start, plan.end, plan.to) = (start, Some(end), Some(place.key));
        plan.change(plan.nodes.clone());
        *status = "Finding the most walkable way\u{2026}".to_string();
    }

    /// The keys: Escape lets go, Backspace takes back the last node planted.
    pub fn keys(&mut self, ui: &egui::Ui) {
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let pressed = |key| ui.input(|input| input.key_pressed(key));
        if pressed(egui::Key::Escape) {
            self.put_down();
        }
        if self.drawing() && pressed(egui::Key::Backspace) {
            if let Some(plan) = &mut self.plan {
                plan.nodes.pop();
                plan.fit();
            }
        }
    }

    /// The tool's part of the left panel.
    pub fn panel(
        &mut self,
        ui: &mut egui::Ui,
        world: &mut WorldMode,
        session: &Session,
        status: &mut String,
        actions: &mut Vec<WorldAction>,
    ) -> Option<(DVec2, f64)> {
        let mut go = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Undo").clicked() {
                self.held = None;
                actions.push(WorldAction::Undo);
            }
            if ui.button("Redo").clicked() {
                actions.push(WorldAction::Redo);
            }
            let save = egui::Button::new("Save roads");
            if ui.add_enabled(world.doc.is_dirty(), save).clicked() {
                actions.push(WorldAction::Save);
            }
        });
        if self.drawing() {
            ui.label("Click the ground to plant a node, and a place to finish.");
            ui.weak("Backspace takes back the last node. Escape gives up.");
        } else if self.picked.is_none() && self.plan.is_none() {
            ui.label("Click a place to begin a road, or a road to change it.");
        }
        self.about(ui, world, session, status, actions);
        if self.plan.is_none() {
            let roads = &world.doc.world().roads;
            let bare: Vec<&RoadData> = roads
                .iter()
                .filter(|road| road.line.is_empty() && road.shape.len() < 2)
                .collect();
            if !bare.is_empty() {
                egui::CollapsingHeader::new(format!("Roads with no line yet ({})", bare.len()))
                    .show(ui, |ui| {
                        for road in bare {
                            let name = format!(
                                "{} to {}",
                                name_of(world, &road.from),
                                name_of(world, &road.to)
                            );
                            if ui.button(name).clicked() {
                                go = self.look_at(road, world);
                            }
                        }
                    });
            }
        }
        go
    }

    /// Picks a road from the list, and says where to look to see all of it.
    fn look_at(&mut self, road: &RoadData, world: &WorldMode) -> Option<(DVec2, f64)> {
        self.pick(road);
        let a = cell_point(end_of(world, &road.from, &road.to)?);
        let b = cell_point(end_of(world, &road.to, &road.from)?);
        Some((
            (a + b) / 2.0,
            ((a - b).abs().max_element() * 1.8).max(1000.0),
        ))
    }

    /// What the picked road is like, and what can be done to all of it.
    fn about(
        &mut self,
        ui: &mut egui::Ui,
        world: &mut WorldMode,
        session: &Session,
        status: &mut String,
        actions: &mut Vec<WorldAction>,
    ) {
        let Some(plan) = &mut self.plan else { return };
        if plan.changed || plan.to.is_none() {
            if plan.seeking() {
                ui.label("Finding the way\u{2026}");
            }
            return;
        }
        let Some(road) = plan.read.clone() else {
            return;
        };
        ui.strong(format!(
            "{} to {}",
            name_of(world, &road.from),
            name_of(world, &road.to)
        ));
        if road.line.is_empty() {
            ui.label(if road.shape.len() >= 2 {
                "This road only has its line on the strategic map, straight from point to point."
            } else {
                "This road has no line on the map."
            });
        } else {
            ui.label(format!(
                "{:.1} leagues, {} nodes.",
                road.leagues.leagues(),
                plan.nodes.len()
            ));
            if let Some(sum) = plan.sum() {
                ui.label(in_words(&sum));
            }
            ui.weak(
                "Drag a node to move it, or drag the road itself to pull it another way. \
                 Click the road to plant a node, right-click a node to take it out.",
            );
        }
        ui.horizontal_wrapped(|ui| {
            let find = if road.line.is_empty() {
                "Find the way"
            } else {
                "Find it all again"
            };
            if ui
                .button(find)
                .on_hover_text(
                    "Finds the most walkable way between its nodes on the ground as it is now",
                )
                .clicked()
            {
                plan.stretches.clear();
                plan.change(plan.nodes.clone());
                *status = "Finding the most walkable way\u{2026}".to_string();
            }
            if road.shape.len() > 2
                && ui
                    .button("Nodes from the map")
                    .on_hover_text(
                        "Plants nodes along the road's line on the strategic map, \
                         each on the easiest ground near it, and finds the way between them",
                    )
                    .clicked()
            {
                let nodes = map_nodes(&road, &session.ground());
                plan.stretches.clear();
                plan.change(nodes);
                *status = "Finding the most walkable way\u{2026}".to_string();
            }
            if ui.button("Delete road").clicked() {
                if let Some(at) = road_at(&world.doc, &(road.from.clone(), road.to.clone())) {
                    actions.push(WorldAction::SelectRoad(at));
                    actions.push(WorldAction::Delete);
                }
            }
        });
    }

    /// Draws the plan over the ground.
    pub(super) fn paint(&self, painter: &egui::Painter, drape: &Drape, hover: Option<DVec2>) {
        let Some(plan) = &self.plan else { return };
        let line = |points: Vec<DVec2>, wide: f32, colour: egui::Color32| {
            for piece in drape.line(points) {
                painter.add(egui::Shape::line(piece, egui::Stroke::new(wide, colour)));
            }
        };
        for stretch in &plan.stretches {
            match &stretch.way {
                Some(way) => {
                    let points: Vec<DVec2> = way.iter().map(|&cell| cell_point(cell)).collect();
                    line(points.clone(), 5.0, RIM.gamma_multiply(0.6));
                    line(points, 2.5, PICKED);
                }
                None => line(
                    vec![cell_point(stretch.from), cell_point(stretch.to)],
                    1.0,
                    SEEKING.gamma_multiply(0.6),
                ),
            }
        }
        if let (None, Some(at), Some(&last)) = (&plan.to, hover, plan.points().last()) {
            line(vec![cell_point(last), at], 1.0, SEEKING.gamma_multiply(0.4));
        }
        for end in std::iter::once(plan.start).chain(plan.end) {
            if let Some(at) = drape.point(cell_point(end)) {
                painter.circle(at, 5.0, RIM, egui::Stroke::new(2.0, PICKED));
            }
        }
        for (i, &node) in plan.nodes.iter().enumerate() {
            if let Some(at) = drape.point(cell_point(node)) {
                let wide = if self.held == Some(i) { 7.0 } else { 5.5 };
                painter.circle(at, wide, PICKED, egui::Stroke::new(2.0, RIM));
            }
        }
    }
}

/// How far the pointer has gone on the ground since the button went down.
pub(super) fn pressed_off(view: &WorldView, response: &egui::Response) -> DVec2 {
    let Some((now, then)) = response
        .ctx
        .input(|input| Some((input.pointer.interact_pos()?, input.pointer.press_origin()?)))
    else {
        return DVec2::ZERO;
    };
    let rect = response.rect;
    let on = |at: egui::Pos2| {
        let share = DVec2::new(
            f64::from((at.x - rect.left()) / rect.width()),
            f64::from((at.y - rect.top()) / rect.height()),
        );
        // A few points apart, so level ground is near enough.
        view.drawn
            .pick(share, |_| view.drawn.ground, view.drawn.ground + 1.0)
    };
    on(now)
        .zip(on(then))
        .map_or(DVec2::ZERO, |(now, then)| now - then)
}

/// How far the pointer is from a place: nothing at all inside its town.
fn off_place(at: DVec2, cell: WorldCell, mark: &PlaceMark, session: &Session) -> f64 {
    let inside = session
        .stamps
        .footprint(cell)
        .is_some_and(|town| town.place == mark.key);
    if inside {
        0.0
    } else {
        mark.point.distance(at)
    }
}

/// Nodes along a road's line on the strategic map, its ends left out.
fn map_nodes(road: &RoadData, ground: &GroundNow) -> Vec<WorldCell> {
    let line: Vec<MapCell> = road
        .shape
        .iter()
        .map(|&(x, y)| MapCell::new(x, y))
        .collect();
    let few = varif_core::road_shape::simplify(&line, MAP_TOLERANCE);
    let inner = few.len().saturating_sub(1);
    few.iter()
        .take(inner)
        .skip(1)
        .map(|&point| {
            let near = varif_core::map_cell_centre(point);
            easy_ground(&road_ground(ground), near, MAP_NODE_REACH)
        })
        .collect()
}

/// What a road crosses, in a line or two.
fn in_words(sum: &OnTheWay) -> String {
    let mut words = format!("Climbs {} m and drops {} m.", sum.climb, sum.drop);
    if sum.water > 0 {
        words.push_str(&format!(
            " {} over water, on bridges.",
            length(f64::from(sum.water) * CELL)
        ));
    }
    if sum.ledges > 0 {
        words.push_str(&format!(" Needs stairs in {} places.", sum.ledges));
    }
    if sum.town > 0 {
        words.push_str(" It runs through a town: give it a node outside.");
    }
    words
}

#[cfg(test)]
impl RoadTool {
    /// The nodes on the screen, and whether everything is found and laid.
    pub fn state(&self) -> (Vec<WorldCell>, bool) {
        self.plan.as_ref().map_or((Vec::new(), true), |plan| {
            (plan.nodes.clone(), !plan.changed)
        })
    }

    /// Plants a node as the one at `at` along the road.
    pub fn plant(&mut self, at: usize, node: WorldCell) {
        let plan = self.plan.as_mut().expect("a road is picked");
        let mut nodes = plan.nodes.clone();
        nodes.insert(at, node);
        plan.change(nodes);
    }
}
