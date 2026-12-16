//! The NPC editor: an egui screen over the Bevy window, started with
//! `cargo bevy -- --edit [data file]`.
//!
//! The layout is a people list on the left with its problems beneath, and
//! on the right a tab per part of a person. Each tab is a module with a
//! `ui(ui, file, context)` function; to add one, add a [`Tab`] variant,
//! a module, and a line in [`tab_ui`].

mod action;
mod condition;
mod dialogue;
mod faction_doc;
mod factions;
mod factions_mode;
mod ground_preview;
mod inventory;
mod location;
mod logic;
mod quest_doc;
mod quests_mode;
mod schedule;
mod sheet;
mod sprites;
mod terrain_mode;
mod test_pane;
mod town_paint;
mod trigger;
mod widgets;
mod world_doc;
mod world_map;
mod world_mode;
mod world_town;

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts, EguiPrimaryContextPass};
use std::path::{Path, PathBuf};
use varif_core::{
    load_world_with, parse_factions_file, parse_world_file, read_factions_file, Faction, Hostility,
    PersonFile, World,
};

use faction_doc::FactionDoc;

pub use sprites::SpritePreviews;

use logic::{
    blank_person, copy_key, delete_person, find_problems, is_saved, people_from, person_from_main,
    person_path, unique_key, write_person, NEW_KEY,
};

/// The tabs of the editor, in the order they are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Sheet,
    Inventory,
    Location,
    Factions,
    Sprites,
    Dialogue,
}

impl Tab {
    pub const ALL: [Tab; 6] = [
        Tab::Sheet,
        Tab::Inventory,
        Tab::Location,
        Tab::Factions,
        Tab::Sprites,
        Tab::Dialogue,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Sheet => "Sheet",
            Tab::Inventory => "Inventory",
            Tab::Location => "Location & schedule",
            Tab::Factions => "Factions",
            Tab::Sprites => "Sprites",
            Tab::Dialogue => "Dialogue",
        }
    }
}

/// What the editor is editing: the people, the factions file, or the
/// world's regions, places and roads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    People,
    Factions,
    World,
    Quests,
    /// Sculpting the generated ground (roadmap step 68).
    Terrain,
}

/// A place's key and name, with its sites' keys and names.
pub type PlaceInfo = (String, String, Vec<(String, String)>);

/// Each place of `world`, with its sites, as the tabs show them.
pub fn place_infos(world: &World) -> Vec<PlaceInfo> {
    world
        .places
        .iter()
        .map(|place| {
            let sites = place
                .sites
                .iter()
                .map(|site| (site.key.clone(), site.name.clone()))
                .collect();
            (place.key.clone(), place.name.clone(), sites)
        })
        .collect()
}

/// What the tabs need to know about the world, built from the loaded data
/// file (and again when World mode saves).
#[derive(Resource, Clone, Debug)]
pub struct EditorContext {
    /// Each place's key and name, with its sites' keys and names.
    pub places: Vec<PlaceInfo>,
    /// The live hostility table, for showing how factions stand.
    pub hostility: Hostility,
    /// The loaded factions, in file order.
    pub factions: Vec<Faction>,
    /// The data file's general dialogue lines, which a new tree starts from.
    pub general: Vec<varif_core::DialogueLine>,
    /// Each road's two ends, by place key, in the data's order.
    pub roads: Vec<(String, String)>,
    /// The hour a new game starts, counted from hour 0 of year 0.
    pub start_hour: u64,
    /// Each region's key and name, in the data's order.
    pub regions: Vec<(String, String)>,
}

impl EditorContext {
    /// What the tabs need from a loaded world.
    pub fn from_world(world: &World) -> EditorContext {
        let key = |id: varif_core::PlaceId| {
            world
                .place(id)
                .map(|place| place.key.clone())
                .unwrap_or_default()
        };
        EditorContext {
            places: place_infos(world),
            hostility: world.hostility.clone(),
            factions: world.factions.clone(),
            general: world.dialogue.clone(),
            roads: world
                .roads
                .iter()
                .map(|road| (key(road.a), key(road.b)))
                .collect(),
            start_hour: world.absolute_hour(),
            regions: world
                .regions
                .iter()
                .map(|region| (region.key.key().to_string(), region.name.clone()))
                .collect(),
        }
    }
}

/// Where the main file's people live when the editor is built from text,
/// not a path: the cast file of the world folder.
const DEFAULT_DATA_FILE: &str = "world/cast.ron";

/// Everything the editor is holding.
#[derive(Resource)]
pub struct EditorState {
    /// The text of the main data file, which every check loads against.
    pub main_text: String,
    /// The text of `factions.ron`, when there is one. Every check loads
    /// against it too.
    pub factions_text: Option<String>,
    /// The main data file's name, for messages.
    pub data_file: String,
    /// The folder the data file is in. People are saved to `people/` in it.
    pub data_dir: PathBuf,
    /// Everyone in the list, with their unsaved edits.
    pub people: Vec<PersonFile>,
    /// True for a person who came from the main data file. Such a person
    /// is marked until they are saved to `data/people/`.
    pub from_file: Vec<bool>,
    /// True for a person edited since they were loaded or last saved.
    pub edited: Vec<bool>,
    /// The key each person had when loaded or last saved, to notice a
    /// rename.
    pub saved_key: Vec<String>,
    /// Keys in the main data file, to know when a save shadows one.
    pub main_keys: Vec<String>,
    /// The people files on disk now, as (file stem, text), for the checks.
    pub disk: Vec<(String, String)>,
    pub selected: Option<usize>,
    pub tab: Tab,
    pub mode: Mode,
    /// `factions.ron` as it is being edited.
    pub faction_doc: FactionDoc,
    pub selected_faction: Option<String>,
    /// The key typed into the rename field.
    pub rename_to: String,
    /// Keys of people a faction rename changed, until Save factions writes them.
    pub renamed_people: Vec<String>,
    /// What is wrong with the factions file as it stands, when it is.
    pub faction_problems: Option<String>,
    /// True when `faction_problems` needs working out again.
    pub faction_stale: bool,
    /// True when the selected person's problems need working out again.
    /// The check reloads the whole data file, so it only runs after a
    /// change.
    pub dirty: bool,
    /// People files that do not load, as (file stem, error). They are set
    /// aside: not in `people` and not used by the checks.
    pub broken: Vec<(String, String)>,
    /// The selected person's problems, errors first, ready to show.
    pub problems: Vec<String>,
    /// True when `problems` holds an error. That stops a save.
    pub has_error: bool,
    pub status: String,
    /// True while the delete confirmation is open.
    pub confirm_delete: bool,
    /// World mode: the regions, places and roads being edited.
    pub world: world_mode::WorldMode,
    /// The schedule scrubber, in hours from the start of the day a new game
    /// starts on. Everyone's whereabouts are shown at this hour.
    pub scrub: u64,
    /// Quests mode: the quests of `data/quests/` being edited.
    pub quests: quests_mode::QuestsMode,
    /// Terrain mode: sculpting the ground of the world folder.
    pub terrain: terrain_mode::TerrainMode,
}

impl EditorState {
    /// Reads the data file and the people files beside it.
    pub fn load(path: &Path) -> Result<(EditorState, EditorContext), String> {
        let main_text = varif_core::read_world_text(path)
            .map_err(|error| format!("Could not open {}: {error}", path.display()))?;
        let data_dir = path
            .parent()
            .map(Path::to_path_buf)
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or_else(|| PathBuf::from("."));
        let factions_text = read_factions_file(path).map_err(|error| {
            format!(
                "Could not read the factions file beside {}: {error}",
                path.display()
            )
        })?;
        let (mut state, context) = EditorState::from_parts(main_text, factions_text, data_dir)
            .map_err(|error| format!("Could not load {}: {error}", path.display()))?;
        // World mode saves into a world folder, never into a single file.
        state.world.dir = path.is_dir().then(|| path.to_path_buf());
        // The map layout is beside the data, where the game reads it.
        let layout = world_doc::layout_path(path);
        match std::fs::read_to_string(&layout) {
            Ok(text) => {
                let world = state.world.doc.world().clone();
                match world_doc::WorldDoc::with_layout(world, &text) {
                    Ok(doc) => state.world.doc = doc,
                    Err(message) => state.status = message,
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => state.status = format!("Could not read {}: {error}", layout.display()),
        }
        if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
            // In a world folder the people of the main file are in its cast file.
            state.data_file = if path.is_dir() {
                format!("{name}/cast.ron")
            } else {
                name.to_string()
            };
        }
        Ok((state, context))
    }

    /// Builds the editor from the main data file's text and its folder.
    /// Only a main file that does not load is an error: a people file that
    /// does not load is set aside and listed under the problems, so the
    /// editor can still be used to fix it.
    pub fn from_parts(
        main_text: String,
        factions_text: Option<String>,
        data_dir: PathBuf,
    ) -> Result<(EditorState, EditorContext), String> {
        let headless = logic::without_heads(factions_text.as_deref());
        let main_keys: Vec<String> = people_from(&main_text, headless.as_deref(), &[])?
            .into_iter()
            .map(|file| file.key)
            .collect();
        let mut status = String::new();
        let (disk, broken) = match logic::read_disk(&data_dir, &main_text, factions_text.as_deref())
        {
            Ok(split) => split,
            Err(error) => {
                status = format!("Could not read data/people/: {error}");
                (Vec::new(), Vec::new())
            }
        };
        if !broken.is_empty() {
            status = format!(
                "{} people file(s) do not load and are set aside; see below the list.",
                broken.len()
            );
        }
        let world = load_world_with(&main_text, factions_text.as_deref(), &disk)
            .map_err(|error| error.to_string())?;
        let people = people_from(&main_text, factions_text.as_deref(), &disk)?;

        let context = EditorContext::from_world(&world);
        let world_file = parse_world_file(&main_text).map_err(|error| error.to_string())?;
        let faction_file = match factions_text.as_deref() {
            Some(text) => parse_factions_file(text).map_err(|error| error.to_string())?,
            None => factions_mode::legacy_file(),
        };
        let (quests, quest_message) = quests_mode::QuestsMode::load(&data_dir);
        if let Some(message) = quest_message {
            if !status.is_empty() {
                status.push(' ');
            }
            status.push_str(&message);
        }
        let state = EditorState {
            quests,
            from_file: people
                .iter()
                .map(|file| main_keys.contains(&file.key))
                .collect(),
            edited: vec![false; people.len()],
            saved_key: people.iter().map(|file| file.key.clone()).collect(),
            main_keys,
            people,
            main_text,
            factions_text,
            data_file: DEFAULT_DATA_FILE.to_string(),
            data_dir,
            disk,
            broken,
            selected: None,
            tab: Tab::Sheet,
            mode: Mode::People,
            faction_doc: FactionDoc::new(faction_file),
            selected_faction: None,
            rename_to: String::new(),
            renamed_people: Vec::new(),
            faction_problems: None,
            faction_stale: true,
            dirty: false,
            problems: Vec::new(),
            has_error: false,
            status,
            confirm_delete: false,
            world: world_mode::WorldMode::new(world_file, None),
            scrub: schedule::hour_of_day(context.start_hour),
            terrain: terrain_mode::TerrainMode::default(),
        };
        Ok((state, context))
    }

    fn keys_except(&self, skip: usize) -> Vec<&str> {
        self.people
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != skip)
            .map(|(_, file)| file.key.as_str())
            .collect()
    }

    /// Every key a new person must avoid: the list, and the stems of set
    /// aside files, which are still in `data/people/`.
    fn all_keys(&self) -> Vec<&str> {
        self.people
            .iter()
            .map(|file| file.key.as_str())
            .chain(self.broken.iter().map(|(stem, _)| stem.as_str()))
            .collect()
    }

    fn set_aside_stems(&self) -> Vec<&str> {
        self.broken.iter().map(|(stem, _)| stem.as_str()).collect()
    }

    /// True when the person at `index` should be marked: from the main
    /// data file and not yet in `data/people/`.
    fn is_unsaved_main_person(&self, index: usize) -> bool {
        self.from_file[index] && !is_saved(&self.disk, &self.people[index].key)
    }

    /// Picks someone, or no one.
    fn select(&mut self, index: Option<usize>) {
        self.selected = index;
        self.confirm_delete = false;
        self.dirty = true;
    }

    /// Works out the selected person's problems again, if they are stale.
    fn refresh_problems(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        self.problems.clear();
        self.has_error = false;
        let Some(index) = self.selected else {
            return;
        };
        // A renamed person's old file goes when the new one is written, so
        // the check must not see it.
        let old_key = &self.saved_key[index];
        let disk: Vec<(String, String)> = if *old_key != self.people[index].key {
            self.disk
                .iter()
                .filter(|(stem, _)| stem != old_key)
                .cloned()
                .collect()
        } else {
            self.disk.clone()
        };
        let found = find_problems(
            &self.main_text,
            self.factions_text.as_deref(),
            &disk,
            &self.people[index],
            &self.keys_except(index),
            &self.set_aside_stems(),
        );
        self.has_error = !found.errors.is_empty();
        self.problems = found
            .errors
            .into_iter()
            .map(|message| format!("Error: {message}"))
            .chain(
                found
                    .warnings
                    .into_iter()
                    .map(|message| format!("Warning: {message}")),
            )
            .collect();
    }

    /// Reads `data/people/` again. On failure the old list stays and the
    /// error says so.
    fn reload_disk(&mut self) -> Result<(), String> {
        match logic::read_disk(
            &self.data_dir,
            &self.main_text,
            self.factions_text.as_deref(),
        ) {
            Ok((disk, broken)) => {
                self.disk = disk;
                self.broken = broken;
                Ok(())
            }
            Err(error) => Err(format!("Could not re-read data/people/: {error}")),
        }
    }

    fn add_person(&mut self, file: PersonFile, from_file: bool) {
        self.saved_key.push(file.key.clone());
        self.people.push(file);
        self.from_file.push(from_file);
        self.edited.push(true);
        self.select(Some(self.people.len() - 1));
    }

    fn remove_person(&mut self, index: usize) {
        self.people.remove(index);
        self.from_file.remove(index);
        self.edited.remove(index);
        self.saved_key.remove(index);
        let next = if self.people.is_empty() {
            None
        } else {
            Some(index.min(self.people.len() - 1))
        };
        self.select(next);
    }

    fn new_person(&mut self, first_place: &str, first_site: Option<&str>) {
        let key = unique_key(NEW_KEY, &self.all_keys());
        self.add_person(blank_person(&key, first_place, first_site), false);
        self.status = format!("Started {key}. It is not saved yet.");
    }

    fn duplicate(&mut self) {
        let Some(index) = self.selected else {
            return;
        };
        let mut file = self.people[index].clone();
        file.key = copy_key(&file.key, &self.all_keys());
        self.status = format!("Copied to {}. It is not saved yet.", file.key);
        self.add_person(file, false);
    }

    fn save(&mut self) {
        let Some(index) = self.selected else {
            return;
        };
        let old_key = self.saved_key[index].clone();
        if old_key != self.people[index].key {
            let headed = self.factions_headed_by(&old_key);
            if !headed.is_empty() {
                self.status = format!(
                    "Not saved: {} heads {}; choose another head in Factions mode first.",
                    self.people[index].name,
                    headed.join(", ")
                );
                return;
            }
        }
        // An edit made this frame may not have been checked yet.
        self.refresh_problems();
        if self.has_error {
            self.status = "Not saved: fix the errors listed under Problems.".to_string();
            return;
        }
        let file = &self.people[index];
        match write_person(&self.data_dir, file) {
            Ok(path) => {
                let key = file.key.clone();
                let old_key = std::mem::replace(&mut self.saved_key[index], key.clone());
                let data_file = &self.data_file;
                let mut status = format!("Saved {}.", path.display());
                if self.main_keys.contains(&key) {
                    status = format!(
                        "Saved. The copy of {key} in {data_file} is now shadowed and can be deleted by hand."
                    );
                }
                if old_key != key {
                    // A rename moves the person: the old file goes once the
                    // new one is written.
                    if is_saved(&self.disk, &old_key) {
                        match delete_person(&self.data_dir, &old_key) {
                            Ok(_) => status.push_str(&format!(
                                " Renamed from {old_key}; {old_key}.ron was removed from data/people/."
                            )),
                            Err(error) => status.push_str(&format!(
                                " Renamed from {old_key}, but could not remove {old_key}.ron: {error}"
                            )),
                        }
                    }
                    if self.main_keys.contains(&old_key) {
                        status.push_str(&format!(
                            " The entry for {old_key} in {data_file} still exists and will still load; the editor never edits that file."
                        ));
                    }
                }
                if let Err(message) = self.reload_disk() {
                    status.push(' ');
                    status.push_str(&message);
                }
                self.status = status;
                self.edited[index] = false;
                self.dirty = true;
            }
            Err(error) => self.status = format!("Could not save: {error}"),
        }
    }

    fn delete(&mut self) {
        self.confirm_delete = false;
        let Some(index) = self.selected else {
            return;
        };
        let key = self.people[index].key.clone();
        let headed = self.factions_headed_by(&key);
        if !headed.is_empty() {
            self.status = format!(
                "Not deleted: {} heads {}; choose another head in Factions mode first.",
                self.people[index].name,
                headed.join(", ")
            );
            return;
        }
        if !is_saved(&self.disk, &key) {
            if self.from_file[index] {
                self.status = "Not in data/people/ \u{2014} nothing to delete".to_string();
            } else {
                self.remove_person(index);
                self.status = format!("Dropped the unsaved person {key}.");
            }
            return;
        }
        match delete_person(&self.data_dir, &key) {
            Ok(_) => {
                self.status = format!("Deleted {}.", person_path(&self.data_dir, &key).display());
                if let Err(message) = self.reload_disk() {
                    self.status.push(' ');
                    self.status.push_str(&message);
                }
                match self.from_file[index]
                    .then(|| person_from_main(&self.main_text, self.factions_text.as_deref(), &key))
                {
                    Some(Some(original)) => {
                        self.people[index] = original;
                        self.saved_key[index] = key.clone();
                        self.edited[index] = false;
                        let note = format!(" The {} copy is back in the list.", self.data_file);
                        self.status.push_str(&note);
                        self.dirty = true;
                    }
                    _ => self.remove_person(index),
                }
            }
            Err(error) => self.status = format!("Could not delete: {error}"),
        }
    }
}

/// Starts the editor: adds the egui system. The caller inserts the
/// [`EditorState`] and [`EditorContext`] from [`EditorState::load`].
pub struct EditorPlugin;

impl Plugin for EditorPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(SpritePreviews::scanned())
            .add_systems(Startup, spawn_camera)
            .add_systems(EguiPrimaryContextPass, editor_ui);
    }
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn(Camera2d);
}

/// What a click in the people panel asks for. Collected while drawing and
/// carried out afterwards, so the drawing code does not mutate the list it
/// is walking.
enum Action {
    Select(usize),
    New,
    Duplicate,
    AskDelete,
    ConfirmDelete,
    CancelDelete,
    Save,
}

fn editor_ui(
    mut contexts: EguiContexts,
    mut state: ResMut<EditorState>,
    mut context: ResMut<EditorContext>,
    mut previews: ResMut<SpritePreviews>,
    server: Res<AssetServer>,
    images: Res<Assets<Image>>,
) -> Result {
    let egui_ctx = contexts.ctx_mut()?.clone();
    sprites::update_previews(&mut previews, &server, &images, |handle| {
        contexts.add_image(bevy_egui::EguiTextureHandle::Strong(handle))
    });
    let state = &mut *state;
    state.refresh_problems();
    state.refresh_faction_problems();
    if state.mode == Mode::World {
        state.refresh_world_problems();
    }
    if state.mode == Mode::Quests {
        state.refresh_quest_problems();
    }
    let places = if state.mode == Mode::Terrain {
        state.open_terrain()
    } else {
        Vec::new()
    };

    let mut actions: Vec<Action> = Vec::new();
    let mut faction_actions: Vec<factions_mode::FactionAction> = Vec::new();
    let mut world_actions: Vec<world_mode::WorldAction> = Vec::new();
    let mut quest_actions: Vec<quests_mode::QuestAction> = Vec::new();
    let mut root = egui::Ui::new(
        egui_ctx.clone(),
        "editor_root".into(),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(egui_ctx.viewport_rect()),
    );

    egui::Panel::left("people_panel")
        .default_size(280.0)
        .show(&mut root, |ui| {
            if let Some(mode) = factions_mode::mode_switch(ui, state.mode) {
                state.set_mode(mode);
            }
            ui.separator();
            match state.mode {
                Mode::People => people_panel(ui, state, &mut actions),
                Mode::Factions => factions_mode::panel(ui, state, &mut faction_actions),
                Mode::World => world_mode::panel(ui, state, &mut world_actions),
                Mode::Quests => quests_mode::panel(ui, state, &mut quest_actions),
                Mode::Terrain => {
                    terrain_mode::panel(ui, &mut state.terrain, &places, &mut state.status)
                }
            }
        });
    egui::Panel::bottom("status_panel").show(&mut root, |ui| {
        ui.label(if state.status.is_empty() {
            "Ready."
        } else {
            &state.status
        });
    });
    egui::CentralPanel::default().show(&mut root, |ui| match state.mode {
        Mode::People => central_panel(ui, state, &context, &mut previews),
        Mode::Factions => factions_mode::central(ui, state, &mut faction_actions),
        Mode::World => world_mode::central(ui, state, &mut world_actions),
        Mode::Quests => quests_mode::central(ui, state, &context, &mut quest_actions),
        Mode::Terrain => terrain_mode::central(ui, &mut state.terrain),
    });

    if state.mode == Mode::World {
        ground_preview::world_window(&egui_ctx, &mut state.world);
    }
    if state.mode == Mode::Terrain {
        terrain_mode::preview_window(&egui_ctx, &mut state.terrain);
    }

    if state.mode == Mode::People && state.confirm_delete {
        if let Some(index) = state.selected {
            let key = state.people[index].key.clone();
            egui::Window::new("Delete person")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(&egui_ctx, |ui| {
                    ui.label(format!(
                        "Delete {key}.ron from data/people/? {} is not touched.",
                        state.data_file
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Delete").clicked() {
                            actions.push(Action::ConfirmDelete);
                        }
                        if ui.button("Cancel").clicked() {
                            actions.push(Action::CancelDelete);
                        }
                    });
                });
        }
    }

    // A place with sites needs one named, so a new person stands at the
    // first place's first site.
    let (first_place, first_site) = context
        .places
        .first()
        .map(|(key, _, sites)| (key.clone(), sites.first().map(|(site, _)| site.clone())))
        .unwrap_or_default();
    for action in faction_actions {
        state.run_faction_action(action, &mut context);
    }
    for action in world_actions {
        state.run_world_action(action, &mut context);
    }
    for action in quest_actions {
        state.run_quest_action(action);
    }
    for action in actions {
        match action {
            Action::Select(index) => state.select(Some(index)),
            Action::New => state.new_person(&first_place, first_site.as_deref()),
            Action::Duplicate => state.duplicate(),
            Action::AskDelete => state.confirm_delete = true,
            Action::ConfirmDelete => state.delete(),
            Action::CancelDelete => state.confirm_delete = false,
            Action::Save => state.save(),
        }
    }
    Ok(())
}

impl EditorState {
    /// Opens Terrain mode's session the first time it is shown, on the
    /// world folder and the world's seed, looking at the first place. Returns
    /// the places to jump to.
    fn open_terrain(&mut self) -> Vec<(String, varif_core::ChunkCoord)> {
        let names: Vec<String> = self
            .world
            .doc
            .world()
            .places
            .iter()
            .map(|place| place.name.clone())
            .collect();
        let places = terrain_mode::place_chunks(&names, &world_map::spots(&self.world));
        if self.terrain.session.is_none() {
            let seed = parse_world_file(&self.main_text).map_or(0, |file| file.start.seed);
            let start = places.first().map(|(_, chunk)| *chunk);
            self.terrain.open(self.world.dir.as_deref(), seed, start);
        }
        places
    }
}

fn people_panel(ui: &mut egui::Ui, state: &EditorState, actions: &mut Vec<Action>) {
    ui.heading("People");
    ui.horizontal_wrapped(|ui| {
        if ui.button("New").clicked() {
            actions.push(Action::New);
        }
        let selected = state.selected.is_some();
        if ui
            .add_enabled(selected, egui::Button::new("Duplicate"))
            .clicked()
        {
            actions.push(Action::Duplicate);
        }
        if ui
            .add_enabled(selected, egui::Button::new("Delete"))
            .clicked()
        {
            actions.push(Action::AskDelete);
        }
        let can_save = selected && !state.has_error;
        if ui
            .add_enabled(can_save, egui::Button::new("Save"))
            .clicked()
        {
            actions.push(Action::Save);
        }
    });
    ui.small(format!(
        "* from {}, not yet saved to data/people/",
        state.data_file
    ));
    ui.separator();

    let list_height = (ui.available_height() * 0.6).max(120.0);
    egui::ScrollArea::vertical()
        .id_salt("people_list")
        .max_height(list_height)
        .show(ui, |ui| {
            for (index, file) in state.people.iter().enumerate() {
                let mut label = format!("{} ({})", file.name, file.key);
                if state.is_unsaved_main_person(index) {
                    label.push_str(" *");
                }
                if state.edited[index] {
                    label.push_str(" \u{2022}");
                }
                let chosen = state.selected == Some(index);
                if ui.selectable_label(chosen, label).clicked() {
                    actions.push(Action::Select(index));
                }
            }
        });

    if !state.broken.is_empty() {
        ui.separator();
        ui.strong("People files that do not load");
        for (stem, error) in &state.broken {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("{stem}.ron: {error}"))
                        .color(egui::Color32::LIGHT_RED),
                )
                .wrap(),
            );
        }
    }

    ui.separator();
    ui.strong("Problems");
    egui::ScrollArea::vertical()
        .id_salt("problems")
        .show(ui, |ui| {
            if state.selected.is_none() {
                ui.weak("Nobody selected.");
            } else if state.problems.is_empty() {
                ui.label("None.");
            }
            for problem in &state.problems {
                let colour = if problem.starts_with("Error") {
                    egui::Color32::LIGHT_RED
                } else {
                    egui::Color32::YELLOW
                };
                ui.add(egui::Label::new(egui::RichText::new(problem).color(colour)).wrap());
            }
        });
}

fn central_panel(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    context: &EditorContext,
    previews: &mut SpritePreviews,
) {
    let EditorState {
        people,
        selected,
        tab,
        dirty,
        edited,
        main_text,
        factions_text,
        disk,
        scrub,
        confirm_delete,
        quests,
        ..
    } = state;
    let Some(index) = *selected else {
        ui.label("Pick someone from the list, or start a New person.");
        return;
    };
    // The Location tab's timeline shows everyone else too.
    let others: Vec<PersonFile> = if *tab == Tab::Location {
        people
            .iter()
            .enumerate()
            .filter(|(at, _)| *at != index)
            .map(|(_, file)| file.clone())
            .collect()
    } else {
        Vec::new()
    };
    let file = &mut people[index];
    let before = file.clone();

    if *tab == Tab::Dialogue {
        egui::Panel::right("test_pane")
            .default_size(320.0)
            .show(ui, |ui| {
                test_pane::ui(ui, file, main_text, factions_text.as_deref(), disk)
            });
    }

    egui::Grid::new("person_header")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Key");
            ui.text_edit_singleline(&mut file.key);
            ui.end_row();
            ui.label("Name");
            ui.text_edit_singleline(&mut file.name);
            ui.end_row();
            ui.label("Title");
            ui.text_edit_singleline(&mut file.title);
            ui.end_row();
        });
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        for option in Tab::ALL {
            ui.selectable_value(tab, option, option.label());
        }
    });
    ui.separator();
    let mut open = None;
    egui::ScrollArea::vertical()
        .id_salt("tab_body")
        .show(ui, |ui| match *tab {
            Tab::Location => open = location::ui(ui, file, context, scrub, &others),
            Tab::Dialogue => {
                tab_ui(*tab, ui, file, context, previews);
                ui.separator();
                dialogue::topics_ui(ui, file, context, &quests.quests);
            }
            _ => tab_ui(*tab, ui, file, context, previews),
        });

    if *file != before {
        edited[index] = true;
        *dirty = true;
    }
    // A name clicked in the timeline's list opens that person.
    if let Some(at) = open.and_then(|key| people.iter().position(|p| p.key == key)) {
        *selected = Some(at);
        *confirm_delete = false;
        *dirty = true;
    }
}

/// Draws the body of one tab.
fn tab_ui(
    tab: Tab,
    ui: &mut egui::Ui,
    file: &mut PersonFile,
    context: &EditorContext,
    previews: &mut SpritePreviews,
) {
    match tab {
        Tab::Sheet => sheet::ui(ui, file, context),
        Tab::Inventory => inventory::ui(ui, file, context),
        // Drawn by the caller, which has the others for its timeline.
        Tab::Location => {}
        Tab::Factions => factions::ui(ui, file, context),
        Tab::Sprites => sprites::ui(ui, file, previews),
        Tab::Dialogue => dialogue::ui(ui, file, context),
    }
}

/// A dropdown over a fixed list of choices, for the tabs to share.
pub fn combo<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut T,
    all: &[T],
    name: fn(T) -> &'static str,
) {
    widgets::enum_combo(ui, id, value, all, name);
}

#[cfg(test)]
mod tests {
    use super::logic::{scratch_dir, TEST_MAIN};
    use super::*;
    use std::fs;
    use varif_core::{factions_file_text, parse_factions_file, FactionId};

    fn state_in(dir: &Path) -> EditorState {
        EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf())
            .unwrap()
            .0
    }

    fn index_of(state: &EditorState, key: &str) -> usize {
        state.people.iter().position(|p| p.key == key).unwrap()
    }

    #[test]
    fn saving_a_main_file_person_marks_it_saved_and_says_it_is_shadowed() {
        let dir = scratch_dir();
        let mut state = state_in(&dir);
        let at = index_of(&state, "jonnoj");
        assert!(state.is_unsaved_main_person(at));

        state.select(Some(at));
        state.people[at].sheet.as_mut().unwrap().age += 1;
        state.save();

        assert!(person_path(&dir, "jonnoj").exists(), "{}", state.status);
        assert!(state.status.contains("world/cast.ron is now shadowed"));
        assert!(!state.is_unsaved_main_person(at));
        assert!(!state.edited[at]);
    }

    #[test]
    fn renaming_a_saved_person_moves_the_file() {
        let dir = scratch_dir();
        let mut state = state_in(&dir);
        let at = index_of(&state, "jonnoj");
        state.select(Some(at));
        state.people[at].name = "Changed".to_string();
        state.save();
        assert!(person_path(&dir, "jonnoj").exists(), "{}", state.status);

        state.people[at].key = "jonno-moved".to_string();
        state.dirty = true;
        state.save();

        assert!(
            person_path(&dir, "jonno-moved").exists(),
            "{}",
            state.status
        );
        assert!(!person_path(&dir, "jonnoj").exists(), "{}", state.status);
        assert!(
            state.status.contains("jonnoj.ron was removed"),
            "{}",
            state.status
        );
        assert!(!is_saved(&state.disk, "jonnoj"));
        assert!(is_saved(&state.disk, "jonno-moved"));
    }

    #[test]
    fn renaming_an_unsaved_main_file_person_says_the_main_entry_remains() {
        let dir = scratch_dir();
        let mut state = state_in(&dir);
        let at = index_of(&state, "jonnoj");
        state.select(Some(at));
        state.people[at].key = "jonno-moved".to_string();
        state.dirty = true;
        state.save();

        assert!(
            person_path(&dir, "jonno-moved").exists(),
            "{}",
            state.status
        );
        assert!(!person_path(&dir, "jonnoj").exists());
        assert!(
            state
                .status
                .contains("entry for jonnoj in world/cast.ron still exists"),
            "{}",
            state.status
        );
        assert!(!state.status.contains("until you Delete"));
    }

    #[test]
    fn save_checks_for_itself_and_refuses_an_error() {
        let dir = scratch_dir();
        let mut state = state_in(&dir);
        let at = index_of(&state, "jonnoj");
        state.select(Some(at));
        state.refresh_problems();
        assert!(!state.has_error);

        // An edit this frame, not yet checked: Save must still refuse.
        state.people[at].at = "nowhere".to_string();
        state.dirty = true;
        state.save();

        assert!(state.has_error);
        assert!(!person_path(&dir, "jonnoj").exists());
    }

    #[test]
    fn deleting_a_saved_main_file_person_restores_the_original() {
        let dir = scratch_dir();
        let mut state = state_in(&dir);
        let at = index_of(&state, "jonnoj");
        let original = state.people[at].clone();
        state.select(Some(at));
        state.people[at].name = "Changed".to_string();
        state.save();
        let count = state.people.len();

        state.delete();

        assert!(!person_path(&dir, "jonnoj").exists());
        assert_eq!(state.people.len(), count);
        assert_eq!(state.people[at], original);
        assert!(state.is_unsaved_main_person(at));
        assert!(state.status.contains("back in the list"));
    }

    #[test]
    fn deleting_an_unsaved_main_file_person_does_nothing() {
        let dir = scratch_dir();
        let mut state = state_in(&dir);
        let at = index_of(&state, "jonnoj");
        let count = state.people.len();
        state.select(Some(at));
        state.delete();
        assert_eq!(state.people.len(), count);
        assert!(state.status.contains("nothing to delete"));
    }

    #[test]
    fn a_new_person_is_dropped_by_delete_and_the_selection_moves() {
        let dir = scratch_dir();
        let mut state = state_in(&dir);
        let count = state.people.len();

        state.new_person("yhlgrym", Some("gate"));
        assert_eq!(state.selected, Some(count));
        assert_eq!(state.people[count].key, "new-npc");
        state.new_person("yhlgrym", Some("gate"));
        assert_eq!(state.people[count + 1].key, "new-npc-2");

        state.select(Some(count));
        state.delete();
        assert_eq!(state.people.len(), count + 1);
        assert_eq!(state.selected, Some(count));
        assert_eq!(state.people[count].key, "new-npc-2");

        state.delete();
        assert_eq!(state.people.len(), count);
        assert_eq!(state.selected, Some(count - 1));
    }

    #[test]
    fn a_duplicate_gets_a_new_key_and_saves_without_a_prior_check() {
        let dir = scratch_dir();
        let mut state = state_in(&dir);
        let at = index_of(&state, "jonnoj");
        state.select(Some(at));
        state.duplicate();

        let copy = state.selected.unwrap();
        assert_eq!(state.people[copy].key, "jonnoj-copy");
        assert!(!state.from_file[copy]);
        assert!(state.edited[copy]);

        state.save();
        assert!(
            person_path(&dir, "jonnoj-copy").exists(),
            "{}",
            state.status
        );
        assert!(!state.status.contains("shadowed"));
    }

    #[test]
    fn a_broken_people_file_does_not_stop_the_editor_opening() {
        let dir = scratch_dir();
        fs::create_dir_all(logic::people_dir(&dir)).unwrap();
        fs::write(person_path(&dir, "broken"), "this is not ron").unwrap();
        let plain = people_from(TEST_MAIN, None, &[]).unwrap().len();

        let state = state_in(&dir);
        assert_eq!(state.broken.len(), 1);
        assert_eq!(state.broken[0].0, "broken");
        assert_eq!(state.people.len(), plain);
        assert!(state.status.contains("do not load"));
    }

    #[test]
    fn new_and_duplicate_skip_a_set_aside_file_and_save_refuses_its_key() {
        let dir = scratch_dir();
        fs::create_dir_all(logic::people_dir(&dir)).unwrap();
        let new_path = person_path(&dir, "new-npc");
        let copy_path = person_path(&dir, "jonnoj-copy");
        fs::write(&new_path, "not ron").unwrap();
        fs::write(&copy_path, "not ron either").unwrap();
        let mut state = state_in(&dir);
        assert_eq!(state.broken.len(), 2);

        state.new_person("yhlgrym", Some("gate"));
        assert_eq!(state.people[state.selected.unwrap()].key, "new-npc-2");

        let at = index_of(&state, "jonnoj");
        state.select(Some(at));
        state.duplicate();
        assert_eq!(state.people[state.selected.unwrap()].key, "jonnoj-copy-2");

        // Typing a set-aside stem into the key is refused and touches nothing.
        let chosen = state.selected.unwrap();
        state.people[chosen].key = "jonnoj-copy".to_string();
        state.dirty = true;
        state.save();
        assert!(state.has_error);
        assert!(state.problems.iter().any(|p| p.contains("jonnoj-copy.ron")));
        assert!(state.status.contains("Not saved"));
        assert_eq!(fs::read_to_string(&copy_path).unwrap(), "not ron either");
        assert_eq!(fs::read_to_string(&new_path).unwrap(), "not ron");
    }

    #[test]
    fn a_broken_main_file_is_an_error() {
        let dir = scratch_dir();
        assert!(EditorState::from_parts("nonsense".to_string(), None, dir.to_path_buf()).is_err());
    }

    #[test]
    fn a_failed_reread_of_the_people_folder_is_reported() {
        let dir = scratch_dir();
        let mut state = state_in(&dir);
        // A file where the folder should be makes the folder unreadable.
        fs::write(logic::people_dir(&dir), "not a folder").unwrap();
        let error = state.reload_disk().unwrap_err();
        assert!(error.contains("Could not re-read"));
    }

    #[test]
    fn world_mode_saves_into_the_world_folder_and_the_other_modes_see_it() {
        use world_mode::WorldAction;
        let dir = logic::data_copy();
        let world_dir = dir.join("world");
        let (mut state, mut context) = EditorState::load(&world_dir).unwrap();
        assert_eq!(state.world.dir.as_deref(), Some(world_dir.as_path()));
        state.set_mode(Mode::World);
        state.run_world_action(WorldAction::New, &mut context);
        let at = state.world.place.expect("the new place is selected");
        state.run_world_action(WorldAction::NewRoadFrom(at), &mut context);
        state.refresh_world_problems();
        assert!(
            state.world.problems.errors.is_empty(),
            "{:?}",
            state.world.problems
        );

        state.run_world_action(WorldAction::Save, &mut context);

        assert!(state.status.starts_with("Saved"), "{}", state.status);
        assert!(!state.world.doc.is_dirty());
        assert!(context.places.iter().any(|(key, ..)| key == "place"));
        assert!(state.main_text.contains("\"place\""));
        // The people checks load against the saved world from now on.
        assert!(load_world_with(
            &state.main_text,
            state.factions_text.as_deref(),
            &state.disk
        )
        .unwrap()
        .find_place("place")
        .is_some());
    }

    #[test]
    fn world_mode_does_not_write_a_single_world_file() {
        use world_mode::WorldAction;
        let dir = scratch_dir();
        let mut state = state_in(&dir);
        let mut context = EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf())
            .unwrap()
            .1;
        assert!(state.world.dir.is_none());
        state.run_world_action(WorldAction::New, &mut context);
        state.run_world_action(WorldAction::Save, &mut context);
        assert!(state.status.contains("world folder"), "{}", state.status);
        assert!(state.world.doc.is_dirty());
    }

    #[test]
    fn a_refused_world_delete_says_what_names_the_row() {
        use world_mode::WorldAction;
        let dir = scratch_dir();
        let mut state = state_in(&dir);
        let mut context = EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf())
            .unwrap()
            .1;
        state.run_world_action(WorldAction::SelectPlace(0), &mut context);
        state.run_world_action(WorldAction::Delete, &mut context);
        assert!(
            state.status.contains("cannot be deleted"),
            "{}",
            state.status
        );
        assert!(!state.world.doc.is_dirty());
    }

    #[test]
    fn factions_mode_loads_factions_ron_beside_the_data_file() {
        // The real data folder, whose people files hold the factions' heads.
        let dir = logic::data_copy();
        let mut file = parse_factions_file(include_str!("../../../../data/factions.ron")).unwrap();
        file.factions.push(varif_core::FactionEntry {
            key: "zzz-extra".to_string(),
            name: "Extra".to_string(),
            ..Default::default()
        });
        fs::write(dir.join("first_leg.ron"), TEST_MAIN).unwrap();
        fs::write(dir.join("factions.ron"), factions_file_text(&file)).unwrap();
        let (state, context) = EditorState::load(&dir.join("first_leg.ron")).unwrap();
        assert_eq!(state.mode, Mode::People);
        assert_eq!(state.faction_doc.file, file);
        assert!(!state.faction_doc.is_dirty());
        assert!(context.factions.iter().any(|f| f.id.key() == "zzz-extra"));
    }

    #[test]
    fn a_missing_factions_file_starts_from_the_legacy_four() {
        let dir = scratch_dir();
        let state = state_in(&dir);
        let keys: Vec<&str> = state
            .faction_doc
            .file
            .factions
            .iter()
            .map(|f| f.key.as_str())
            .collect();
        assert_eq!(keys, ["ecumenci", "bandit", "line-audsen", "player"]);
        let file = &state.faction_doc.file;
        assert_eq!(file.default_hostility, 50);
        assert_eq!(file.factions[0].hostility.get("bandit"), Some(&0));
        assert_eq!(file.factions[2].hostility.get("player"), Some(&70));
        assert!(!file.factions[3].joinable);
        assert!(!state.faction_doc.is_dirty());
    }

    #[test]
    fn open_person_switches_mode_and_selects() {
        let dir = scratch_dir();
        let mut state = state_in(&dir);
        state.mode = Mode::Factions;
        let key = state.people[1].key.clone();
        state.open_person(&key);
        assert_eq!(state.mode, Mode::People);
        assert_eq!(state.selected, Some(1));
        state.mode = Mode::Factions;
        state.open_person("nobody-here");
        assert_eq!(state.selected, Some(1));
        assert!(state.status.contains("nobody-here"));
    }

    #[test]
    fn saving_factions_refreshes_the_context() {
        let dir = scratch_dir();
        let (mut state, mut context) =
            EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf()).unwrap();
        let key = state.faction_doc.new_faction();
        let person = state.people.iter().position(|p| p.sheet.is_some()).unwrap();
        state.people[person]
            .sheet
            .as_mut()
            .unwrap()
            .secondary
            .push(FactionId::new(key.clone()));
        state.select(Some(person));
        state.refresh_problems();
        assert!(state.has_error, "the faction is not saved yet");

        state.save_factions(&mut context);
        assert!(dir.join("factions.ron").exists(), "{}", state.status);
        assert!(!state.faction_doc.is_dirty());
        assert!(state.factions_text.is_some());
        assert!(context.factions.iter().any(|f| f.id.key() == key));
        state.dirty = true;
        state.refresh_problems();
        assert!(!state.has_error, "{:?}", state.problems);
    }

    #[test]
    fn renaming_a_faction_with_a_saved_member_saves_both_files_together() {
        let dir = scratch_dir();
        let (mut state, mut context) =
            EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf()).unwrap();
        // A person saved to disk, with the new faction as primary.
        let key = state.faction_doc.new_faction();
        state.save_factions(&mut context);
        let place = context.places[0].clone();
        let mut person =
            logic::blank_person("moved", &place.0, place.2.first().map(|s| s.0.as_str()));
        person.sheet.as_mut().unwrap().primary = FactionId::new(key.clone());
        logic::write_person(&dir, &person).unwrap();
        state.reload_disk().unwrap();
        state.people.push(person);
        state.from_file.push(false);
        state.edited.push(false);
        state.saved_key.push("moved".to_string());

        state.selected_faction = Some(key.clone());
        state.rename_to = "renamed".to_string();
        state.rename_faction();
        let at = index_of(&state, "moved");
        assert!(state.edited[at], "{}", state.status);
        state.faction_stale = true;
        state.refresh_faction_problems();
        assert_eq!(state.faction_problems, None);

        state.save_factions(&mut context);
        assert_eq!(state.status, "Saved factions.ron and 1 renamed person.");
        let factions = fs::read_to_string(dir.join("factions.ron")).unwrap();
        let people = varif_core::read_people_dir(&dir.join("people")).unwrap();
        load_world_with(TEST_MAIN, Some(&factions), &people).unwrap();
        let loaded = logic::people_from(TEST_MAIN, Some(&factions), &people).unwrap();
        let moved = loaded.iter().find(|p| p.key == "moved").unwrap();
        assert_eq!(moved.sheet.as_ref().unwrap().primary.key(), "renamed");
        assert!(!state.edited[at]);
        assert!(state.renamed_people.is_empty());
        assert!(context.factions.iter().any(|f| f.id.key() == "renamed"));
    }

    /// Writes a person who is a primary member of `faction` and adds them
    /// to the editor's list as saved.
    fn add_saved_member(
        state: &mut EditorState,
        context: &EditorContext,
        key: &str,
        faction: &str,
    ) {
        let place = context.places[0].clone();
        let mut person = logic::blank_person(key, &place.0, place.2.first().map(|s| s.0.as_str()));
        person.sheet.as_mut().unwrap().primary = FactionId::new(faction);
        logic::write_person(&state.data_dir, &person).unwrap();
        state.reload_disk().unwrap();
        state.people.push(person);
        state.from_file.push(false);
        state.edited.push(false);
        state.saved_key.push(key.to_string());
    }

    fn assert_files_load(dir: &Path, state: &EditorState) {
        assert!(is_saved(&state.disk, "moved"), "{}", state.status);
        assert!(state.broken.is_empty(), "{:?}", state.broken);
        let factions = fs::read_to_string(dir.join("factions.ron")).unwrap();
        let people = varif_core::read_people_dir(&logic::people_dir(dir)).unwrap();
        load_world_with(TEST_MAIN, Some(&factions), &people).unwrap();
    }

    #[test]
    fn a_failed_check_writes_nothing() {
        let dir = scratch_dir();
        let (mut state, mut context) =
            EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf()).unwrap();
        // A saved member of a faction that is then renamed, so a people file
        // would be written if the check let it through.
        let key = state.faction_doc.new_faction();
        state.save_factions(&mut context);
        add_saved_member(&mut state, &context, "moved", &key);
        let before = fs::read_to_string(person_path(&dir, "moved")).unwrap();
        let factions_before = fs::read_to_string(dir.join("factions.ron")).unwrap();

        state.selected_faction = Some(key.clone());
        state.rename_to = "renamed".to_string();
        state.rename_faction();
        state.faction_doc.file.factions[0].key = "Bad Key".to_string();
        state.save_factions(&mut context);

        assert!(state.status.starts_with("Not saved"), "{}", state.status);
        assert_eq!(
            fs::read_to_string(dir.join("factions.ron")).unwrap(),
            factions_before
        );
        assert_eq!(
            fs::read_to_string(person_path(&dir, "moved")).unwrap(),
            before
        );
        let names: Vec<_> = varif_core::read_people_dir(&logic::people_dir(&dir))
            .unwrap()
            .into_iter()
            .map(|(stem, _)| stem)
            .collect();
        assert_eq!(names, ["moved"]);
    }

    #[test]
    fn a_failed_check_writes_no_files_at_all() {
        let dir = scratch_dir();
        let mut state = state_in(&dir);
        let (_, mut context) =
            EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf()).unwrap();
        state.faction_doc.file.factions[0].key = "Bad Key".to_string();
        state.save_factions(&mut context);
        assert!(!dir.join("factions.ron").exists());
        assert!(!logic::people_dir(&dir).exists());
    }

    #[test]
    fn renaming_a_faction_twice_in_one_session_keeps_the_member_saved() {
        let dir = scratch_dir();
        let (mut state, mut context) =
            EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf()).unwrap();
        let key = state.faction_doc.new_faction();
        state.save_factions(&mut context);
        add_saved_member(&mut state, &context, "moved", &key);

        state.selected_faction = Some(key);
        state.rename_to = "renamed".to_string();
        state.rename_faction();
        state.save_factions(&mut context);
        assert_eq!(state.status, "Saved factions.ron and 1 renamed person.");
        assert_files_load(&dir, &state);

        state.rename_to = "renamed-again".to_string();
        state.rename_faction();
        state.save_factions(&mut context);
        assert_eq!(state.status, "Saved factions.ron and 1 renamed person.");
        assert_files_load(&dir, &state);
        let people = varif_core::read_people_dir(&logic::people_dir(&dir)).unwrap();
        let moved = people.iter().find(|(stem, _)| stem == "moved").unwrap();
        assert!(moved.1.contains("renamed-again"), "{}", moved.1);
    }

    /// A state with a saved person who heads the faction `bandit`, with the
    /// head either saved in `factions.ron` or only in the document.
    fn state_with_head(dir: &Path, save_head: bool) -> (EditorState, EditorContext) {
        let (mut state, mut context) =
            EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf()).unwrap();
        add_saved_member(&mut state, &context, "chief", "bandit");
        state
            .faction_doc
            .set_head("bandit", Some("chief".to_string()));
        if save_head {
            state.save_factions(&mut context);
            assert!(!state.faction_doc.is_dirty(), "{}", state.status);
        }
        (state, context)
    }

    fn clear_head(state: &mut EditorState, context: &mut EditorContext, saved: bool) {
        state.faction_doc.set_head("bandit", None);
        if saved {
            state.save_factions(context);
            assert!(!state.faction_doc.is_dirty(), "{}", state.status);
        }
    }

    #[test]
    fn a_head_cannot_be_renamed_saved_or_in_the_document() {
        for save_head in [true, false] {
            let dir = scratch_dir();
            let (mut state, mut context) = state_with_head(&dir, save_head);
            let at = index_of(&state, "chief");
            state.select(Some(at));
            state.people[at].key = "chief-moved".to_string();
            state.dirty = true;
            state.save();

            assert!(
                state.status.contains("heads") && state.status.contains("choose another head"),
                "{}",
                state.status
            );
            assert!(person_path(&dir, "chief").exists());
            assert!(!person_path(&dir, "chief-moved").exists());

            clear_head(&mut state, &mut context, save_head);
            state.dirty = true;
            state.save();
            assert!(
                person_path(&dir, "chief-moved").exists(),
                "{}",
                state.status
            );
            assert!(!person_path(&dir, "chief").exists(), "{}", state.status);
            if save_head {
                let factions = fs::read_to_string(dir.join("factions.ron")).unwrap();
                let people = varif_core::read_people_dir(&logic::people_dir(&dir)).unwrap();
                load_world_with(TEST_MAIN, Some(&factions), &people).unwrap();
            }
        }
    }

    #[test]
    fn a_head_cannot_be_deleted_saved_or_in_the_document() {
        for save_head in [true, false] {
            let dir = scratch_dir();
            let (mut state, mut context) = state_with_head(&dir, save_head);
            let at = index_of(&state, "chief");
            state.select(Some(at));
            state.delete();
            assert!(
                state.status.contains("heads") && state.status.contains("choose another head"),
                "{}",
                state.status
            );
            assert!(person_path(&dir, "chief").exists());

            clear_head(&mut state, &mut context, save_head);
            let at = index_of(&state, "chief");
            state.select(Some(at));
            state.delete();
            assert!(!person_path(&dir, "chief").exists(), "{}", state.status);
        }
    }

    #[test]
    fn a_rename_is_checked_without_the_old_file() {
        let dir = scratch_dir();
        let (mut state, context) =
            EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf()).unwrap();
        add_saved_member(&mut state, &context, "chief", "bandit");
        let at = index_of(&state, "chief");
        state.select(Some(at));
        state.people[at].key = "chief-moved".to_string();
        state.dirty = true;
        state.refresh_problems();
        assert!(!state.has_error, "{:?}", state.problems);
    }
}
