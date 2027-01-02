//! What the world view draws over the ground: the places' names, the roads,
//! the towns' edges, the chunk grid, the brush, and the words along the
//! bottom that say where the pointer is.

use bevy::math::{DVec2, DVec3};
use bevy_egui::egui;
use varif_core::{biome_of, is_water, ChunkCoord, MapCell, Water, WorldCell, CHUNK_SIZE};

use super::camera::{cell_point, cell_under, ViewCamera, CELL};
use super::{length, level_for, Tool, WorldView, MILE};
use crate::editor::terrain_mode::{GroundNow, Session};
use crate::editor::world_map;
use crate::editor::world_mode::WorldMode;

const ROAD: egui::Color32 = egui::Color32::from_rgb(250, 205, 120);
const RIVER: egui::Color32 = egui::Color32::from_rgb(95, 165, 215);
const RIM: egui::Color32 = egui::Color32::from_rgb(20, 15, 12);
const NAME: egui::Color32 = egui::Color32::from_rgb(250, 240, 215);
const TOWN: egui::Color32 = egui::Color32::from_rgb(255, 130, 90);
const GRID: egui::Color32 = egui::Color32::from_rgba_premultiplied(60, 60, 60, 60);
const HAND: egui::Color32 = egui::Color32::WHITE;

/// A place as the view shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceMark {
    pub key: String,
    pub name: String,
    pub point: DVec2,
    /// How wide a view holds it, in metres.
    pub across: f64,
    /// True where a town is laid out.
    pub built: bool,
}

/// Every place on the map: at the middle of its town where it has one, or
/// else at its spot on the strategic map.
pub fn place_marks(world: &WorldMode, session: &Session) -> Vec<PlaceMark> {
    let places = &world.doc.world().places;
    let spots = world_map::spots(world);
    let marks = places.iter().zip(spots).filter_map(|(place, spot)| {
        let town = session.stamps.stamps.iter().find(|s| s.place == place.key);
        let (point, across) = match town {
            Some(town) => {
                let middle = town.origin.offset(town.width / 2, town.depth / 2);
                let wide = f64::from(town.width.max(town.depth)) * CELL;
                (cell_point(middle), wide * 1.5)
            }
            None => {
                let (x, y) = spot?;
                let cell = varif_core::map_cell_centre(MapCell::new(x as i32, y as i32));
                (cell_point(cell), 3000.0)
            }
        };
        Some(PlaceMark {
            key: place.key.clone(),
            name: place.name.clone(),
            point,
            across,
            built: town.is_some(),
        })
    });
    marks.collect()
}

/// The lines laid on the ground, kept while the view stands still.
#[derive(Default)]
pub struct Marks {
    drawn_from: Option<(ViewCamera, f64, egui::Rect, super::Show, [usize; 2], Water)>,
    roads: Vec<Vec<egui::Pos2>>,
    rivers: Vec<Vec<egui::Pos2>>,
    towns: Vec<Vec<egui::Pos2>>,
    grid: Vec<Vec<egui::Pos2>>,
}

/// The ground as drawn, and the way from it to the screen.
pub(super) struct Drape<'a> {
    ground: &'a GroundNow,
    camera: ViewCamera,
    tall: f64,
    level: u8,
    rect: egui::Rect,
}

impl Drape<'_> {
    pub(super) fn point(&self, at: DVec2) -> Option<egui::Pos2> {
        self.raised(at, 0.0)
    }

    /// Metres of ground to a point of the screen, at the middle of the view.
    pub(super) fn metres_per_pixel(&self) -> f64 {
        let tall = f64::from(self.rect.height());
        self.camera.metres_per_pixel(self.camera.distance, tall)
    }

    /// A point so many metres above the ground.
    pub(super) fn raised(&self, at: DVec2, up: f64) -> Option<egui::Pos2> {
        let metres = self.ground.metres(cell_under(at), self.level) + up as f32;
        let high = f64::from(metres).max(0.0) * self.tall;
        let share = self.camera.project(DVec3::new(at.x, high, at.y))?;
        // Far off the picture is as good as behind it, and safe to draw to.
        if share.abs().max_element() > 20.0 {
            return None;
        }
        Some(egui::pos2(
            self.rect.left() + share.x as f32 * self.rect.width(),
            self.rect.top() + share.y as f32 * self.rect.height(),
        ))
    }

    /// A line laid over the ground, in the pieces that are in view.
    pub(super) fn line(&self, points: impl IntoIterator<Item = DVec2>) -> Vec<Vec<egui::Pos2>> {
        let mut pieces = Vec::new();
        let mut piece: Vec<egui::Pos2> = Vec::new();
        let mut last: Option<DVec2> = None;
        let mut put = |at: Option<egui::Pos2>, piece: &mut Vec<egui::Pos2>| match at {
            Some(at) => piece.push(at),
            None if piece.len() > 1 => pieces.push(std::mem::take(piece)),
            None => piece.clear(),
        };
        for next in points {
            let Some(from) = last.replace(next) else {
                put(self.point(next), &mut piece);
                continue;
            };
            let Some((enter, leave)) = self.near(from, next) else {
                put(None, &mut piece);
                continue;
            };
            if enter > 0.0 {
                put(None, &mut piece);
                put(self.point(from.lerp(next, enter)), &mut piece);
            }
            let long = from.distance(next) * (leave - enter);
            let steps = (long / (self.camera.distance * 0.025))
                .ceil()
                .clamp(1.0, 240.0);
            for n in 1..=steps as usize {
                let t = enter + (leave - enter) * n as f64 / steps;
                put(self.point(from.lerp(next, t)), &mut piece);
            }
            if leave < 1.0 {
                put(None, &mut piece);
            }
        }
        put(None, &mut piece);
        pieces
    }

    /// The share of the stretch from `a` to `b` near enough to be seen.
    fn near(&self, a: DVec2, b: DVec2) -> Option<(f64, f64)> {
        let reach = self.camera.distance * 5.0;
        let (from, along) = (a - self.camera.focus, b - a);
        // Where |from + along t| = reach.
        let (p, q, r) = (
            along.length_squared(),
            from.dot(along),
            from.length_squared() - reach * reach,
        );
        if p == 0.0 {
            return (r <= 0.0).then_some((0.0, 1.0));
        }
        let root = q * q - p * r;
        if root <= 0.0 {
            return None;
        }
        let (enter, leave) = ((-q - root.sqrt()) / p, (-q + root.sqrt()) / p);
        (enter < 1.0 && leave > 0.0).then_some((enter.max(0.0), leave.min(1.0)))
    }

    /// The outline of a rectangle of cells, `size` from its first cell.
    fn outline(&self, first: WorldCell, (width, depth): (i32, i32)) -> Vec<Vec<egui::Pos2>> {
        let at = |x: i32, y: i32| DVec2::new(f64::from(first.x + x), f64::from(first.y + y)) * CELL;
        self.line([
            at(0, 0),
            at(width, 0),
            at(width, depth),
            at(0, depth),
            at(0, 0),
        ])
    }
}

/// Draws it all. `reach` is the brush's radius in cells, when one is held.
pub fn paint(
    painter: &egui::Painter,
    rect: egui::Rect,
    view: &mut WorldView,
    session: &Session,
    world: &WorldMode,
    reach: Option<u32>,
) {
    let ground = session.ground();
    let camera = view.drawn;
    let drape = Drape {
        ground: &ground,
        camera,
        tall: view.drawn_tall,
        level: level_for(&camera),
        rect,
    };
    // The roads are shared, and changing one makes a new set of them. So are
    // the towns.
    let roads = std::sync::Arc::as_ptr(&session.roads) as usize;
    let laid = [roads, std::sync::Arc::as_ptr(&session.stamps) as usize];
    let water = ground.maps.water.clone();
    let from = Some((camera, view.drawn_tall, rect, view.show, laid, water));
    if view.marks.drawn_from != from {
        view.marks = Marks {
            drawn_from: from,
            ..Marks::lay(&drape, session, view.show)
        };
    }
    let marks = &view.marks;
    let lines = |lines: &[Vec<egui::Pos2>], wide: f32, colour: egui::Color32| {
        for line in lines {
            painter.add(egui::Shape::line(
                line.clone(),
                egui::Stroke::new(wide, colour),
            ));
        }
    };
    lines(&marks.grid, 1.0, GRID);
    lines(&marks.rivers, 1.8, RIVER);
    // Close to, the road itself shows, and the line would hide it.
    if camera.distance > 1500.0 {
        lines(&marks.roads, 3.5, RIM.gamma_multiply(0.6));
        lines(&marks.roads, 1.6, ROAD);
    } else {
        lines(&marks.roads, 1.0, ROAD.gamma_multiply(0.7));
    }
    lines(&marks.towns, 1.5, TOWN);

    view.roads.paint(painter, &drape, view.hover);
    view.water.paint(painter, &drape, view.hover);
    if view.tool == Tool::Towns {
        view.towns.paint(painter, &drape, world, view.hover);
    }

    if view.show.places {
        names(painter, &drape, &place_marks(world, session));
    }
    if let Some(at) = view.hover {
        if view.show.chunks && camera.distance < 3000.0 {
            let chunk = cell_under(at).chunk();
            let square = drape.outline(chunk.origin(), (CHUNK_SIZE, CHUNK_SIZE));
            lines(&square, 1.5, HAND.gamma_multiply(0.7));
        }
        if let Some(reach) = reach {
            let radius = (f64::from(reach) + 0.5) * CELL;
            let round = (0..=48).map(|n| {
                let turn = f64::from(n) / 48.0 * std::f64::consts::TAU;
                at + DVec2::from_angle(turn) * radius
            });
            lines(&drape.line(round), 1.5, HAND);
            if let Some(middle) = drape.point(at) {
                painter.circle_filled(middle, 1.5, HAND);
            }
        }
    }
    words(painter, rect, &camera, &ground, view.hover);
}

impl Marks {
    fn lay(drape: &Drape, session: &Session, show: super::Show) -> Marks {
        let mut marks = Marks::default();
        if show.roads {
            for line in session.roads.lines() {
                let points = line.points.iter().map(|&cell| cell_point(cell));
                marks.roads.extend(drape.line(points));
            }
        }
        // Near enough, the river itself shows.
        let rivers = drape.ground.maps.water.data();
        if show.rivers && drape.camera.distance > 40_000.0 {
            for river in rivers.iter().flat_map(|water| &water.rivers) {
                let points = river.course.iter().map(|point| cell_point(point.cell));
                marks.rivers.extend(drape.line(points));
            }
        }
        if show.towns {
            for town in &session.stamps.stamps {
                let size = (town.width, town.depth);
                marks.towns.extend(drape.outline(town.origin, size));
            }
        }
        // The grid only while a chunk is wide enough to pick out.
        let side = f64::from(CHUNK_SIZE) * CELL;
        if show.chunks && drape.camera.distance < side * 14.0 {
            let middle = cell_under(drape.camera.focus).chunk();
            let reach = (drape.camera.distance / side * 1.6).ceil() as i32 + 1;
            let corner = |x: i32, y: i32| {
                let cell = ChunkCoord::new(middle.x + x, middle.y + y).origin();
                DVec2::new(f64::from(cell.x), f64::from(cell.y)) * CELL
            };
            for n in -reach..=reach {
                let (a, b) = (corner(n, -reach), corner(n, reach));
                marks.grid.extend(drape.line([a, b]));
                let (a, b) = (corner(-reach, n), corner(reach, n));
                marks.grid.extend(drape.line([a, b]));
            }
        }
        marks
    }
}

/// The places' dots and names, towns that are laid out first. A name that
/// would lie over another is left out, and its dot kept.
fn names(painter: &egui::Painter, drape: &Drape, places: &[PlaceMark]) {
    let mut order: Vec<&PlaceMark> = places.iter().collect();
    order.sort_by_key(|place| !place.built);
    let mut taken: Vec<egui::Rect> = Vec::new();
    for place in order {
        let Some(at) = drape.point(place.point) else {
            continue;
        };
        if !drape.rect.contains(at) {
            continue;
        }
        painter.circle(at, 3.5, NAME, egui::Stroke::new(1.5, RIM));
        let font = egui::FontId::proportional(if place.built { 15.0 } else { 13.0 });
        let text = painter.layout_no_wrap(place.name.clone(), font.clone(), NAME);
        let size = text.size();
        let corner = at + egui::vec2(7.0, -size.y / 2.0);
        let room = egui::Rect::from_min_size(corner, size).expand(2.0);
        if taken.iter().any(|other| other.intersects(room)) {
            continue;
        }
        let shadow = painter.layout_no_wrap(place.name.clone(), font, RIM);
        for by in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
            painter.galley(corner + egui::Vec2::from(by), shadow.clone(), RIM);
        }
        painter.galley(corner, text, NAME);
        taken.push(room);
    }
}

/// Where the pointer is, along the bottom, with a scale and which way the
/// view faces.
fn words(
    painter: &egui::Painter,
    rect: egui::Rect,
    camera: &ViewCamera,
    ground: &GroundNow,
    hover: Option<DVec2>,
) {
    let bar = egui::Rect::from_min_max(
        egui::pos2(rect.left(), rect.bottom() - 24.0),
        rect.right_bottom(),
    );
    painter.rect_filled(bar, 0.0, egui::Color32::from_black_alpha(150));
    let font = egui::FontId::proportional(13.0);
    let line = bar.center().y;
    if let Some(at) = hover {
        painter.text(
            egui::pos2(bar.left() + 8.0, line),
            egui::Align2::LEFT_CENTER,
            describe(ground, cell_under(at)),
            font.clone(),
            NAME,
        );
    }
    // The longest round length that fits.
    let metres = camera.metres_per_pixel(camera.distance, f64::from(rect.height()));
    const METRES: [f64; 6] = [5.0, 10.0, 20.0, 50.0, 100.0, 200.0];
    const MILES: [f64; 11] = [
        0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0,
    ];
    let lengths = METRES
        .iter()
        .map(|metres| (*metres, format!("{metres} m")))
        .chain(MILES.iter().map(|miles| {
            let name = if *miles > 1.0 { "miles" } else { "mile" };
            (miles * MILE, format!("{miles} {name}"))
        }));
    let (long, named) = lengths
        .take_while(|(long, _)| long / metres <= 160.0)
        .last()
        .unwrap_or((METRES[0], "5 m".to_string()));
    let long = (long / metres) as f32;
    let right = bar.right() - 10.0;
    let stroke = egui::Stroke::new(2.0, NAME);
    painter.hline(right - long..=right, line + 6.0, stroke);
    for x in [right - long, right] {
        painter.vline(x, line + 1.0..=line + 7.0, stroke);
    }
    const WINDS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    let wind = WINDS[(camera.yaw / std::f64::consts::FRAC_PI_4).round() as usize % 8];
    painter.text(
        egui::pos2(right - long / 2.0, line - 4.0),
        egui::Align2::CENTER_CENTER,
        named,
        egui::FontId::proportional(11.0),
        NAME,
    );
    painter.text(
        egui::pos2(right - 175.0, line),
        egui::Align2::RIGHT_CENTER,
        format!("Facing {wind}, {} across", length(camera.across())),
        font,
        NAME,
    );
}

/// A cell in words: where it is, how high, and what grows there.
fn describe(ground: &GroundNow, cell: WorldCell) -> String {
    let chunk = cell.chunk();
    let spot = format!(
        "Chunk {}, {}   Cell {}, {}",
        chunk.x, chunk.y, cell.x, cell.y
    );
    let maps = &ground.maps;
    let town = ground.stamps.footprint(cell);
    if is_water(cell, maps) && town.is_none() {
        return match maps.water.name_at(cell) {
            Some(name) => format!("{spot}   {:.0} m   {name}", ground.metres(cell, 0)),
            None if maps.streams.wet(cell, 0, maps) => {
                format!(
                    "{spot}   {:.0} m   a stream, river or pond the height map makes",
                    ground.metres(cell, 0)
                )
            }
            None => format!("{spot}   Sea"),
        };
    }
    let mut words = format!("{spot}   {:.0} m", ground.metres(cell, 0));
    if let Some(biome) = biome_of(ground.seed, cell, maps) {
        words.push_str(&format!("   {}", maps.table.biomes[biome].name));
    }
    if let Some(town) = town {
        words.push_str(&format!("   in {}", town.place));
    }
    let edit = maps.edits.height_delta(cell);
    if edit != 0 {
        words.push_str(&format!("   edited {edit:+} m"));
    }
    words
}
