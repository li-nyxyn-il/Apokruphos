//! World mode's Map view: the strategic map with the world's roads and
//! places on it, and the tools that edit them there.
//!
//! - **Select:** click a place or a road to pick it, drag a place to move
//!   its spot (one undo step a drag), drag the empty map to pan.
//! - **Road:** click a place, then another, to draw a road between them.
//! - **Road shapes** (roadmap step 69): a picked road shows its shape's
//!   points. Drag a point to bend the road (one undo step a drag),
//!   double-click the road to add a point there, right-click a point to take
//!   it out. The ends stay on their places.
//!
//! Scroll zooms about the pointer. Positions are map pixels on the full
//! picture, as `map_layout.ron` gives them. The maths is in plain functions
//! so it can be tested without a screen.

use bevy_egui::egui;
use varif_core::layout::MapLayout;
use varif_core::{Distance, World};

use super::world_mode::{WorldMode, WorldTable};
use crate::render::strategic::{decode_picture, shrink_nearest, MAP_PICTURE, MAP_SIZE};

/// Map pixels to a league, measured on the map: Maphlamar to Klate by Korvus
/// is 80 leagues (`roads.ron`). A drawn road's length starts from this.
/// ASSUMPTION: the design's figure, until the map scale is final.
pub const PIXELS_PER_LEAGUE: f32 = 3.2;

/// How close to a dot a click must land, in screen points.
const PLACE_RADIUS: f32 = 9.0;

/// How close to a road's line a click must land, in screen points.
const ROAD_RADIUS: f32 = 5.0;

const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 6.0;

/// The tool the Map view's pointer uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MapTool {
    #[default]
    Select,
    Road,
}

/// What a drag is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drag {
    /// Moving the place at this index.
    Place(usize),
    /// Moving a point of a road's shape: (road, point).
    Point(usize, usize),
    Pan,
}

/// The Map view's own state: where it looks, the tool, and the picture.
pub struct MapCanvas {
    /// The map pixel at the centre of the view.
    pub centre: egui::Pos2,
    /// Screen points per map pixel.
    pub zoom: f32,
    pub tool: MapTool,
    /// The first place the road tool was clicked on.
    pub road_from: Option<usize>,
    /// Where the map was drawn last frame, on the screen.
    pub rect: Option<egui::Rect>,
    /// The picked point of a road's shape, as (road, point), for dragging
    /// and for the ground preview.
    pub point: Option<(usize, usize)>,
    drag: Option<Drag>,
    picture: Option<egui::TextureHandle>,
    picture_failed: bool,
}

impl Default for MapCanvas {
    fn default() -> Self {
        MapCanvas {
            // The Great Valley, about Yhlgrym.
            centre: egui::pos2(1300.0, 1100.0),
            zoom: 1.0,
            tool: MapTool::Select,
            road_from: None,
            rect: None,
            point: None,
            drag: None,
            picture: None,
            picture_failed: false,
        }
    }
}

impl MapCanvas {
    /// The screen point of map pixel `map`, for a view drawn in `rect`.
    pub fn to_screen(&self, rect: egui::Rect, map: (f32, f32)) -> egui::Pos2 {
        rect.center() + (egui::pos2(map.0, map.1) - self.centre) * self.zoom
    }

    /// The map pixel under screen point `screen`, for a view drawn in `rect`.
    pub fn to_map(&self, rect: egui::Rect, screen: egui::Pos2) -> (f32, f32) {
        let map = self.centre + (screen - rect.center()) / self.zoom;
        (map.x, map.y)
    }

    /// Zooms by `factor`, keeping the map pixel under `screen` where it is.
    pub fn zoom_about(&mut self, rect: egui::Rect, screen: egui::Pos2, factor: f32) {
        let fixed = self.to_map(rect, screen);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.centre = egui::pos2(fixed.0, fixed.1) - (screen - rect.center()) / self.zoom;
    }

    /// Puts map pixel `map` at the centre of the view.
    pub fn look_at(&mut self, map: (f32, f32)) {
        self.centre = egui::pos2(map.0, map.1);
    }

    /// The map picture as a texture, decoded the first time it is asked
    /// for and shrunk to fit the largest texture the screen takes.
    fn picture(&mut self, ctx: &egui::Context) -> Option<egui::TextureId> {
        if self.picture.is_none() && !self.picture_failed {
            match decode_picture(MAP_PICTURE) {
                Ok(image) => {
                    let largest = ctx.input(|input| input.max_texture_side).max(1) as u32;
                    let shrink = MAP_SIZE.x.max(MAP_SIZE.y).div_ceil(largest);
                    let image = if shrink > 1 {
                        shrink_nearest(&image, shrink)
                    } else {
                        image
                    };
                    let size = image.size();
                    let pixels = image.data.as_deref().unwrap_or_default();
                    let colour = egui::ColorImage::from_rgba_unmultiplied(
                        [size.x as usize, size.y as usize],
                        pixels,
                    );
                    self.picture =
                        Some(ctx.load_texture("umbara_map", colour, egui::TextureOptions::NEAREST));
                }
                Err(_) => self.picture_failed = true,
            }
        }
        self.picture.as_ref().map(egui::TextureHandle::id)
    }
}

/// The length of a road drawn between map pixels `a` and `b`, at
/// [`PIXELS_PER_LEAGUE`], in whole leagues and never less than one.
pub fn leagues_between(a: (f32, f32), b: (f32, f32)) -> Distance {
    let pixels = (a.0 - b.0).hypot(a.1 - b.1);
    Distance::from_leagues(((pixels / PIXELS_PER_LEAGUE).round() as u32).max(1))
}

/// The index of the spot nearest `point` and no further than `radius`.
pub fn nearest(spots: &[egui::Pos2], point: egui::Pos2, radius: f32) -> Option<usize> {
    spots
        .iter()
        .enumerate()
        .map(|(index, spot)| (index, spot.distance(point)))
        .filter(|(_, distance)| *distance <= radius)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

/// How far `point` is from the line from `a` to `b`.
pub fn distance_to_segment(point: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let along = b - a;
    let length = along.length_sq();
    if length == 0.0 {
        return point.distance(a);
    }
    let t = ((point - a).dot(along) / length).clamp(0.0, 1.0);
    point.distance(a + along * t)
}

/// Every place's spot on the map, in map pixels, in the world's order.
/// With the world loaded, a place the layout leaves out stands where the
/// game would draw it (beside a neighbour); otherwise it has no spot.
/// A road shape with point `i` moved to `at`, or `None` when `i` is one of
/// its ends, which stay on their places.
pub fn moved_point(shape: &[(i32, i32)], i: usize, at: (i32, i32)) -> Option<Vec<(i32, i32)>> {
    if i == 0 || i + 1 >= shape.len() {
        return None;
    }
    let mut after = shape.to_vec();
    after[i] = at;
    Some(after)
}

/// A road shape with a point added at `at` after point `segment`. A road
/// with no shape gets one from `ends` (its two places' spots) and the new
/// point between them.
pub fn with_point(
    shape: &[(i32, i32)],
    ends: ((i32, i32), (i32, i32)),
    segment: usize,
    at: (i32, i32),
) -> Vec<(i32, i32)> {
    if shape.len() < 2 {
        return vec![ends.0, at, ends.1];
    }
    let mut after = shape.to_vec();
    after.insert((segment + 1).min(shape.len() - 1), at);
    after
}

/// A road shape with point `i` taken out. Its ends stay.
pub fn without_point(shape: &[(i32, i32)], i: usize) -> Result<Vec<(i32, i32)>, String> {
    if i == 0 || i + 1 >= shape.len() {
        return Err("The ends of a road's shape stay on their places.".to_string());
    }
    let mut after = shape.to_vec();
    after.remove(i);
    Ok(after)
}

/// The nearest segment of a line to `point`, with its distance.
fn nearest_segment(line: &[egui::Pos2], point: egui::Pos2) -> Option<(usize, f32)> {
    line.windows(2)
        .enumerate()
        .map(|(i, w)| (i, distance_to_segment(point, w[0], w[1])))
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

pub fn spots(world: &WorldMode) -> Vec<Option<(f32, f32)>> {
    let places = &world.doc.world().places;
    let layout = MapLayout::new(world.doc.layout().clone());
    match world.loaded() {
        Some(loaded) if same_places(loaded, places) => {
            layout.positions(loaded).into_iter().map(Some).collect()
        }
        _ => places
            .iter()
            .map(|place| {
                layout
                    .entries()
                    .get(&place.key)
                    .map(|&(x, y)| (x as f32, y as f32))
            })
            .collect(),
    }
}

fn same_places(loaded: &World, places: &[varif_core::Place]) -> bool {
    loaded.places.len() == places.len()
        && loaded
            .places
            .iter()
            .zip(places)
            .all(|(a, b)| a.key == b.key)
}

/// Colours of the marks. Placeholders, as the game's are.
const ROAD_COLOUR: egui::Color32 = egui::Color32::from_rgb(90, 62, 36);
const DOT_COLOUR: egui::Color32 = egui::Color32::from_rgb(237, 222, 179);
const PICKED_COLOUR: egui::Color32 = egui::Color32::from_rgb(255, 209, 51);
const RIM_COLOUR: egui::Color32 = egui::Color32::from_rgb(20, 15, 12);

/// The Map view: its tool bar, then the map.
pub fn map_view(ui: &mut egui::Ui, world: &mut WorldMode, status: &mut String) {
    tool_bar(ui, world);
    let (rect, response) =
        ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
    world.map.rect = Some(rect);
    let scene = MapScene::new(world, rect);
    use_pointer(ui, &response, world, status, &scene);
    paint_map(ui, &response, world, &scene);
}

/// The Map view's tool bar: the tools, the 3D preview, and a hint.
fn tool_bar(ui: &mut egui::Ui, world: &mut WorldMode) {
    ui.horizontal(|ui| {
        let canvas = &mut world.map;
        for (tool, label) in [(MapTool::Select, "Select"), (MapTool::Road, "Draw road")] {
            if ui.selectable_label(canvas.tool == tool, label).clicked() {
                canvas.tool = tool;
                canvas.road_from = None;
            }
        }
        ui.separator();
        ui.toggle_value(&mut world.preview.open, "3D preview");
        let canvas = &mut world.map;
        ui.separator();
        ui.weak(match (canvas.tool, canvas.road_from) {
            (MapTool::Select, _) if world.table == WorldTable::Roads => {
                "Drag a road's point to bend it; double-click the road to add one; right-click a point to take it out."
            }
            (MapTool::Select, _) => "Click to pick; drag a place to move it; drag the map to pan.",
            (MapTool::Road, None) => "Click the place the road starts at.",
            (MapTool::Road, Some(_)) => "Click the place it goes to (Esc to stop).",
        });
    });
}

/// Where everything on the map is drawn this frame, for the pointer to hit
/// and the painter to draw.
struct MapScene {
    rect: egui::Rect,
    /// Each place's map spot, if it has one.
    spots: Vec<Option<(f32, f32)>>,
    /// Each place's spot on the screen.
    screen: Vec<Option<egui::Pos2>>,
    /// The screen spots, with a place that has none far away.
    hit_spots: Vec<egui::Pos2>,
    /// Each road's line on the screen: its shape, or straight between its
    /// places when it has none.
    lines: Vec<Vec<egui::Pos2>>,
    /// The picked road, when its inner shape points can be dragged.
    picked: Option<usize>,
}

/// A point no place or shape point is near.
const FAR: egui::Pos2 = egui::pos2(f32::MAX, f32::MAX);

impl MapScene {
    fn new(world: &WorldMode, rect: egui::Rect) -> Self {
        let spots = spots(world);
        let screen: Vec<Option<egui::Pos2>> = spots
            .iter()
            .map(|spot| spot.map(|at| world.map.to_screen(rect, at)))
            .collect();
        let hit_spots: Vec<egui::Pos2> = screen.iter().map(|s| s.unwrap_or(FAR)).collect();
        let doc = &world.doc;
        let index_of = |key: &str| doc.world().places.iter().position(|p| p.key == key);
        let lines = doc
            .world()
            .roads
            .iter()
            .map(|road| {
                if road.shape.len() >= 2 {
                    road.shape
                        .iter()
                        .map(|&(x, y)| world.map.to_screen(rect, (x as f32, y as f32)))
                        .collect()
                } else {
                    let a = index_of(&road.from).and_then(|i| screen.get(i).copied().flatten());
                    let b = index_of(&road.to).and_then(|i| screen.get(i).copied().flatten());
                    a.zip(b).map(|(a, b)| vec![a, b]).unwrap_or_default()
                }
            })
            .collect();
        let picked = (world.table == WorldTable::Roads && world.map.tool == MapTool::Select)
            .then_some(world.road)
            .flatten()
            .filter(|&road| {
                doc.world()
                    .roads
                    .get(road)
                    .is_some_and(|r| r.shape.len() >= 2)
            });
        MapScene {
            rect,
            spots,
            screen,
            hit_spots,
            lines,
            picked,
        }
    }

    /// The place under `point`.
    fn place_under(&self, point: egui::Pos2) -> Option<usize> {
        nearest(&self.hit_spots, point, PLACE_RADIUS)
    }

    /// The road under `point`, the nearest when several are.
    fn road_under(&self, point: egui::Pos2) -> Option<usize> {
        self.lines
            .iter()
            .enumerate()
            .filter_map(|(index, line)| Some((index, nearest_segment(line, point)?.1)))
            .filter(|(_, distance)| *distance <= ROAD_RADIUS)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index)
    }

    /// The picked road's inner shape point under `at`, as (road, point).
    fn point_under(&self, at: egui::Pos2) -> Option<(usize, usize)> {
        let road = self.picked?;
        let line = &self.lines[road];
        let mut inner: Vec<egui::Pos2> = vec![FAR; line.len()];
        inner[1..line.len() - 1].copy_from_slice(&line[1..line.len() - 1]);
        nearest(&inner, at, PLACE_RADIUS).map(|i| (road, i))
    }
}

/// Wheel zoom, drags of places, shape points and the map, clicks, and the
/// double and right clicks that add and take out shape points.
fn use_pointer(
    ui: &egui::Ui,
    response: &egui::Response,
    world: &mut WorldMode,
    status: &mut String,
    scene: &MapScene,
) {
    let rect = scene.rect;
    if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        world.map.road_from = None;
    }
    if response.hovered() {
        let scroll = ui.input(|input| input.smooth_scroll_delta.y);
        if scroll != 0.0 {
            if let Some(pointer) = response.hover_pos() {
                world.map.zoom_about(rect, pointer, (scroll * 0.002).exp());
            }
        }
    }
    if response.drag_started() {
        let pressed = ui.input(|input| input.pointer.press_origin());
        let on = pressed.and_then(|p| scene.place_under(p));
        let point = pressed.and_then(|p| scene.point_under(p));
        let drag = match (world.map.tool, on) {
            _ if point.is_some() => {
                let (road, i) = point.expect("checked");
                // The whole drag is one undo step.
                world.doc.begin_typing();
                world.map.point = Some((road, i));
                Drag::Point(road, i)
            }
            (MapTool::Select, Some(place)) => {
                // The whole drag is one undo step.
                world.doc.begin_typing();
                world.table = WorldTable::Places;
                world.place = Some(place);
                Drag::Place(place)
            }
            _ => Drag::Pan,
        };
        world.map.drag = Some(drag);
    }
    if response.dragged() {
        match world.map.drag {
            Some(Drag::Place(place)) => {
                if let Some(pointer) = response.interact_pointer_pos() {
                    let (x, y) = world.map.to_map(scene.rect, pointer);
                    let at = (
                        (x.round() as i32).clamp(0, MAP_SIZE.x as i32 - 1),
                        (y.round() as i32).clamp(0, MAP_SIZE.y as i32 - 1),
                    );
                    let key = world.doc.world().places[place].key.clone();
                    if let Err(message) = world.doc.set_layout(&key, Some(at)) {
                        *status = message;
                    }
                }
            }
            Some(Drag::Point(road, i)) => {
                if let Some(pointer) = response.interact_pointer_pos() {
                    let (x, y) = world.map.to_map(scene.rect, pointer);
                    let at = (
                        (x.round() as i32).clamp(0, MAP_SIZE.x as i32 - 1),
                        (y.round() as i32).clamp(0, MAP_SIZE.y as i32 - 1),
                    );
                    let mut after = world.doc.world().roads[road].clone();
                    if let Some(shape) = moved_point(&after.shape, i, at) {
                        if shape != after.shape {
                            after.shape = shape;
                            if let Err(message) = world.doc.set_road(road, after) {
                                *status = message;
                            }
                        }
                    }
                }
            }
            Some(Drag::Pan) => {
                let zoom = world.map.zoom;
                world.map.centre -= response.drag_delta() / zoom;
            }
            None => {}
        }
    }
    if response.drag_stopped() {
        if let Some(Drag::Point(road, i)) = world.map.drag {
            world.doc.end_typing();
            *status = bent_status(&world.doc.world().roads[road], i);
        }
        if let Some(Drag::Place(place)) = world.map.drag {
            world.doc.end_typing();
            let place = &world.doc.world().places[place];
            if let Some((x, y)) = world.doc.layout().get(&place.key) {
                *status = format!("Moved {} to ({x}, {y}). It is not saved yet.", place.key);
            }
        }
        world.map.drag = None;
    }
    if response.clicked() {
        if let Some(pointer) = response.interact_pointer_pos() {
            if let Some(point) = scene.point_under(pointer) {
                world.map.point = Some(point);
            } else {
                let road = scene.road_under(pointer);
                let place = scene.place_under(pointer);
                if road != world.road || place.is_some() {
                    world.map.point = None;
                }
                click(world, status, place, road, &scene.spots);
            }
        }
    }
    add_point_on_double_click(response, world, status, scene);
    take_point_on_right_click(response, world, status, scene);
}

/// Double-click on the picked road adds a shape point there.
fn add_point_on_double_click(
    response: &egui::Response,
    world: &mut WorldMode,
    status: &mut String,
    scene: &MapScene,
) {
    if response.double_clicked() && world.map.tool == MapTool::Select {
        if let (Some(road), Some(pointer)) = (world.road, response.interact_pointer_pos()) {
            if world.table == WorldTable::Roads {
                if let Some((segment, distance)) = scene
                    .lines
                    .get(road)
                    .and_then(|l| nearest_segment(l, pointer))
                {
                    if distance <= ROAD_RADIUS {
                        let (x, y) = world.map.to_map(scene.rect, pointer);
                        let at = (x.round() as i32, y.round() as i32);
                        let mut after = world.doc.world().roads[road].clone();
                        let ends = road_ends(&world.doc, &scene.spots, road);
                        if let Some(ends) = ends.or_else(|| {
                            (after.shape.len() >= 2)
                                .then(|| (after.shape[0], after.shape[after.shape.len() - 1]))
                        }) {
                            after.shape = with_point(&after.shape, ends, segment, at);
                            let index = after.shape.iter().position(|&p| p == at);
                            match world.doc.set_road(road, after) {
                                Ok(()) => {
                                    world.map.point = index.map(|i| (road, i));
                                    *status =
                                        "Added a point to the road's shape. It is not saved yet."
                                            .to_string();
                                }
                                Err(message) => *status = message,
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Right-click on a shape point takes it out.
fn take_point_on_right_click(
    response: &egui::Response,
    world: &mut WorldMode,
    status: &mut String,
    scene: &MapScene,
) {
    if response.secondary_clicked() {
        if let Some((road, i)) = response
            .interact_pointer_pos()
            .and_then(|p| scene.point_under(p))
        {
            let mut after = world.doc.world().roads[road].clone();
            match without_point(&after.shape, i) {
                Ok(shape) => {
                    after.shape = shape;
                    *status = match world.doc.set_road(road, after) {
                        Ok(()) => {
                            "Took a point out of the road's shape. It is not saved yet.".to_string()
                        }
                        Err(message) => message,
                    };
                    world.map.point = None;
                }
                Err(message) => *status = message,
            }
        }
    }
}

/// The picture, the roads, the picked road's shape points and the places.
fn paint_map(ui: &egui::Ui, response: &egui::Response, world: &mut WorldMode, scene: &MapScene) {
    let painter = ui.painter_at(scene.rect);
    painter.rect_filled(scene.rect, 0.0, egui::Color32::from_rgb(24, 22, 30));
    if let Some(picture) = world.map.picture(ui.ctx()) {
        let corners = egui::Rect::from_min_max(
            world.map.to_screen(scene.rect, (0.0, 0.0)),
            world
                .map
                .to_screen(scene.rect, (MAP_SIZE.x as f32, MAP_SIZE.y as f32)),
        );
        let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        painter.image(picture, corners, whole, egui::Color32::WHITE);
    }
    let picked_road = (world.table == WorldTable::Roads)
        .then_some(world.road)
        .flatten();
    for (index, line) in scene.lines.iter().enumerate() {
        let (width, colour) = if picked_road == Some(index) {
            (3.0, PICKED_COLOUR)
        } else {
            (1.5, ROAD_COLOUR)
        };
        painter.add(egui::Shape::line(
            line.clone(),
            egui::Stroke::new(width, colour),
        ));
    }
    if let Some(road) = scene.picked {
        let line = &scene.lines[road];
        for (i, at) in line.iter().enumerate().take(line.len() - 1).skip(1) {
            let on = world.map.point == Some((road, i));
            let side = if on { 7.0 } else { 5.0 };
            painter.rect_filled(
                egui::Rect::from_center_size(*at, egui::vec2(side, side)),
                0.0,
                if on { DOT_COLOUR } else { PICKED_COLOUR },
            );
        }
    }
    let picked_place = (world.table == WorldTable::Places)
        .then_some(world.place)
        .flatten();
    let hovered = response.hover_pos().and_then(|p| scene.place_under(p));
    let labels = world.map.zoom >= 1.5;
    for (index, place) in world.doc.world().places.iter().enumerate() {
        let Some(at) = scene.screen[index] else {
            continue;
        };
        let picked = picked_place == Some(index) || world.map.road_from == Some(index);
        let colour = if picked { PICKED_COLOUR } else { DOT_COLOUR };
        let radius = if picked { 5.0 } else { 4.0 };
        if world.doc.layout().contains_key(&place.key) {
            painter.circle(at, radius, colour, egui::Stroke::new(1.0, RIM_COLOUR));
        } else {
            // Not in the layout: drawn where the game would put it, hollow.
            painter.circle_stroke(at, radius, egui::Stroke::new(2.0, colour));
        }
        if labels || picked || hovered == Some(index) {
            painter.text(
                at + egui::vec2(7.0, -7.0),
                egui::Align2::LEFT_BOTTOM,
                &place.name,
                egui::FontId::proportional(13.0),
                DOT_COLOUR,
            );
        }
    }
}

/// The map spots of a road's two places, when both have one.
fn road_ends(
    doc: &super::world_doc::WorldDoc,
    spots: &[Option<(f32, f32)>],
    road: usize,
) -> Option<((i32, i32), (i32, i32))> {
    let r = &doc.world().roads[road];
    let spot = |key: &str| {
        let i = doc.world().places.iter().position(|p| p.key == key)?;
        spots
            .get(i)
            .copied()
            .flatten()
            .map(|(x, y)| (x.round() as i32, y.round() as i32))
    };
    spot(&r.from).zip(spot(&r.to))
}

/// The status after bending a road: where the point went, and the drawn
/// length beside the road's own leagues, which a bend does not change.
fn bent_status(road: &varif_core::RoadData, i: usize) -> String {
    let (x, y) = road.shape[i];
    format!(
        "Moved point {i} of the {} to {} road to ({x}, {y}). Its drawn length is now {:.1} leagues; the road says {:.1}. Not saved yet.",
        road.from,
        road.to,
        varif_core::shape_distance(&road.shape).leagues(),
        road.leagues.leagues()
    )
}

/// A click on the map: on a place, a road or nothing, with the tool in use.
fn click(
    world: &mut WorldMode,
    status: &mut String,
    place: Option<usize>,
    road: Option<usize>,
    spots: &[Option<(f32, f32)>],
) {
    match world.map.tool {
        MapTool::Select => {
            if let Some(place) = place {
                world.table = WorldTable::Places;
                world.place = Some(place);
            } else if let Some(road) = road {
                world.table = WorldTable::Roads;
                world.road = Some(road);
            }
        }
        MapTool::Road => match (world.map.road_from, place) {
            (_, None) => world.map.road_from = None,
            (None, Some(from)) => world.map.road_from = Some(from),
            (Some(from), Some(to)) if from == to => {}
            (Some(from), Some(to)) => {
                let leagues = match (spots[from], spots[to]) {
                    (Some(a), Some(b)) => leagues_between(a, b),
                    _ => Distance::from_leagues(super::world_doc::NEW_ROAD_LEAGUES),
                };
                match world.doc.new_road_between(from, to, leagues) {
                    Ok(index) => {
                        let road = &world.doc.world().roads[index];
                        *status = format!(
                            "Added a road from {} to {}, {} leagues. It is not saved yet.",
                            road.from,
                            road.to,
                            road.leagues.leagues()
                        );
                        world.road = Some(index);
                        // Chain on from where this road ended.
                        world.map.road_from = Some(to);
                    }
                    Err(message) => *status = message,
                }
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::logic::{scratch_dir, TEST_MAIN};
    use crate::editor::EditorState;

    fn rect() -> egui::Rect {
        egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(800.0, 600.0))
    }

    /// Screen and map points turn into each other, the centre of the map
    /// is the centre of the view, and zooming keeps the point under the
    /// pointer, up to the most zoom.
    #[test]
    fn screen_and_map_points_turn_into_each_other_and_zoom_about_the_pointer() {
        let canvas = MapCanvas {
            zoom: 2.5,
            ..MapCanvas::default()
        };
        let map = (1386.0, 1054.0);
        let screen = canvas.to_screen(rect(), map);
        let back = canvas.to_map(rect(), screen);
        assert!((back.0 - map.0).abs() < 1e-3 && (back.1 - map.1).abs() < 1e-3);
        assert_eq!(canvas.to_screen(rect(), (1300.0, 1100.0)), rect().center());

        let mut canvas = MapCanvas::default();
        let pointer = egui::pos2(300.0, 200.0);
        let before = canvas.to_map(rect(), pointer);
        canvas.zoom_about(rect(), pointer, 2.0);
        assert_eq!(canvas.zoom, 2.0);
        let after = canvas.to_map(rect(), pointer);
        assert!((after.0 - before.0).abs() < 1e-3 && (after.1 - before.1).abs() < 1e-3);
        canvas.zoom_about(rect(), pointer, 1000.0);
        assert_eq!(canvas.zoom, MAX_ZOOM);
    }

    #[test]
    fn a_drawn_road_is_as_long_as_the_map_says() {
        // 32 pixels at 3.2 to the league.
        assert_eq!(
            leagues_between((0.0, 0.0), (32.0, 0.0)),
            Distance::from_leagues(10)
        );
        assert_eq!(
            leagues_between((5.0, 5.0), (5.0, 5.0)),
            Distance::from_leagues(1)
        );
    }

    #[test]
    fn a_click_finds_the_nearest_dot_or_line_within_reach() {
        let spots = [egui::pos2(0.0, 0.0), egui::pos2(10.0, 0.0)];
        assert_eq!(nearest(&spots, egui::pos2(7.0, 1.0), 9.0), Some(1));
        assert_eq!(nearest(&spots, egui::pos2(50.0, 50.0), 9.0), None);
        let (a, b) = (egui::pos2(0.0, 0.0), egui::pos2(100.0, 0.0));
        assert_eq!(distance_to_segment(egui::pos2(50.0, 4.0), a, b), 4.0);
        assert_eq!(distance_to_segment(egui::pos2(-3.0, 4.0), a, b), 5.0);
    }

    // ---- The view, headless, with a pointer ----

    const LAYOUT: &str = include_str!("../../../../data/map_layout.ron");

    struct Screen {
        ctx: egui::Context,
        time: f64,
    }

    impl Screen {
        fn new() -> Screen {
            Screen {
                ctx: egui::Context::default(),
                time: 0.0,
            }
        }

        /// One frame with these pointer events.
        fn frame(&mut self, state: &mut EditorState, events: Vec<egui::Event>) {
            self.time += 0.1;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 800.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let EditorState { world, status, .. } = state;
            let mut output = self.ctx.run_ui(input, |ui| {
                map_view(ui, world, status);
            });
            output.textures_delta.clear();
        }

        fn press(&mut self, state: &mut EditorState, at: egui::Pos2, pressed: bool) {
            self.frame(
                state,
                vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }

        fn move_to(&mut self, state: &mut EditorState, at: egui::Pos2) {
            self.frame(state, vec![egui::Event::PointerMoved(at)]);
        }

        fn click(&mut self, state: &mut EditorState, at: egui::Pos2) {
            self.move_to(state, at);
            self.press(state, at, true);
            self.press(state, at, false);
        }
    }

    fn state() -> (EditorState, crate::editor::logic::ScratchDir) {
        let dir = scratch_dir();
        let mut state = EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf())
            .unwrap()
            .0;
        let world = state.world.doc.world().clone();
        state.world.doc = super::super::world_doc::WorldDoc::with_layout(world, LAYOUT).unwrap();
        state.refresh_world_problems();
        (state, dir)
    }

    /// Where a place's dot is on the screen, as last drawn.
    fn dot(state: &EditorState, key: &str) -> egui::Pos2 {
        let &(x, y) = state.world.doc.layout().get(key).unwrap();
        state
            .world
            .map
            .to_screen(state.world.map.rect.unwrap(), (x as f32, y as f32))
    }

    fn place_index(state: &EditorState, key: &str) -> usize {
        state
            .world
            .doc
            .world()
            .places
            .iter()
            .position(|p| p.key == key)
            .unwrap()
    }

    #[test]
    fn shape_points_move_add_and_go_but_the_ends_stay() {
        let shape = [(0, 0), (5, 0), (10, 0)];
        assert_eq!(
            moved_point(&shape, 1, (5, 3)),
            Some(vec![(0, 0), (5, 3), (10, 0)])
        );
        assert_eq!(moved_point(&shape, 0, (1, 1)), None);
        assert_eq!(moved_point(&shape, 2, (1, 1)), None);
        assert_eq!(
            with_point(&shape, ((0, 0), (10, 0)), 1, (8, 2)),
            vec![(0, 0), (5, 0), (8, 2), (10, 0)]
        );
        assert_eq!(
            with_point(&[], ((0, 0), (10, 0)), 0, (4, 4)),
            vec![(0, 0), (4, 4), (10, 0)]
        );
        assert_eq!(without_point(&shape, 1), Ok(vec![(0, 0), (10, 0)]));
        assert!(without_point(&shape, 2).is_err());
    }

    #[test]
    fn dragging_a_shape_point_bends_the_road_in_one_undo_step() {
        let (mut state, _dir) = state();
        let roads = &state.world.doc.world().roads;
        let road = roads
            .iter()
            .position(|r| r.from == "falls" && r.to == "yhlgrym")
            .unwrap();
        let p = roads[road].shape[1];
        state.world.table = WorldTable::Roads;
        state.world.road = Some(road);
        state.world.map.zoom = 6.0;
        state.world.map.look_at((p.0 as f32, p.1 as f32));
        let mut screen = Screen::new();
        screen.frame(&mut state, Vec::new());
        let start = state
            .world
            .map
            .to_screen(state.world.map.rect.unwrap(), (p.0 as f32, p.1 as f32));
        screen.move_to(&mut state, start);
        screen.press(&mut state, start, true);
        for step in 1..=5 {
            screen.move_to(&mut state, start + egui::vec2(6.0 * step as f32, 0.0));
        }
        screen.press(&mut state, start + egui::vec2(30.0, 0.0), false);

        // At zoom 6, 30 screen points are 5 map pixels.
        assert_eq!(state.world.doc.world().roads[road].shape[1], (p.0 + 5, p.1));
        assert!(state.status.contains("Moved point 1"), "{}", state.status);
        assert_eq!(state.world.doc.undo(), Ok(true));
        assert_eq!(state.world.doc.world().roads[road].shape[1], p);
    }

    #[test]
    fn dragging_a_place_moves_its_dot_in_one_undo_step() {
        let (mut state, _dir) = state();
        let mut screen = Screen::new();
        screen.frame(&mut state, Vec::new());
        let start = dot(&state, "atzhaim");
        screen.move_to(&mut state, start);
        screen.press(&mut state, start, true);
        for step in 1..=4 {
            screen.move_to(
                &mut state,
                start + egui::vec2(10.0 * step as f32, 5.0 * step as f32),
            );
        }
        screen.press(&mut state, start + egui::vec2(40.0, 20.0), false);

        // At zoom 1 a screen point is a map pixel.
        assert_eq!(state.world.doc.layout().get("atzhaim"), Some(&(1426, 1074)));
        assert_eq!(state.world.place, Some(place_index(&state, "atzhaim")));
        assert_eq!(dot(&state, "atzhaim"), start + egui::vec2(40.0, 20.0));
        assert!(state.world.doc.is_dirty());
        assert!(state.status.contains("Moved atzhaim"), "{}", state.status);

        assert_eq!(state.world.doc.undo(), Ok(true));
        assert_eq!(state.world.doc.layout().get("atzhaim"), Some(&(1386, 1054)));
        assert!(!state.world.doc.is_dirty());
    }

    #[test]
    fn dragging_the_empty_map_pans_it() {
        let (mut state, _dir) = state();
        let mut screen = Screen::new();
        screen.frame(&mut state, Vec::new());
        let empty = egui::pos2(60.0, 700.0);
        let before = state.world.map.centre;
        screen.move_to(&mut state, empty);
        screen.press(&mut state, empty, true);
        screen.move_to(&mut state, empty + egui::vec2(20.0, 0.0));
        screen.move_to(&mut state, empty + egui::vec2(40.0, 0.0));
        screen.press(&mut state, empty + egui::vec2(40.0, 0.0), false);
        assert!(state.world.map.centre.x < before.x - 30.0);
        assert!(!state.world.doc.is_dirty());
    }

    #[test]
    fn the_road_tool_joins_the_two_places_clicked() {
        let (mut state, _dir) = state();
        let mut screen = Screen::new();
        screen.frame(&mut state, Vec::new());
        state.world.map.tool = MapTool::Road;
        // Both places in view.
        state.world.map.look_at((1580.0, 760.0));
        screen.frame(&mut state, Vec::new());
        let roads = state.world.doc.world().roads.len();
        let coplahaim = dot(&state, "coplahaim");
        let khoratzh = dot(&state, "khoratzh");
        screen.click(&mut state, coplahaim);
        assert_eq!(
            state.world.map.road_from,
            Some(place_index(&state, "coplahaim"))
        );
        screen.click(&mut state, khoratzh);

        let world = state.world.doc.world();
        assert_eq!(world.roads.len(), roads + 1, "{}", state.status);
        let road = &world.roads[roads];
        assert_eq!(
            (road.from.as_str(), road.to.as_str()),
            ("coplahaim", "khoratzh")
        );
        // (1594, 794) to (1578, 662) is about 133 pixels: 42 leagues.
        assert_eq!(road.leagues, Distance::from_leagues(42));
        assert_eq!(state.world.road, Some(roads));

        // A click on the empty map stops the tool.
        screen.click(&mut state, egui::pos2(60.0, 700.0));
        assert_eq!(state.world.map.road_from, None);
    }

    #[test]
    fn a_click_picks_a_place_or_a_road() {
        let (mut state, _dir) = state();
        let mut screen = Screen::new();
        screen.frame(&mut state, Vec::new());
        let heedhaim = dot(&state, "heedhaim");
        screen.click(&mut state, heedhaim);
        assert_eq!(state.world.table, WorldTable::Places);
        assert_eq!(state.world.place, Some(place_index(&state, "heedhaim")));

        // Half way along the road from Sthepenhall to Ayin-lil, which has no
        // shape, so it is drawn straight.
        let middle = dot(&state, "sthepenhall").lerp(dot(&state, "ayin-lil"), 0.5);
        screen.click(&mut state, middle);
        assert_eq!(state.world.table, WorldTable::Roads);
        let road = &state.world.doc.world().roads[state.world.road.unwrap()];
        assert_eq!(
            (road.from.as_str(), road.to.as_str()),
            ("sthepenhall", "ayin-lil")
        );
        assert!(!state.world.doc.is_dirty());
    }
}
