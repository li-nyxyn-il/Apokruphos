//! The Towns tool: building a town where it stands in the world.
//!
//! A town is a region of the world, and stands on the world's own ground
//! ([`varif_core::StampMode::Ground`]); the ground under it is shaped with the
//! terrain brush like any other. The tool puts up, moves and turns buildings,
//! lays streets, walls and stairs, stands gates and sites, and drags the
//! region's edges. Each is one step to undo in the world's document, and the
//! town's grid keeps everything by where it is. The work on the grid is in
//! [`crate::editor::town_build`].

use bevy::math::DVec2;
use bevy_egui::egui;
use varif_core::{ground_height, Building, MapCell, Place, Site, SiteKind, TownGrid, WorldCell};

use super::camera::{cell_point, cell_under, CELL};
use super::marks::{place_marks, Drape};
use super::roads::{pressed_off, LINE_REACH, NODE_REACH, PICKED, RIM, SEEKING};
use super::WorldView;
use crate::editor::terrain_mode::Session;
use crate::editor::town_build::{
    along, building_on, cleared, cut_off, founded, laid, moved, put_up, rectangle, site_put,
    turned, with_edges, Cells, Lay, COUNTRY, FIELD, LOT, PAVED, WALL, WATER,
};
use crate::editor::world_mode::{site_kind_name, WorldAction, WorldMode, SITE_KINDS};

/// Metres to a storey, as the ground's own blocks have.
const STOREY: f64 = 3.0;

/// Degrees a new building turns by at a press of R.
const TURN: i32 = 15;

const REFUSED: egui::Color32 = egui::Color32::from_rgb(255, 90, 70);
const SITE: egui::Color32 = egui::Color32::from_rgb(250, 235, 190);
const GATE: egui::Color32 = egui::Color32::from_rgb(235, 95, 75);

/// The kinds of building offered before a town has any, with their size in
/// cells and their storeys. ASSUMPTION: these are plain blocks until they have
/// models, so the sizes are only a start.
const KINDS: [(&str, (i32, i32), u32); 9] = [
    ("house", (5, 6), 2),
    ("inn", (9, 12), 3),
    ("warehouse", (10, 18), 2),
    ("stables", (8, 16), 1),
    ("hall", (12, 20), 3),
    ("temple", (16, 24), 4),
    ("court", (14, 18), 3),
    ("palace", (30, 40), 4),
    ("tower", (5, 5), 6),
];

/// What the ground brush lays.
const GROUNDS: [(&str, Lay); 7] = [
    ("Paved", Lay::Mark(PAVED)),
    ("Country", Lay::Mark(COUNTRY)),
    ("Field", Lay::Mark(FIELD)),
    ("Water", Lay::Mark(WATER)),
    ("Stairs", Lay::Stairs),
    ("Wall", Lay::Mark(WALL)),
    ("Lots to fill", Lay::Mark(LOT)),
];

/// What a click in the town does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Job {
    /// Picks and moves what is there.
    #[default]
    Pick,
    Build,
    Street,
    Wall,
    Ground,
    /// Stands a new gate or site.
    Site,
}

const JOBS: [(Job, &str); 6] = [
    (Job::Pick, "Pick and move"),
    (Job::Build, "Building"),
    (Job::Street, "Street"),
    (Job::Wall, "Wall"),
    (Job::Ground, "Ground"),
    (Job::Site, "Gate or site"),
];

/// What the pointer is dragging.
enum Held {
    Building {
        cells: Cells,
        what: Building,
        from: WorldCell,
    },
    Site(String),
    /// The west, north, east and south edges, where true, from a cell.
    Edges([bool; 4], WorldCell),
    /// The ground brush, by where it has been.
    Brush(Vec<DVec2>),
}

/// What is picked in the town.
#[derive(Clone, Debug, PartialEq)]
enum Picked {
    /// A building, by one of its cells.
    Building(WorldCell),
    Site(String),
}

/// A town about to be founded at the next click.
enum Founding {
    At(String),
    New,
}

/// What the tool holds.
pub struct TownTool {
    /// The place whose town is being built, by key.
    town: Option<String>,
    job: Job,
    picked: Option<Picked>,
    held: Option<Held>,
    /// The nodes of the street or wall being drawn.
    line: Vec<DVec2>,
    founding: Option<Founding>,
    new_name: String,
    /// The building in the hand: what it is, its size in cells and its turn
    /// in degrees, or the cells of one copied, round its middle.
    what: Building,
    size: (i32, i32),
    turn: i32,
    copied: Option<Cells>,
    street: i32,
    wall: i32,
    brush: i32,
    lay: Lay,
    site: SiteKind,
}

impl Default for TownTool {
    fn default() -> TownTool {
        TownTool {
            town: None,
            job: Job::Pick,
            picked: None,
            held: None,
            line: Vec::new(),
            founding: None,
            new_name: String::new(),
            what: Building {
                label: String::new(),
                storeys: Some(KINDS[0].2),
            },
            size: KINDS[0].1,
            turn: 0,
            copied: None,
            street: 3,
            wall: 2,
            brush: 3,
            lay: GROUNDS[0].1,
            site: SiteKind::Gate,
        }
    }
}

/// The town of a place, by its index, and the place's own.
fn town_at(world: &WorldMode, key: &str) -> Option<(usize, usize)> {
    let doc = &world.doc;
    let place = doc.world().places.iter().position(|p| p.key == key)?;
    Some((doc.town_of(key)?, place))
}

/// A point on the ground in cells.
fn in_cells(at: DVec2) -> (f64, f64) {
    (at.x / CELL, at.y / CELL)
}

fn gates_of(place: &Place) -> Vec<&str> {
    let gates = place.sites.iter().filter(|s| s.kind == SiteKind::Gate);
    gates.map(|site| site.key.as_str()).collect()
}

/// `name` as a key: lower-case letters, digits and `-`.
fn key_of(name: &str) -> String {
    let name = name.to_ascii_lowercase();
    let words: Vec<&str> = (name.split(|c: char| !c.is_ascii_lowercase() && !c.is_ascii_digit()))
        .filter(|word| !word.is_empty())
        .collect();
    match words.is_empty() {
        true => "place".to_string(),
        false => words.join("-"),
    }
}

impl TownTool {
    /// Lets go of everything but the town and the settings.
    pub fn put_down(&mut self) {
        self.picked = None;
        self.held = None;
        self.line.clear();
        self.founding = None;
    }

    fn work_on(&mut self, town: Option<String>) {
        self.put_down();
        if self.town != town {
            (self.town, self.copied) = (town, None);
            self.what.label.clear();
            self.job = Job::Pick;
        }
    }

    /// The grid being worked on, and its place.
    fn grid<'a>(&self, world: &'a WorldMode) -> Option<(&'a TownGrid, &'a Place)> {
        let (town, place) = town_at(world, self.town.as_ref()?)?;
        let file = world.doc.world();
        Some((&file.towns[town], &file.places[place]))
    }

    /// Puts a changed grid in the document, and says what came of it.
    fn commit(
        &mut self,
        after: Result<TownGrid, String>,
        done: &str,
        world: &mut WorldMode,
        session: &Session,
        status: &mut String,
    ) -> bool {
        let Some((town, place)) = self.town.as_ref().and_then(|key| town_at(world, key)) else {
            return false;
        };
        let file = world.doc.world();
        let after = after.and_then(|after| on_free_ground(after, town, world, session));
        let words = match &after {
            Ok(after) => {
                let place = &file.places[place];
                let mut lost = cut_off(after, place);
                if !lost.is_empty() {
                    // The ground may have been smoothed since it was copied.
                    lost = cut_off(&on_ground(after, session), place);
                }
                match lost.is_empty() {
                    true => format!("{done} It is not saved yet."),
                    false => format!(
                        "{done} But no way leads from a gate to {}: open one before you save.",
                        lost.join(", ")
                    ),
                }
            }
            Err(message) => message.clone(),
        };
        let set = after.and_then(|after| world.doc.set_town(town, after));
        *status = words;
        if let Err(message) = &set {
            status.clone_from(message);
        }
        set.is_ok()
    }

    /// The cells of the building in the hand, over a cell.
    fn ghost(&self, at: WorldCell) -> Cells {
        match &self.copied {
            Some(cells) => moved(cells, (at.x, at.y)),
            None => rectangle(at, self.size, self.turn),
        }
    }

    /// What of the town is under the pointer: a site by where the ground is,
    /// and a building by where its walls and roof are.
    fn under(&self, world: &WorldMode, at: DVec2, roof: WorldCell, metres: f64) -> Option<Picked> {
        let (grid, _) = self.grid(world)?;
        let site = grid
            .sites
            .iter()
            .map(|(site, &cell)| (site, cell_point(grid.world_cell(cell)).distance(at)))
            .filter(|(_, off)| *off <= NODE_REACH * metres)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((site, _)) = site {
            return Some(Picked::Site(site.clone()));
        }
        building_on(grid, roof).map(|_| Picked::Building(roof))
    }

    /// The edges of the region under the pointer.
    fn edges_under(&self, world: &WorldMode, at: DVec2, metres: f64) -> Option<[bool; 4]> {
        let (grid, _) = self.grid(world)?;
        let (x, y) = in_cells(at);
        let low = (f64::from(grid.origin.0), f64::from(grid.origin.1));
        let high = (
            low.0 + f64::from(grid.width()),
            low.1 + f64::from(grid.depth()),
        );
        let reach = LINE_REACH * metres / CELL;
        let along_x = (low.0 - reach..=high.0 + reach).contains(&x);
        let along_y = (low.1 - reach..=high.1 + reach).contains(&y);
        let near = |a: f64, b: f64, along: bool| along && (a - b).abs() <= reach;
        let edges = [
            near(x, low.0, along_y),
            near(y, low.1, along_x),
            near(x, high.0, along_y),
            near(y, high.1, along_x),
        ];
        edges.contains(&true).then_some(edges)
    }

    /// What the pointer does. Returns true when it holds something, so that
    /// the view does not move with it.
    pub fn point(
        &mut self,
        view: &WorldView,
        world: &mut WorldMode,
        session: &Session,
        response: &egui::Response,
        status: &mut String,
    ) -> bool {
        let Some(at) = view.hover else {
            return self.held.is_some();
        };
        let tall = f64::from(response.rect.height()).max(1.0);
        let metres = view.drawn.metres_per_pixel(view.drawn.distance, tall);
        let primary = egui::PointerButton::Primary;
        if self.held.is_none() && self.founding.is_none() && response.drag_started_by(primary) {
            let off = pressed_off(view, response);
            let roof = view.roof.unwrap_or(at) - off;
            self.held = self.take(world, at - off, roof, metres);
        }
        if let Some(held) = &mut self.held {
            if response.dragged_by(primary) {
                if let Held::Brush(been) = held {
                    been.push(at);
                }
            } else if let Some(held) = self.held.take() {
                self.let_go(held, at, world, session, status);
            }
            return true;
        }
        if response.clicked_by(primary) {
            let roof = cell_under(view.roof.unwrap_or(at));
            self.click(at, roof, metres, world, session, status);
            if response.double_clicked() {
                self.finish(world, session, status);
            }
        }
        false
    }

    fn take(&mut self, world: &WorldMode, at: DVec2, roof: DVec2, metres: f64) -> Option<Held> {
        match self.job {
            Job::Ground => {
                self.grid(world)?;
                Some(Held::Brush(vec![at]))
            }
            Job::Pick => {
                let roof = cell_under(roof);
                self.picked = self.under(world, at, roof, metres).or(self.picked.take());
                match self.under(world, at, roof, metres) {
                    Some(Picked::Site(site)) => Some(Held::Site(site)),
                    Some(Picked::Building(cell)) => {
                        let (cells, what) = building_on(self.grid(world)?.0, cell)?;
                        let from = cell_under(at);
                        Some(Held::Building { cells, what, from })
                    }
                    None => {
                        let edges = self.edges_under(world, at, metres)?;
                        Some(Held::Edges(edges, cell_under(at)))
                    }
                }
            }
            _ => None,
        }
    }

    fn let_go(
        &mut self,
        held: Held,
        at: DVec2,
        world: &mut WorldMode,
        session: &Session,
        status: &mut String,
    ) {
        let cell = cell_under(at);
        let Some((grid, place)) = self.grid(world) else {
            return;
        };
        match held {
            Held::Building { cells, what, from } => {
                let by = (cell.x - from.x, cell.y - from.y);
                if by == (0, 0) {
                    return;
                }
                let to = moved(&cells, by);
                let after = put_up(&cleared(grid, &cells), &to, &what);
                if self.commit(after, "Moved it.", world, session, status) {
                    self.picked = middle_of(&to).map(Picked::Building);
                }
            }
            Held::Site(site) => {
                let gate = gates_of(place).contains(&&*site);
                let after = site_put(grid, &site, gate, cell);
                self.commit(after, "Moved it.", world, session, status);
            }
            Held::Edges(edges, from) => {
                let by = (cell.x - from.x, cell.y - from.y);
                let out = pulled(edges, by);
                if out != [0; 4] {
                    let after = with_edges(grid, out);
                    let done = "Moved the edge of the town.";
                    self.commit(after, done, world, session, status);
                }
            }
            Held::Brush(been) => self.sweep(&been, world, session, status),
        }
    }

    /// Lays the ground brush's stroke.
    fn sweep(
        &mut self,
        been: &[DVec2],
        world: &mut WorldMode,
        session: &Session,
        status: &mut String,
    ) {
        let Some((grid, place)) = self.grid(world) else {
            return;
        };
        let line: Vec<(f64, f64)> = been.iter().map(|&at| in_cells(at)).collect();
        let cells = along(&line, f64::from(self.brush));
        let after = laid(grid, &cells, self.lay, &gates_of(place));
        self.commit(Ok(after), "Laid it.", world, session, status);
    }

    pub(super) fn click(
        &mut self,
        at: DVec2,
        roof: WorldCell,
        metres: f64,
        world: &mut WorldMode,
        session: &Session,
        status: &mut String,
    ) {
        let cell = cell_under(at);
        if let Some(founding) = self.founding.take() {
            *status = match self.found(founding, cell, world, session) {
                Ok(name) => format!("Founded {name}. It is not saved yet."),
                Err(message) => message,
            };
            return;
        }
        let Some((grid, place)) = self.grid(world) else {
            self.town = None;
            let town = session.stamps.footprint(cell).map(|s| s.place.clone());
            self.work_on(town);
            return;
        };
        match self.job {
            Job::Pick => {
                self.picked = self.under(world, at, roof, metres);
                if self.picked.is_some() {
                    return;
                }
                let town = session.stamps.footprint(cell).map(|s| s.place.clone());
                if town.is_some() && town != self.town {
                    self.work_on(town);
                }
            }
            Job::Build => {
                let cells = self.ghost(cell);
                let after = put_up(grid, &cells, &self.what);
                let done = format!("Put up {}.", self.what.label);
                self.commit(after, &done, world, session, status);
            }
            Job::Street | Job::Wall => {
                if self.line.last().map(|&last| cell_under(last)) != Some(cell) {
                    self.line.push(at);
                }
            }
            Job::Ground => self.sweep(&[at], world, session, status),
            Job::Site => {
                let gate = self.site == SiteKind::Gate;
                let name = site_kind_name(self.site);
                let keys = place.sites.iter().map(|site| site.key.as_str());
                let key = free_key(&key_of(name), &keys.collect::<Vec<_>>());
                let after = match site_put(grid, &key, gate, cell) {
                    Ok(after) => after,
                    Err(message) => {
                        *status = message;
                        return;
                    }
                };
                let site = Site {
                    key: key.clone(),
                    name: name.to_string(),
                    kind: self.site,
                    faces: Vec::new(),
                };
                // The site and where it stands are one step.
                let Some((_, index)) = self.town.as_ref().and_then(|key| town_at(world, key))
                else {
                    return;
                };
                world.doc.begin_typing();
                if let Err(message) = world.doc.add_site(index, site) {
                    *status = message;
                } else if self.commit(Ok(after), "Stood it there.", world, session, status) {
                    (self.job, self.picked) = (Job::Pick, Some(Picked::Site(key)));
                }
                world.doc.end_typing();
            }
        }
    }

    /// Founds a town round a cell, and gives its name.
    fn found(
        &mut self,
        founding: Founding,
        cell: WorldCell,
        world: &mut WorldMode,
        session: &Session,
    ) -> Result<String, String> {
        let before = world.doc.world().clone();
        let doc = &mut world.doc;
        doc.begin_typing();
        let done = (|| {
            let index = match founding {
                Founding::At(key) => {
                    let places = &doc.world().places;
                    let at = places.iter().position(|place| place.key == key);
                    at.ok_or("That place is gone.")?
                }
                Founding::New => {
                    let name = self.new_name.trim().to_string();
                    let index = doc.new_place(None);
                    let places = &doc.world().places;
                    let keys: Vec<&str> = places.iter().map(|p| p.key.as_str()).collect();
                    let mut place = places[index].clone();
                    (place.key, place.name) = (free_key(&key_of(&name), &keys), name);
                    let key = place.key.clone();
                    doc.set_place(index, place, &[])?;
                    let spot = map_cell_of(cell);
                    doc.set_layout(&key, Some((spot.x, spot.y)))?;
                    index
                }
            };
            if doc.world().places[index].sites.is_empty() {
                doc.new_site(index)?;
            }
            let place = doc.world().places[index].clone();
            let town = doc.new_town(index)?;
            Ok::<_, String>((place.clone(), town, founded(&place, cell)?))
        })();
        let done = done.and_then(|(place, town, grid)| {
            let grid = on_free_ground(grid, town, world, session)?;
            world.doc.set_town(town, grid)?;
            Ok(place)
        });
        world.doc.end_typing();
        match done {
            Ok(place) => {
                self.work_on(Some(place.key));
                self.new_name.clear();
                Ok(place.name)
            }
            Err(message) => {
                // Whatever part of it was done.
                if *world.doc.world() != before {
                    world.doc.undo()?;
                }
                Err(message)
            }
        }
    }

    /// Lays the street or wall being drawn.
    pub(super) fn finish(&mut self, world: &mut WorldMode, session: &Session, status: &mut String) {
        if self.line.len() < 2 {
            return;
        }
        let line: Vec<(f64, f64)> = self.line.drain(..).map(in_cells).collect();
        let Some((grid, place)) = self.grid(world) else {
            return;
        };
        let (width, lay, done) = match self.job {
            Job::Wall => (self.wall, Lay::Mark(WALL), "Built the wall."),
            _ => (self.street, Lay::Mark(PAVED), "Laid the street."),
        };
        let cells = along(&line, f64::from(width));
        let after = laid(grid, &cells, lay, &gates_of(place));
        self.commit(Ok(after), done, world, session, status);
    }

    /// The keys: Escape lets go, Enter finishes, Backspace takes back the last
    /// node, R turns and Delete takes down.
    pub fn keys(
        &mut self,
        ui: &egui::Ui,
        world: &mut WorldMode,
        session: &Session,
        status: &mut String,
        actions: &mut Vec<WorldAction>,
    ) {
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let pressed = |key| ui.input(|input| input.key_pressed(key));
        if pressed(egui::Key::Escape) {
            if self.job != Job::Pick && self.line.is_empty() {
                self.job = Job::Pick;
            }
            self.put_down();
        }
        if pressed(egui::Key::Enter) {
            self.finish(world, session, status);
        }
        if pressed(egui::Key::Backspace) {
            self.line.pop();
        }
        if pressed(egui::Key::R) {
            self.turn_it(world, session, status);
        }
        if pressed(egui::Key::Delete) {
            self.take_down(world, session, status, actions);
        }
    }

    fn turn_it(&mut self, world: &mut WorldMode, session: &Session, status: &mut String) {
        if self.job == Job::Build {
            self.turn = (self.turn + TURN) % 360;
            self.copied = self.copied.as_ref().map(turned);
            return;
        }
        if let Some(Held::Building { cells, from, .. }) = &mut self.held {
            // In the hand, about where it is held.
            *cells = cells
                .iter()
                .map(|&(x, y)| (from.x + from.y - y, from.y - from.x + x))
                .collect();
            return;
        }
        self.change_building(world, session, status, |cells, what| (turned(cells), what));
    }

    /// Puts the picked building up again as `change` makes it.
    fn change_building(
        &mut self,
        world: &mut WorldMode,
        session: &Session,
        status: &mut String,
        change: impl FnOnce(&Cells, Building) -> (Cells, Building),
    ) {
        let Some(Picked::Building(cell)) = self.picked else {
            return;
        };
        let Some((grid, _)) = self.grid(world) else {
            return;
        };
        let Some((cells, what)) = building_on(grid, cell) else {
            return;
        };
        let (to, what) = change(&cells, what);
        let after = put_up(&cleared(grid, &cells), &to, &what);
        if self.commit(after, "Changed it.", world, session, status) {
            self.picked = middle_of(&to).map(Picked::Building);
        }
    }

    fn take_down(
        &mut self,
        world: &mut WorldMode,
        session: &Session,
        status: &mut String,
        actions: &mut Vec<WorldAction>,
    ) {
        match self.picked.take() {
            Some(Picked::Building(cell)) => {
                let Some((grid, _)) = self.grid(world) else {
                    return;
                };
                let Some((cells, what)) = building_on(grid, cell) else {
                    return;
                };
                let after = cleared(grid, &cells);
                let done = format!("Took down {}.", what.label);
                self.commit(Ok(after), &done, world, session, status);
            }
            Some(Picked::Site(site)) => {
                if let Some(town) = self.town.clone() {
                    actions.push(WorldAction::DeleteTownSite(town, site));
                }
            }
            None => {}
        }
    }
}

/// `base`, or `base-2` and so on where that is taken.
fn free_key(base: &str, taken: &[&str]) -> String {
    let numbered = (2..).map(|n| format!("{base}-{n}"));
    std::iter::once(base.to_string())
        .chain(numbered)
        .find(|key| !taken.contains(&&**key))
        .unwrap_or_default()
}

fn map_cell_of(cell: WorldCell) -> MapCell {
    let side = varif_core::CELLS_PER_MAP_CELL;
    MapCell::new(cell.x.div_euclid(side), cell.y.div_euclid(side))
}

/// A cell of a building near its middle.
fn middle_of(cells: &Cells) -> Option<WorldCell> {
    let count = cells.len().max(1) as i64;
    let sum = (cells.iter()).fold((0, 0), |sum, &(x, y)| {
        (sum.0 + i64::from(x), sum.1 + i64::from(y))
    });
    let middle = ((sum.0 / count) as i32, (sum.1 / count) as i32);
    let off = |&&(x, y): &&(i32, i32)| (x - middle.0).pow(2) + (y - middle.1).pow(2);
    let &(x, y) = cells.iter().min_by_key(off)?;
    Some(WorldCell::new(x, y))
}

/// How far each held edge goes out when it is pulled by so many cells.
fn pulled(edges: [bool; 4], (x, y): (i32, i32)) -> [i32; 4] {
    let by = [-x, -y, x, y];
    std::array::from_fn(|i| if edges[i] { by[i] } else { 0 })
}

/// The grid with its copy of the ground taken again.
fn on_ground(grid: &TownGrid, session: &Session) -> TownGrid {
    let ground = session.ground();
    grid.with_ground(|cell| {
        (
            ground_height(ground.seed, cell, &ground.maps),
            ground.maps.water.wet(cell, 0),
        )
    })
}

/// The grid with the ground's heights where its region is new, or why it may
/// not be there.
fn on_free_ground(
    after: TownGrid,
    town: usize,
    world: &WorldMode,
    session: &Session,
) -> Result<TownGrid, String> {
    let region = |grid: &TownGrid| {
        let (x, y) = grid.origin;
        let (width, depth) = (grid.width() as i32, grid.depth() as i32);
        [x, y, x + width, y + depth]
    };
    let now = region(&after);
    let towns = &world.doc.world().towns;
    let others = towns.iter().enumerate().filter(|(at, _)| *at != town);
    for (_, other) in others {
        let its = region(other);
        if now[0] < its[2] && its[0] < now[2] && now[1] < its[3] && its[1] < now[3] {
            return Err(format!("That runs into the town of {}.", other.place));
        }
    }
    if towns.get(town).is_some_and(|before| region(before) == now) {
        return Ok(after);
    }
    let mut after = after;
    if after.base == 0 {
        // A new town counts its heights from the ground at its corner.
        let ground = session.ground();
        after.base = ground_height(ground.seed, after.origin_cell(), &ground.maps);
    }
    Ok(on_ground(&after, session))
}

impl TownTool {
    /// The tool's part of the left panel. Returns where to look, and how wide.
    pub fn panel(
        &mut self,
        ui: &mut egui::Ui,
        world: &mut WorldMode,
        session: &Session,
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
            let save = egui::Button::new("Save towns");
            if ui.add_enabled(world.doc.is_dirty(), save).clicked() {
                actions.push(WorldAction::Save);
            }
        });
        let name = self.grid(world).map(|(_, place)| place.name.clone());
        let Some(name) = name else {
            return self.towns(ui, world, session);
        };
        ui.horizontal(|ui| {
            ui.strong(name);
            if ui.small_button("Other towns").clicked() {
                self.work_on(None);
            }
        });
        self.town.as_ref()?;
        ui.horizontal_wrapped(|ui| {
            for (job, label) in JOBS {
                if ui.selectable_label(self.job == job, label).clicked() {
                    self.put_down();
                    self.job = job;
                }
            }
        });
        match self.job {
            Job::Pick => self.about_picked(ui, world, session, status, actions),
            Job::Build => self.about_building(ui, world),
            Job::Street => {
                metres_slider(ui, &mut self.street, 1..=20, "Width");
                ui.weak(
                    "Click along the street, and double-click or press Enter to lay it. \
                     Backspace takes back a point.",
                );
            }
            Job::Wall => {
                metres_slider(ui, &mut self.wall, 1..=8, "Thickness");
                ui.weak(
                    "Click along the wall, and double-click or press Enter to build it. \
                     It leaves a way through at each gate.",
                );
            }
            Job::Ground => {
                ui.horizontal_wrapped(|ui| {
                    for (label, lay) in GROUNDS {
                        ui.selectable_value(&mut self.lay, lay, label);
                    }
                });
                metres_slider(ui, &mut self.brush, 1..=40, "Brush");
                ui.weak(match self.lay {
                    Lay::Stairs => "Stairs join the ground above a step to the ground below it.",
                    Lay::Mark(LOT) => "Lots fill themselves with small streets and houses.",
                    _ => "Drag to lay it. Buildings stay as they are.",
                });
            }
            Job::Site => {
                site_kinds(ui, &mut self.site);
                ui.weak(
                    "Click where it stands: a gate in the town's edge or wall, \
                     and others at the door people go in by.",
                );
            }
        }
        None
    }

    /// The towns there are, and those that could be.
    fn towns(
        &mut self,
        ui: &mut egui::Ui,
        world: &WorldMode,
        session: &Session,
    ) -> Option<(DVec2, f64)> {
        let marks = place_marks(world, session);
        let mut go = None;
        if self.founding.is_some() {
            ui.label("Click the ground where the middle of the town is to be.");
            if ui.button("Never mind").clicked() {
                self.founding = None;
            }
            return None;
        }
        ui.label("Click a town to build in it, or pick one:");
        ui.horizontal_wrapped(|ui| {
            for mark in marks.iter().filter(|mark| mark.built) {
                if ui.button(&mark.name).clicked() {
                    self.work_on(Some(mark.key.clone()));
                    go = Some((mark.point, mark.across));
                }
            }
        });
        ui.label("Or found one:");
        ui.horizontal(|ui| {
            let name = egui::TextEdit::singleline(&mut self.new_name).hint_text("a new place");
            ui.add(name.desired_width(120.0));
            let named = !self.new_name.trim().is_empty();
            if ui
                .add_enabled(named, egui::Button::new("Found it"))
                .clicked()
            {
                self.founding = Some(Founding::New);
            }
        });
        egui::CollapsingHeader::new("Places with no town yet").show(ui, |ui| {
            for mark in marks.iter().filter(|mark| !mark.built) {
                if ui.button(&mark.name).clicked() {
                    self.founding = Some(Founding::At(mark.key.clone()));
                    go = Some((mark.point, mark.across));
                }
            }
        });
        go
    }

    fn about_building(&mut self, ui: &mut egui::Ui, world: &WorldMode) {
        let Some((grid, place)) = self.grid(world) else {
            return;
        };
        let mut known: Vec<Building> = Vec::new();
        for building in grid.buildings.values() {
            if known.iter().all(|other| other.label != building.label) {
                known.push(building.clone());
            }
        }
        let started: Vec<_> = KINDS
            .iter()
            .map(|(kind, size, storeys)| (format!("{} {kind}", place.name), *size, *storeys))
            .collect();
        if self.what.label.is_empty() {
            (self.what.label, self.size) = (started[0].0.clone(), started[0].1);
        }
        egui::ComboBox::from_label("Kind")
            .selected_text(&self.what.label)
            .show_ui(ui, |ui| {
                for (label, size, storeys) in &started {
                    let on = self.what.label == *label;
                    if ui.selectable_label(on, label).clicked() {
                        self.what = Building {
                            label: label.clone(),
                            storeys: Some(*storeys),
                        };
                        (self.size, self.copied) = (*size, None);
                    }
                }
                for building in known {
                    if started.iter().any(|(label, ..)| *label == building.label) {
                        continue;
                    }
                    let on = self.what.label == building.label;
                    if ui.selectable_label(on, &building.label).clicked() {
                        (self.what, self.copied) = (building, None);
                    }
                }
            });
        ui.horizontal(|ui| {
            ui.label("Called");
            ui.text_edit_singleline(&mut self.what.label);
        });
        if self.copied.is_some() {
            ui.horizontal(|ui| {
                ui.label("The shape of the one copied.");
                if ui.small_button("Plain").clicked() {
                    self.copied = None;
                }
            });
        } else {
            metres_slider(ui, &mut self.size.0, 2..=60, "Wide");
            metres_slider(ui, &mut self.size.1, 2..=60, "Deep");
            ui.add(
                egui::Slider::new(&mut self.turn, 0..=345)
                    .step_by(f64::from(TURN))
                    .suffix("\u{b0}")
                    .text("Turned"),
            );
        }
        storeys_slider(ui, &mut self.what.storeys);
        ui.weak("Click to put it up. R turns it. The town grows to hold it.");
    }

    fn about_picked(
        &mut self,
        ui: &mut egui::Ui,
        world: &mut WorldMode,
        session: &Session,
        status: &mut String,
        actions: &mut Vec<WorldAction>,
    ) {
        match self.picked.clone() {
            None => {
                ui.weak(
                    "Drag a building, a gate or a site to move it, or an edge of the town \
                     to make it bigger or smaller. Click one to change it.",
                );
            }
            Some(Picked::Building(cell)) => {
                let found = self
                    .grid(world)
                    .and_then(|(grid, _)| building_on(grid, cell));
                let Some((cells, what)) = found else {
                    // Gone with an undo.
                    self.picked = None;
                    return;
                };
                ui.label(format!("{}, {} m\u{b2}", what.label, cells.len() * 4));
                let mut after = what.clone();
                // Kept while it is typed, and put up again once it is done.
                let id = ui.id().with(("label", cell.x, cell.y));
                let mut label = ui
                    .data(|data| data.get_temp::<String>(id))
                    .unwrap_or(what.label.clone());
                let field = ui
                    .horizontal(|ui| {
                        ui.label("Called");
                        ui.text_edit_singleline(&mut label)
                    })
                    .inner;
                if field.lost_focus() {
                    ui.data_mut(|data| data.remove::<String>(id));
                    after.label = label;
                } else if field.has_focus() {
                    ui.data_mut(|data| data.insert_temp(id, label));
                }
                storeys_slider(ui, &mut after.storeys);
                if after != what {
                    self.change_building(world, session, status, |cells, _| (cells.clone(), after));
                }
                ui.horizontal(|ui| {
                    if ui.button("Turn (R)").clicked() {
                        self.turn_it(world, session, status);
                    }
                    if ui.button("Copy").clicked() {
                        let middle = middle_of(&cells).unwrap_or(cell);
                        self.put_down();
                        self.copied = Some(moved(&cells, (-middle.x, -middle.y)));
                        (self.what, self.job) = (what, Job::Build);
                    }
                    if ui.button("Take down").clicked() {
                        self.take_down(world, session, status, actions);
                    }
                });
            }
            Some(Picked::Site(key)) => {
                let index = self.town.as_ref().and_then(|town| town_at(world, town));
                let Some((_, index)) = index else { return };
                let sites = &world.doc.world().places[index].sites;
                let Some(at) = sites.iter().position(|site| site.key == key) else {
                    self.picked = None;
                    return;
                };
                let mut site = sites[at].clone();
                ui.horizontal(|ui| {
                    ui.label("Name");
                    let field = ui.text_edit_singleline(&mut site.name);
                    if field.gained_focus() {
                        world.doc.begin_typing();
                    }
                    if field.lost_focus() {
                        world.doc.end_typing();
                    }
                });
                site_kinds(ui, &mut site.kind);
                if let Err(message) = world.doc.set_site(index, at, site, &[]) {
                    *status = message;
                }
                if ui.button("Take away").clicked() {
                    self.take_down(world, session, status, actions);
                }
            }
        }
    }

    /// Draws what is picked, held and being drawn.
    pub(super) fn paint(
        &self,
        painter: &egui::Painter,
        drape: &Drape,
        world: &WorldMode,
        hover: Option<DVec2>,
    ) {
        let line = |points: Vec<DVec2>, wide: f32, colour: egui::Color32| {
            for piece in drape.line(points) {
                painter.add(egui::Shape::line(piece, egui::Stroke::new(wide, colour)));
            }
        };
        let block = |cells: &Cells, storeys: Option<u32>, colour: egui::Color32| {
            let top = f64::from(storeys.unwrap_or(2)) * STOREY;
            let corner = |(x, y): (i32, i32)| DVec2::new(f64::from(x), f64::from(y)) * CELL;
            let stroke = egui::Stroke::new(1.5, colour);
            for &(x, y) in cells {
                let sides = [
                    ((x - 1, y), (x, y), (x, y + 1)),
                    ((x + 1, y), (x + 1, y), (x + 1, y + 1)),
                    ((x, y - 1), (x, y), (x + 1, y)),
                    ((x, y + 1), (x, y + 1), (x + 1, y + 1)),
                ];
                for (beyond, a, b) in sides {
                    if cells.contains(&beyond) {
                        continue;
                    }
                    let at = |c, up| drape.raised(corner(c), up);
                    let (Some(a0), Some(b0), Some(a1), Some(b1)) =
                        (at(a, 0.0), at(b, 0.0), at(a, top), at(b, top))
                    else {
                        continue;
                    };
                    let fill = colour.gamma_multiply(0.18);
                    let wall = vec![a0, b0, b1, a1];
                    painter.add(egui::Shape::convex_polygon(wall, fill, egui::Stroke::NONE));
                    painter.line_segment([a0, b0], stroke);
                    painter.line_segment([a1, b1], stroke);
                }
            }
        };
        if let (Some(_), Some(at)) = (&self.founding, hover) {
            let half = 40.0 * CELL;
            let corners = [
                (-1.0, -1.0),
                (1.0, -1.0),
                (1.0, 1.0),
                (-1.0, 1.0),
                (-1.0, -1.0),
            ];
            let round = corners.map(|(x, y)| at + DVec2::new(x, y) * half);
            line(round.to_vec(), 2.0, PICKED);
        }
        let Some((grid, place)) = self.grid(world) else {
            return;
        };
        let rim = |[west, north, east, south]: [i32; 4], colour| {
            let (x, y) = grid.origin;
            let (right, bottom) = (x + grid.width() as i32, y + grid.depth() as i32);
            let at = |x: i32, y: i32| DVec2::new(f64::from(x), f64::from(y)) * CELL;
            let (low, high) = ((x - west, y - north), (right + east, bottom + south));
            let round = vec![
                at(low.0, low.1),
                at(high.0, low.1),
                at(high.0, high.1),
                at(low.0, high.1),
                at(low.0, low.1),
            ];
            line(round, 2.0, colour);
        };
        rim([0; 4], PICKED.gamma_multiply(0.6));

        let mut lifted = None;
        match (&self.held, hover) {
            (Some(Held::Building { cells, what, from }), Some(at)) => {
                let cell = cell_under(at);
                let to = moved(cells, (cell.x - from.x, cell.y - from.y));
                block(&to, what.storeys, PICKED);
            }
            (Some(Held::Site(site)), Some(at)) => lifted = Some((site, at)),
            (Some(Held::Edges(edges, from)), Some(at)) => {
                let cell = cell_under(at);
                rim(pulled(*edges, (cell.x - from.x, cell.y - from.y)), PICKED);
            }
            (Some(Held::Brush(been)), _) => {
                let wide = f64::from(self.brush) * CELL / drape.metres_per_pixel();
                line(
                    been.clone(),
                    wide.max(2.0) as f32,
                    PICKED.gamma_multiply(0.35),
                );
            }
            _ => {}
        }
        if let (Some(Picked::Building(cell)), false) = (&self.picked, self.held.is_some()) {
            if let Some((cells, what)) = building_on(grid, *cell) {
                block(&cells, what.storeys, PICKED);
            }
        }
        match (self.job, hover) {
            (Job::Build, Some(at)) => {
                let cells = self.ghost(cell_under(at));
                let clear = put_up(grid, &cells, &self.what).is_ok();
                let colour = if clear { PICKED } else { REFUSED };
                block(&cells, self.what.storeys, colour);
            }
            (Job::Ground, Some(at)) if self.held.is_none() => {
                let radius = f64::from(self.brush) * CELL / 2.0;
                let round = (0..=32).map(|n| {
                    let turn = f64::from(n) / 32.0 * std::f64::consts::TAU;
                    at + DVec2::from_angle(turn) * radius
                });
                line(round.collect(), 1.5, egui::Color32::WHITE);
            }
            _ => {}
        }
        if !self.line.is_empty() {
            let width = if self.job == Job::Wall {
                self.wall
            } else {
                self.street
            };
            let wide = f64::from(width) * CELL / drape.metres_per_pixel();
            line(
                self.line.clone(),
                wide.max(2.0) as f32,
                PICKED.gamma_multiply(0.45),
            );
            if let (Some(&last), Some(at)) = (self.line.last(), hover) {
                line(vec![last, at], 1.0, SEEKING.gamma_multiply(0.6));
            }
            for &node in &self.line {
                if let Some(at) = drape.point(node) {
                    painter.circle(at, 4.5, PICKED, egui::Stroke::new(2.0, RIM));
                }
            }
        }
        for site in &place.sites {
            let Some(cell) = grid.site_cell(&site.key) else {
                continue;
            };
            let at = match lifted {
                Some((key, at)) if *key == site.key => at,
                _ => cell_point(grid.world_cell(cell)),
            };
            let Some(at) = drape.point(at) else { continue };
            let picked = self.picked == Some(Picked::Site(site.key.clone()));
            let fill = if site.kind == SiteKind::Gate {
                GATE
            } else {
                SITE
            };
            let edge = if picked { PICKED } else { RIM };
            painter.circle(at, 6.0, fill, egui::Stroke::new(2.0, edge));
            let font = egui::FontId::proportional(13.0);
            let corner = at + egui::vec2(9.0, 0.0);
            for (by, colour) in [(1.0, RIM), (0.0, SITE)] {
                let at = corner + egui::vec2(by, by);
                painter.text(
                    at,
                    egui::Align2::LEFT_CENTER,
                    &site.name,
                    font.clone(),
                    colour,
                );
            }
        }
    }
}

/// A slider for a length in cells, shown in metres.
fn metres_slider(
    ui: &mut egui::Ui,
    cells: &mut i32,
    range: std::ops::RangeInclusive<i32>,
    label: &str,
) {
    let metre = CELL as i32;
    let mut metres = *cells * metre;
    let range = range.start() * metre..=range.end() * metre;
    ui.add(
        egui::Slider::new(&mut metres, range)
            .step_by(CELL)
            .suffix(" m")
            .text(label),
    );
    *cells = metres / metre;
}

fn storeys_slider(ui: &mut egui::Ui, storeys: &mut Option<u32>) {
    // With none given a building has one or two, as the game's houses do.
    let mut count = storeys.unwrap_or(2);
    let slider = ui.add(egui::Slider::new(&mut count, 1..=20).text("Storeys"));
    if slider.changed() {
        *storeys = Some(count);
    }
}

fn site_kinds(ui: &mut egui::Ui, kind: &mut SiteKind) {
    egui::ComboBox::from_label("Kind")
        .selected_text(site_kind_name(*kind))
        .show_ui(ui, |ui| {
            for one in SITE_KINDS {
                ui.selectable_value(kind, one, site_kind_name(one));
            }
        });
}

/// What the tests do in place of the panel.
#[cfg(test)]
impl TownTool {
    pub fn found_new(&mut self, name: &str) {
        self.new_name = name.to_string();
        self.founding = Some(Founding::New);
    }

    pub fn build(&mut self, label: &str, size: (i32, i32)) {
        (self.job, self.size) = (Job::Build, size);
        self.what.label = label.to_string();
    }

    pub fn draw_wall(&mut self) {
        self.job = Job::Wall;
    }
}
