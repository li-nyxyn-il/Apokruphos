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
mod generate;
mod ground_preview;
mod inventory;
mod location;
mod logic;
mod panels;
mod quest_doc;
mod quests_mode;
mod schedule;
mod sheet;
mod sprites;
mod terrain_mode;
mod test_pane;
mod town_build;
mod town_paint;
mod trigger;
mod widgets;
mod world_doc;
mod world_map;
mod world_mode;
mod world_town;
mod world_view;

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts, EguiPrimaryContextPass};
use std::path::{Path, PathBuf};
use varif_core::{
    load_world_with, parse_factions_file, parse_world_file, read_factions_file, Faction, Hostility,
    PersonFile, World,
};

use faction_doc::FactionDoc;

pub use panels::*;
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
    /// Flying over the ground and working on it there.
    View,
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
    /// The Generate window: a batch of new people, previewed before saving.
    pub generate: generate::GenerateWindow,
    /// World mode: the regions, places and roads being edited.
    pub world: world_mode::WorldMode,
    /// The schedule scrubber, in hours from the start of the day a new game
    /// starts on. Everyone's whereabouts are shown at this hour.
    pub scrub: u64,
    /// Quests mode: the quests of `data/quests/` being edited.
    pub quests: quests_mode::QuestsMode,
    /// Terrain mode: sculpting the ground of the world folder.
    pub terrain: terrain_mode::TerrainMode,
    /// World view: where it looks and the tool in the hand. It works on
    /// Terrain mode's ground.
    pub view: world_view::WorldView,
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
            generate: generate::GenerateWindow::default(),
            world: world_mode::WorldMode::new(world_file, None),
            scrub: schedule::hour_of_day(context.start_hour),
            terrain: terrain_mode::TerrainMode::default(),
            view: world_view::WorldView::default(),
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
            .init_resource::<world_view::scene::Scene>()
            .add_systems(Startup, spawn_camera)
            .add_systems(Update, world_view::scene::draw_the_view)
            .add_systems(EguiPrimaryContextPass, editor_ui);
    }
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn(Camera2d);
}

#[cfg(test)]
mod tests;
