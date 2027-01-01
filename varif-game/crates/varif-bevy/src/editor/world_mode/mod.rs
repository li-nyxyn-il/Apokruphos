//! World mode: forms over the world folder's regions, places (with their
//! sites) and roads, with undo, redo and save, and the live problem list.
//! The logic is in [`WorldDoc`]; this is the drawing and the state methods
//! the clicks call.
//!
//! A form edits a copy of its row each frame and hands back the copy when
//! it differs, as one edit. Typing into a field, or dragging a number, is
//! one undo step from when it starts to when it stops.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use bevy_egui::egui;
use varif_core::{
    load_world_with, read_world_text, Distance, PersonFile, PlaceKind, Region, RegionId, Site,
    SiteKind, Temple, Tongue, World, WorldFile,
};

use super::widgets::{enum_combo, key_combo};
use super::world_doc::{WorldDoc, WorldProblems};
use super::world_map::{self, MapCanvas};
use super::world_town::{self, TownPainter};
use super::{EditorContext, EditorState};

/// Where each place sits on the map, by place key.
type Layout = BTreeMap<String, (i32, i32)>;
/// The table World mode shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorldTable {
    #[default]
    Places,
    Roads,
    Regions,
}

const PLACE_KINDS: [PlaceKind; 3] = [PlaceKind::TempleCity, PlaceKind::Town, PlaceKind::Landmark];

fn place_kind_name(kind: PlaceKind) -> &'static str {
    match kind {
        PlaceKind::TempleCity => "Temple city",
        PlaceKind::Town => "Town",
        PlaceKind::Landmark => "Landmark",
    }
}

pub(super) const SITE_KINDS: [SiteKind; 9] = [
    SiteKind::Gate,
    SiteKind::Inn,
    SiteKind::Temple,
    SiteKind::Nedia,
    SiteKind::Court,
    SiteKind::Palace,
    SiteKind::Residence,
    SiteKind::Market,
    SiteKind::Landmark,
];

pub(super) fn site_kind_name(kind: SiteKind) -> &'static str {
    match kind {
        SiteKind::Gate => "Gate",
        SiteKind::Inn => "Inn",
        SiteKind::Temple => "Temple",
        SiteKind::Nedia => "Nedia",
        SiteKind::Court => "Court",
        SiteKind::Palace => "Palace",
        SiteKind::Residence => "Residence",
        SiteKind::Market => "Market",
        SiteKind::Landmark => "Landmark",
    }
}

/// What World mode's right side shows: the selected row's form, the map,
/// or the selected place's town grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorldView {
    #[default]
    Form,
    Map,
    Town,
}

/// World mode's part of the editor.
pub struct WorldMode {
    pub doc: WorldDoc,
    /// The world folder a save writes to. `None` when the editor was opened
    /// on a single world file, which World mode does not write.
    pub dir: Option<PathBuf>,
    pub table: WorldTable,
    pub place: Option<usize>,
    pub road: Option<usize>,
    pub region: Option<usize>,
    pub problems: WorldProblems,
    /// The world `problems` were worked out for.
    /// The world and layout the problems were last worked out for.
    checked: Option<(WorldFile, Layout)>,
    /// What is typed into a list field (items between commas) while it has
    /// the focus, so a half-typed list is not tidied away under the cursor.
    drafts: HashMap<egui::Id, String>,
    pub view: WorldView,
    pub map: MapCanvas,
    pub painter: TownPainter,
    /// The 3D ground preview window (roadmap step 69).
    pub preview: super::ground_preview::GroundPreview,
    /// The world as the game would load it, when it loads: the map lays out
    /// the places the layout leaves out from it.
    loaded: Option<World>,
}

impl WorldMode {
    pub fn new(world: WorldFile, dir: Option<PathBuf>) -> WorldMode {
        WorldMode {
            doc: WorldDoc::new(world),
            dir,
            table: WorldTable::Places,
            place: None,
            road: None,
            region: None,
            problems: WorldProblems::default(),
            checked: None,
            drafts: HashMap::new(),
            view: WorldView::Form,
            map: MapCanvas::default(),
            painter: TownPainter::default(),
            preview: Default::default(),
            loaded: None,
        }
    }

    /// The world as the game would load it, when it loads.
    pub fn loaded(&self) -> Option<&World> {
        self.loaded.as_ref()
    }

    /// Drops selections an undo or a delete left pointing past the end.
    fn clamp_selection(&mut self) {
        let world = self.doc.world();
        let keep = |at: Option<usize>, len: usize| at.filter(|&i| i < len);
        self.place = keep(self.place, world.places.len());
        self.road = keep(self.road, world.roads.len());
        self.region = keep(self.region, world.regions.len());
    }
}

/// What a click in World mode asks for. Collected while drawing and carried
/// out afterwards, as the other modes do.
pub enum WorldAction {
    Table(WorldTable),
    SelectPlace(usize),
    SelectRoad(usize),
    SelectRegion(usize),
    New,
    Delete,
    Undo,
    Redo,
    Save,
    NewSite(usize),
    DeleteSite(usize, usize),
    /// Takes a site out of a place's town and off its list, by their keys.
    DeleteTownSite(String, String),
    NewRoadFrom(usize),
}

impl EditorState {
    /// Works out World mode's problems again if the world changed since.
    pub fn refresh_world_problems(&mut self) {
        let world = self.world.doc.world();
        let layout = self.world.doc.layout();
        if let Some((was_world, was_layout)) = &self.world.checked {
            if was_world == world && was_layout == layout {
                return;
            }
        }
        let (problems, loaded) = self
            .world
            .doc
            .check(self.factions_text.as_deref(), &self.disk);
        self.world.problems = problems;
        self.world.loaded = loaded;
        self.world.checked = Some((world.clone(), layout.clone()));
    }

    pub fn run_world_action(&mut self, action: WorldAction, context: &mut EditorContext) {
        // A click ends any typing, so the click is a step of its own.
        self.world.doc.end_typing();
        let people = self.people.clone();
        let world = &mut self.world;
        let result: Result<String, String> = match action {
            WorldAction::Table(table) => {
                world.table = table;
                Ok(String::new())
            }
            WorldAction::SelectPlace(at) => {
                world.place = Some(at);
                Ok(String::new())
            }
            WorldAction::SelectRoad(at) => {
                world.table = WorldTable::Roads;
                world.road = Some(at);
                Ok(String::new())
            }
            WorldAction::SelectRegion(at) => {
                world.region = Some(at);
                Ok(String::new())
            }
            WorldAction::New => match world.table {
                WorldTable::Places => {
                    let at = world.doc.new_place(world.place);
                    world.place = Some(at);
                    Ok(format!(
                        "Added {}. It is not saved yet.",
                        world.doc.world().places[at].key
                    ))
                }
                WorldTable::Roads => world.doc.new_road(world.place).map(|at| {
                    world.road = Some(at);
                    let road = &world.doc.world().roads[at];
                    format!(
                        "Added a road from {} to {}. It is not saved yet.",
                        road.from, road.to
                    )
                }),
                WorldTable::Regions => {
                    let at = world.doc.new_region();
                    world.region = Some(at);
                    Ok(format!(
                        "Added {}. It is not saved yet.",
                        world.doc.world().regions[at].key.key()
                    ))
                }
            },
            WorldAction::Delete => match world.table {
                WorldTable::Places => match world.place {
                    Some(at) => world
                        .doc
                        .delete_place(at, &people)
                        .map(|()| "Deleted the place. It is not saved yet.".to_string()),
                    None => Ok(String::new()),
                },
                WorldTable::Roads => match world.road {
                    Some(at) => world
                        .doc
                        .delete_road(at)
                        .map(|()| "Deleted the road. It is not saved yet.".to_string()),
                    None => Ok(String::new()),
                },
                WorldTable::Regions => match world.region {
                    Some(at) => world
                        .doc
                        .delete_region(at)
                        .map(|()| "Deleted the region. It is not saved yet.".to_string()),
                    None => Ok(String::new()),
                },
            },
            WorldAction::Undo => world
                .doc
                .undo()
                .map(|done| if done { "Undone." } else { "Nothing to undo." }.to_string()),
            WorldAction::Redo => world
                .doc
                .redo()
                .map(|done| if done { "Redone." } else { "Nothing to redo." }.to_string()),
            WorldAction::Save => {
                self.save_world(context);
                return;
            }
            WorldAction::NewSite(place) => world
                .doc
                .new_site(place)
                .map(|_| "Added a site. It is not saved yet.".to_string()),
            WorldAction::DeleteSite(place, site) => world
                .doc
                .delete_site(place, site, &people)
                .map(|()| "Deleted the site. It is not saved yet.".to_string()),
            WorldAction::DeleteTownSite(place, site) => world
                .doc
                .delete_town_site(&place, &site, &people)
                .map(|()| "Took it away. It is not saved yet.".to_string()),
            WorldAction::NewRoadFrom(place) => world.doc.new_road(Some(place)).map(|at| {
                world.table = WorldTable::Roads;
                world.road = Some(at);
                "Added a road. It is not saved yet.".to_string()
            }),
        };
        self.world.clamp_selection();
        match result {
            Ok(message) if message.is_empty() => {}
            Ok(message) | Err(message) => self.status = message,
        }
    }

    /// Writes the world's changed files into the world folder, then reads
    /// the world back for the other modes and their checks.
    pub fn save_world(&mut self, context: &mut EditorContext) {
        let Some(dir) = self.world.dir.clone() else {
            self.status = "World mode saves into a world folder; open the editor on one.".into();
            return;
        };
        // The towns' copies of the ground can only change with these.
        let (world, saved) = (self.world.doc.world(), &self.world.doc.saved);
        if world.towns != saved.towns || world.water != saved.water {
            self.open_terrain();
        }
        let factions = self.factions_text.as_deref();
        let doc = &mut self.world.doc;
        let written = match &self.terrain.session {
            Some(Ok(session)) => {
                let ground = session.saved_ground(doc.world());
                doc.save(&dir, Some(&ground), factions, &self.disk)
            }
            _ => doc.save(&dir, None, factions, &self.disk),
        };
        let written = match written {
            Ok(written) => written,
            Err(message) => {
                self.status = message;
                return;
            }
        };
        if written.is_empty() {
            self.status = "Nothing to save.".to_string();
            return;
        }
        self.status = format!("Saved {}.", written.join(", "));
        self.read_back(&dir, context);
    }

    /// Once the terrain edits are saved, gives the towns their copies of the
    /// ground again.
    pub fn save_town_ground(&mut self, context: &mut EditorContext) {
        if !std::mem::take(&mut self.terrain.just_saved) {
            return;
        }
        let (Some(Ok(session)), Some(dir)) = (&self.terrain.session, self.world.dir.clone()) else {
            return;
        };
        let doc = &mut self.world.doc;
        let ground = session.saved_ground(&doc.saved);
        let factions = self.factions_text.as_deref();
        match doc.save_ground(&dir, &ground, factions, &self.disk) {
            Ok(written) if written.is_empty() => {}
            Ok(_) => {
                self.status.push_str(" The towns there have the new ground.");
                self.read_back(&dir, context);
            }
            Err(why) => self.status.push_str(&format!(
                " But a town cannot be walked on that ground: {why} Smooth it or lay stairs, \
                 and save the towns."
            )),
        }
    }

    /// Reads the world back from the folder it was saved in, for the other
    /// modes and their checks.
    fn read_back(&mut self, dir: &std::path::Path, context: &mut EditorContext) {
        let mut status = std::mem::take(&mut self.status);
        match read_world_text(dir) {
            Ok(text) => {
                match load_world_with(&text, self.factions_text.as_deref(), &self.disk) {
                    Ok(world) => *context = EditorContext::from_world(&world),
                    Err(error) => status.push_str(&format!(" It does not load: {error}")),
                }
                self.main_text = text;
            }
            Err(error) => status.push_str(&format!(" Could not read it back: {error}")),
        }
        self.status = status;
        self.dirty = true;
        self.faction_stale = true;
    }
}

/// The left panel: the table picker, the buttons, the list and the problems.
pub fn panel(ui: &mut egui::Ui, state: &EditorState, actions: &mut Vec<WorldAction>) {
    let world = &state.world;
    let doc = &world.doc;
    ui.horizontal(|ui| {
        for (table, label) in [
            (WorldTable::Places, "Places"),
            (WorldTable::Roads, "Roads"),
            (WorldTable::Regions, "Regions"),
        ] {
            if ui.selectable_label(world.table == table, label).clicked() {
                actions.push(WorldAction::Table(table));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui.button("New").clicked() {
            actions.push(WorldAction::New);
        }
        let selected = match world.table {
            WorldTable::Places => world.place.is_some(),
            WorldTable::Roads => world.road.is_some(),
            WorldTable::Regions => world.region.is_some(),
        };
        if ui
            .add_enabled(selected, egui::Button::new("Delete"))
            .clicked()
        {
            actions.push(WorldAction::Delete);
        }
        ui.separator();
        if ui
            .add_enabled(doc.history.can_undo(), egui::Button::new("Undo"))
            .on_hover_text("Ctrl+Z")
            .clicked()
        {
            actions.push(WorldAction::Undo);
        }
        if ui
            .add_enabled(doc.history.can_redo(), egui::Button::new("Redo"))
            .on_hover_text("Ctrl+Y or Ctrl+Shift+Z")
            .clicked()
        {
            actions.push(WorldAction::Redo);
        }
        let can_save = doc.is_dirty() && world.problems.errors.is_empty();
        let save = ui.add_enabled(
            can_save && world.dir.is_some(),
            egui::Button::new("Save world"),
        );
        let save = if world.dir.is_none() {
            save.on_disabled_hover_text("Open the editor on a world folder to save.")
        } else {
            save.on_disabled_hover_text("Nothing to save, or an error to fix first.")
        };
        if save.clicked() {
            actions.push(WorldAction::Save);
        }
    });
    if doc.is_dirty() {
        ui.weak("Unsaved changes.");
    }
    shortcuts(ui, actions);
    ui.separator();

    let list_height = (ui.available_height() * 0.55).max(120.0);
    egui::ScrollArea::vertical()
        .id_salt("world_list")
        .max_height(list_height)
        .show(ui, |ui| match world.table {
            WorldTable::Places => {
                for (at, place) in doc.world().places.iter().enumerate() {
                    let label = format!("{} ({})", place.name, place.key);
                    if ui
                        .selectable_label(world.place == Some(at), label)
                        .clicked()
                    {
                        actions.push(WorldAction::SelectPlace(at));
                    }
                }
            }
            WorldTable::Roads => {
                for (at, road) in doc.world().roads.iter().enumerate() {
                    let label = format!(
                        "{} - {} ({} leagues)",
                        road.from,
                        road.to,
                        road.leagues.leagues()
                    );
                    if ui.selectable_label(world.road == Some(at), label).clicked() {
                        actions.push(WorldAction::SelectRoad(at));
                    }
                }
            }
            WorldTable::Regions => {
                for (at, region) in doc.world().regions.iter().enumerate() {
                    let label = format!("{} ({})", region.name, region.key.key());
                    if ui
                        .selectable_label(world.region == Some(at), label)
                        .clicked()
                    {
                        actions.push(WorldAction::SelectRegion(at));
                    }
                }
            }
        });

    ui.separator();
    problem_list(ui, &world.problems);
}

/// Ctrl+Z undoes and Ctrl+Y or Ctrl+Shift+Z redoes, while no field has the
/// focus (a field keeps those keys for its own text).
fn shortcuts(ui: &egui::Ui, actions: &mut Vec<WorldAction>) {
    if ui.ctx().memory(|memory| memory.focused().is_some()) {
        return;
    }
    let (undo, redo) = ui.input(|input| {
        let command = input.modifiers.command;
        let z = input.key_pressed(egui::Key::Z);
        let y = input.key_pressed(egui::Key::Y);
        (
            command && z && !input.modifiers.shift,
            command && (y || (z && input.modifiers.shift)),
        )
    });
    if undo {
        actions.push(WorldAction::Undo);
    }
    if redo {
        actions.push(WorldAction::Redo);
    }
}

fn problem_list(ui: &mut egui::Ui, problems: &WorldProblems) {
    ui.strong("Problems");
    if problems.errors.is_empty() && problems.warnings.is_empty() {
        ui.label("None.");
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt("world_problems")
        .show(ui, |ui| {
            for error in &problems.errors {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("Error: {error}"))
                            .color(egui::Color32::LIGHT_RED),
                    )
                    .wrap(),
                );
            }
            for warning in &problems.warnings {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("Warning: {warning}"))
                            .color(egui::Color32::from_rgb(230, 190, 90)),
                    )
                    .wrap(),
                );
            }
        });
}

/// Whether a field started or stopped being typed into or dragged this
/// frame: the start and end of one undo step.
#[derive(Default)]
struct Typing {
    begin: bool,
    end: bool,
}

impl Typing {
    fn track(&mut self, response: &egui::Response) {
        self.begin |= response.gained_focus() || response.drag_started();
        self.end |= response.lost_focus() || response.drag_stopped();
    }
}

/// The right panel: the form for the selected row.
pub fn central(ui: &mut egui::Ui, state: &mut EditorState, actions: &mut Vec<WorldAction>) {
    let EditorState {
        world,
        people,
        status,
        ..
    } = state;
    ui.horizontal(|ui| {
        for (view, label) in [
            (WorldView::Form, "Form"),
            (WorldView::Map, "Map"),
            (WorldView::Town, "Town"),
        ] {
            if ui.selectable_label(world.view == view, label).clicked() {
                world.view = view;
            }
        }
    });
    ui.separator();
    if world.view == WorldView::Map {
        world_map::map_view(ui, world, status);
        return;
    }
    if world.view == WorldView::Town {
        world_town::town_view(ui, world, status);
        return;
    }
    let mut typing = Typing::default();
    egui::ScrollArea::vertical()
        .id_salt("world_form")
        .show(ui, |ui| match world.table {
            WorldTable::Places => place_form(ui, world, people, status, &mut typing, actions),
            WorldTable::Roads => road_form(ui, world, status, &mut typing),
            WorldTable::Regions => region_form(ui, world, status, &mut typing),
        });
    // A field that took the focus or a drag that began opens a step even
    // before anything changes, so the whole of the typing undoes as one.
    if typing.begin {
        world.doc.begin_typing();
    }
    if typing.end {
        world.doc.end_typing();
    }
}

/// Hands a changed copy of a row to the document, opening the typing step
/// first when one began this frame.
fn commit(
    typing: &Typing,
    doc: &mut WorldDoc,
    status: &mut String,
    apply: impl FnOnce(&mut WorldDoc) -> Result<(), String>,
) {
    if typing.begin {
        doc.begin_typing();
    }
    if let Err(message) = apply(doc) {
        *status = message;
    }
}

/// A text field for a list of words between commas. Gives the new list
/// when it changed.
fn list_field(
    ui: &mut egui::Ui,
    drafts: &mut HashMap<egui::Id, String>,
    id: egui::Id,
    items: &[String],
    typing: &mut Typing,
) -> Option<Vec<String>> {
    let mut text = drafts.get(&id).cloned().unwrap_or_else(|| items.join(", "));
    let response = ui.add(
        egui::TextEdit::singleline(&mut text)
            .id(id)
            .hint_text("between commas"),
    );
    typing.track(&response);
    let changed = response.changed().then(|| {
        text.split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(str::to_string)
            .collect()
    });
    if response.has_focus() {
        drafts.insert(id, text);
    } else {
        drafts.remove(&id);
    }
    changed
}

/// A key field, or the key as plain text with what names it when something
/// does, since such a key cannot change.
fn key_field(ui: &mut egui::Ui, key: &mut String, users: &[String], typing: &mut Typing) {
    ui.horizontal(|ui| {
        ui.label("Key");
        if users.is_empty() {
            typing.track(&ui.text_edit_singleline(key));
        } else {
            ui.monospace(key.as_str());
            ui.weak(format!("named by {}", users.len()))
                .on_hover_text(users.join("\n"));
        }
    });
}

fn notes_field(ui: &mut egui::Ui, notes: &mut String, typing: &mut Typing) {
    ui.label("Notes");
    typing.track(
        &ui.add(
            egui::TextEdit::multiline(notes)
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        ),
    );
}

fn place_form(
    ui: &mut egui::Ui,
    world: &mut WorldMode,
    people: &[PersonFile],
    status: &mut String,
    typing: &mut Typing,
    actions: &mut Vec<WorldAction>,
) {
    let Some(at) = world.place else {
        ui.label("Pick a place from the list, or add a New one.");
        return;
    };
    let before = world.doc.world().places[at].clone();
    let mut after = before.clone();
    let users = world.doc.place_users(&before.key, people);
    let regions: Vec<(String, String)> = world
        .doc
        .world()
        .regions
        .iter()
        .map(|region| (region.key.key().to_string(), region.name.clone()))
        .collect();

    key_field(ui, &mut after.key, &users, typing);
    ui.horizontal(|ui| {
        ui.label("Name");
        typing.track(&ui.text_edit_singleline(&mut after.name));
    });
    ui.horizontal(|ui| {
        ui.label("Kind");
        enum_combo(
            ui,
            "place_kind",
            &mut after.kind,
            &PLACE_KINDS,
            place_kind_name,
        );
    });
    ui.horizontal(|ui| {
        ui.label("Region");
        let shown = before.region.as_ref().map(|r| r.key().to_string());
        let mut region = shown.clone();
        key_combo(ui, "place_region", &mut region, &regions);
        if region != shown {
            after.region = region.map(RegionId::new);
        }
    });
    ui.horizontal(|ui| {
        ui.label("On the map");
        match world.doc.layout().get(&before.key) {
            Some((x, y)) => ui.monospace(format!("({x}, {y})")),
            None => ui.weak("not placed: drawn beside a neighbour"),
        };
        if ui.button("Show on map").clicked() {
            if let Some(spot) = world_map::spots(world)[at] {
                world.map.look_at(spot);
            }
            world.view = WorldView::Map;
        }
    });
    ui.horizontal(|ui| {
        ui.label("Town grid");
        match world.doc.town_of(&before.key) {
            Some(town) => {
                let grid = &world.doc.world().towns[town];
                ui.monospace(format!("{} × {}", grid.width(), grid.depth()));
                if ui.button("Paint the town grid").clicked() {
                    world.view = WorldView::Town;
                }
            }
            None if before.sites.is_empty() => {
                ui.weak("none: it has no sites to walk to");
            }
            None => {
                if ui.button("Make a town grid").clicked() {
                    match world.doc.new_town(at) {
                        Ok(_) => {
                            *status = format!(
                                "Made a town grid for {}. It is not saved yet.",
                                before.key
                            );
                            world.view = WorldView::Town;
                        }
                        Err(message) => *status = message,
                    }
                }
            }
        }
    });
    ui.checkbox(
        &mut after.unconnected,
        "Unconnected: no road is meant to reach it",
    );

    let mut has_temple = after.temple.is_some();
    if ui.checkbox(&mut has_temple, "Temple").changed() {
        after.temple = has_temple.then(|| Temple {
            krypt_of: String::new(),
            rite: None,
            nedia: Vec::new(),
            tongues: Vec::new(),
            ruined: false,
        });
    }
    if let Some(temple) = &mut after.temple {
        ui.indent("temple", |ui| {
            ui.horizontal(|ui| {
                ui.label("Krypt of");
                typing.track(&ui.text_edit_singleline(&mut temple.krypt_of));
            });
            ui.horizontal(|ui| {
                ui.label("Rite");
                let mut rite = temple.rite.clone().unwrap_or_default();
                typing.track(&ui.text_edit_singleline(&mut rite));
                temple.rite = (!rite.is_empty()).then_some(rite);
            });
            ui.horizontal(|ui| {
                ui.label("Nedia");
                let id = egui::Id::new(("temple_nedia", at));
                if let Some(nedia) = list_field(ui, &mut world.drafts, id, &temple.nedia, typing) {
                    temple.nedia = nedia;
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Teaches");
                for tongue in Tongue::ALL {
                    let mut taught = temple.tongues.contains(&tongue);
                    if ui.checkbox(&mut taught, tongue.name()).changed() {
                        if taught {
                            temple.tongues.push(tongue);
                        } else {
                            temple.tongues.retain(|other| *other != tongue);
                        }
                    }
                }
            });
            ui.checkbox(&mut temple.ruined, "Ruined");
        });
    }
    notes_field(ui, &mut after.notes, typing);

    if after != before {
        commit(typing, &mut world.doc, status, |doc| {
            doc.set_place(at, after, people)
        });
    }

    ui.separator();
    ui.horizontal(|ui| {
        ui.strong("Sites");
        if ui.button("Add site").clicked() {
            actions.push(WorldAction::NewSite(at));
        }
    });
    if before.sites.is_empty() {
        ui.weak("None: the party cannot walk about in it. A first site is its gate.");
    }
    for (index, site) in before.sites.iter().enumerate() {
        ui.push_id(("site", at, index), |ui| {
            site_row(ui, world, people, status, typing, actions, at, index, site);
        });
    }

    ui.separator();
    ui.horizontal(|ui| {
        ui.strong("Roads");
        if ui.button("New road from here").clicked() {
            actions.push(WorldAction::NewRoadFrom(at));
        }
    });
    let roads: Vec<(usize, String)> = world
        .doc
        .world()
        .roads
        .iter()
        .enumerate()
        .filter(|(_, road)| road.from == before.key || road.to == before.key)
        .map(|(index, road)| {
            let other = if road.from == before.key {
                &road.to
            } else {
                &road.from
            };
            (
                index,
                format!("to {other}, {} leagues", road.leagues.leagues()),
            )
        })
        .collect();
    if roads.is_empty() {
        ui.weak("No road reaches it.");
    }
    for (index, label) in roads {
        if ui.link(label).clicked() {
            actions.push(WorldAction::SelectRoad(index));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn site_row(
    ui: &mut egui::Ui,
    world: &mut WorldMode,
    people: &[PersonFile],
    status: &mut String,
    typing: &mut Typing,
    actions: &mut Vec<WorldAction>,
    place: usize,
    index: usize,
    before: &Site,
) {
    let mut after = before.clone();
    let users = world.doc.site_users(place, &before.key, people);
    ui.horizontal_wrapped(|ui| {
        if users.is_empty() {
            ui.label("Key");
            typing.track(&ui.add(egui::TextEdit::singleline(&mut after.key).desired_width(90.0)));
        } else {
            ui.monospace(before.key.as_str())
                .on_hover_text(format!("Named by:\n{}", users.join("\n")));
        }
        ui.label("Name");
        typing.track(&ui.add(egui::TextEdit::singleline(&mut after.name).desired_width(160.0)));
        enum_combo(
            ui,
            ("site_kind", place, index),
            &mut after.kind,
            &SITE_KINDS,
            site_kind_name,
        );
        let delete = ui.add_enabled(users.is_empty(), egui::Button::new("Delete"));
        if delete
            .on_disabled_hover_text("Something names this site.")
            .clicked()
        {
            actions.push(WorldAction::DeleteSite(place, index));
        }
    });
    if after.kind == SiteKind::Gate {
        ui.horizontal(|ui| {
            ui.label("Faces the roads from");
            let id = egui::Id::new(("site_faces", place, index));
            if let Some(faces) = list_field(ui, &mut world.drafts, id, &after.faces, typing) {
                after.faces = faces;
            }
        });
    }
    if after != *before {
        commit(typing, &mut world.doc, status, |doc| {
            doc.set_site(place, index, after, people)
        });
    }
}

fn road_form(ui: &mut egui::Ui, world: &mut WorldMode, status: &mut String, typing: &mut Typing) {
    let Some(at) = world.road else {
        ui.label("Pick a road from the list, or add a New one.");
        return;
    };
    let before = world.doc.world().roads[at].clone();
    let mut after = before.clone();
    let places: Vec<(String, String)> = world
        .doc
        .world()
        .places
        .iter()
        .map(|place| (place.key.clone(), place.name.clone()))
        .collect();

    for (label, end) in [("From", &mut after.from), ("To", &mut after.to)] {
        ui.horizontal(|ui| {
            ui.label(label);
            let mut chosen = Some(end.clone());
            key_combo(ui, ("road_end", label), &mut chosen, &places);
            if let Some(key) = chosen {
                *end = key;
            }
        });
    }
    ui.horizontal(|ui| {
        ui.label("Leagues");
        let mut leagues = before.leagues.leagues();
        let response = ui.add(
            egui::DragValue::new(&mut leagues)
                .speed(0.1)
                .range(0.0..=10_000.0)
                .max_decimals(2),
        );
        typing.track(&response);
        if response.changed() {
            if let Some(length) = Distance::from_leagues_f64(leagues) {
                after.leagues = length;
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label("Encounter chance");
        let response = ui.add(
            egui::DragValue::new(&mut after.encounter_chance)
                .range(0..=100)
                .suffix("%"),
        );
        typing.track(&response);
    });
    if !before.crossings.is_empty() {
        ui.weak(format!(
            "{} crossing(s) on it, kept as they are; edit them in roads.ron.",
            before.crossings.len()
        ));
    }
    notes_field(ui, &mut after.notes, typing);

    if after != before {
        commit(typing, &mut world.doc, status, |doc| {
            doc.set_road(at, after)
        });
    }
}

fn region_form(ui: &mut egui::Ui, world: &mut WorldMode, status: &mut String, typing: &mut Typing) {
    let Some(at) = world.region else {
        ui.label("Pick a region from the list, or add a New one.");
        return;
    };
    let before: Region = world.doc.world().regions[at].clone();
    let users = world.doc.region_users(before.key.key());
    let mut key = before.key.key().to_string();
    let mut after = before.clone();
    key_field(ui, &mut key, &users, typing);
    if key != before.key.key() {
        after.key = RegionId::new(key);
    }
    ui.horizontal(|ui| {
        ui.label("Name");
        typing.track(&ui.text_edit_singleline(&mut after.name));
    });
    notes_field(ui, &mut after.notes, typing);
    if after != before {
        commit(typing, &mut world.doc, status, |doc| {
            doc.set_region(at, after)
        });
    }
    ui.separator();
    ui.strong("Places in it");
    if users.is_empty() {
        ui.weak("None.");
    }
    for user in users {
        ui.label(user);
    }
}

#[cfg(test)]
mod tests;
