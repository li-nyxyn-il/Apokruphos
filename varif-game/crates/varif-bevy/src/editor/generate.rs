//! The People tab's Generate window: a batch of new NPCs for one place,
//! made by the same generator as `varif gen-npcs`, shown before anything is
//! written. Save adds the ticked ones to `data/people/`.

use super::{logic, EditorContext, EditorState};
use bevy_egui::egui;
use varif_core::load_world_with;
use varif_gen::npc::{
    generate, npc_file_text, parse_npc_data, report_text, write_batch, Batch, Params, Registry,
    DEFAULT_SEED, MAX_COUNT, NPC_DATA_FILE,
};

/// What the window holds between frames.
#[derive(Clone, Debug)]
pub struct GenerateWindow {
    pub open: bool,
    /// The key of the place the batch will live at.
    pub place: String,
    pub count: u32,
    pub seed: u64,
    /// The batch as last previewed, with whether each NPC is ticked. Changing
    /// the place, count or seed drops it.
    pub preview: Option<(Batch, Vec<bool>)>,
    /// Why there is no preview, or why it was not saved.
    pub problem: Option<String>,
}

impl Default for GenerateWindow {
    fn default() -> GenerateWindow {
        GenerateWindow {
            open: false,
            place: String::new(),
            count: 10,
            seed: DEFAULT_SEED,
            preview: None,
            problem: None,
        }
    }
}

/// What a click in the window asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenerateAction {
    Preview,
    Save,
}

/// Draws the window when it is open.
pub fn window(
    ctx: &egui::Context,
    state: &mut GenerateWindow,
    context: &EditorContext,
) -> Option<GenerateAction> {
    let mut action = None;
    let mut open = state.open;
    egui::Window::new("Generate people")
        .open(&mut open)
        // Clear of the people list, which is 280 wide.
        .default_pos([310.0, 40.0])
        .default_width(440.0)
        .show(ctx, |ui| {
            let before = (state.place.clone(), state.count, state.seed);
            egui::Grid::new("generate_params")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("Place");
                    let shown = context
                        .places
                        .iter()
                        .find(|(key, _, _)| *key == state.place)
                        .map_or("Choose a place", |(_, name, _)| name.as_str());
                    egui::ComboBox::from_id_salt("generate_place")
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            for (key, name, _) in &context.places {
                                ui.selectable_value(&mut state.place, key.clone(), name);
                            }
                        });
                    ui.end_row();
                    ui.label("How many");
                    ui.add(egui::DragValue::new(&mut state.count).range(1..=MAX_COUNT));
                    ui.end_row();
                    ui.label("Seed");
                    ui.add(egui::DragValue::new(&mut state.seed));
                    ui.end_row();
                });
            if before != (state.place.clone(), state.count, state.seed) {
                state.preview = None;
                state.problem = None;
            }
            let ticked = state
                .preview
                .as_ref()
                .map_or(0, |(_, keep)| keep.iter().filter(|k| **k).count());
            ui.horizontal(|ui| {
                let ready = !state.place.is_empty();
                if ui
                    .add_enabled(ready, egui::Button::new("Preview"))
                    .clicked()
                {
                    action = Some(GenerateAction::Preview);
                }
                let save = egui::Button::new(format!("Save {ticked} to data/people/"));
                if ui.add_enabled(ticked > 0, save).clicked() {
                    action = Some(GenerateAction::Save);
                }
            });
            if let Some(problem) = &state.problem {
                ui.colored_label(egui::Color32::LIGHT_RED, problem);
            }
            if let Some((batch, keep)) = &mut state.preview {
                ui.separator();
                ui.label(report_text(&batch.report).trim_end());
                egui::ScrollArea::vertical()
                    .id_salt("generate_preview")
                    .max_height(360.0)
                    .show(ui, |ui| {
                        for (npc, keep) in batch.npcs.iter().zip(keep) {
                            let age = npc.person.sheet.as_ref().map_or(0, |sheet| sheet.age);
                            let mut label = format!(
                                "{}, {}, {age} ({})",
                                npc.person.name, npc.person.title, npc.person.key
                            );
                            if npc.meta.name_duplicate {
                                label.push_str(" - repeats a name");
                            }
                            ui.checkbox(keep, label)
                                .on_hover_text(npc_file_text(npc, &batch.params));
                        }
                    });
            }
        });
    state.open = open;
    action
}

impl EditorState {
    /// Everyone whose name and key a new person must leave alone: the saved
    /// people, set-aside files included, the main file's cast, and everyone
    /// in the list with their unsaved edits.
    fn registry(&self) -> Result<Registry, String> {
        let mut registry = Registry::read(&logic::people_dir(&self.data_dir))?;
        let world = load_world_with(&self.main_text, self.factions_text.as_deref(), &self.disk)
            .map_err(|error| error.to_string())?;
        registry.add_world(&world);
        for file in &self.people {
            registry.add(&file.key, &file.name);
        }
        Ok(registry)
    }

    pub(super) fn run_generate_action(&mut self, action: GenerateAction) {
        let result = match action {
            GenerateAction::Preview => self.preview_batch(),
            GenerateAction::Save => self.save_batch(),
        };
        self.generate.problem = result.err();
    }

    /// Makes the batch the window asks for, and writes nothing.
    fn preview_batch(&mut self) -> Result<(), String> {
        self.generate.preview = None;
        let path = self.data_dir.join(NPC_DATA_FILE);
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
        let data = parse_npc_data(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let world = load_world_with(&self.main_text, self.factions_text.as_deref(), &self.disk)
            .map_err(|error| error.to_string())?;
        let params = Params {
            count: self.generate.count,
            seed: self.generate.seed,
            ..Params::for_place(&world, &self.generate.place, None)?
        };
        let batch =
            generate(&data, &params, &self.registry()?).map_err(|error| error.to_string())?;
        let keep = vec![true; batch.npcs.len()];
        self.generate.preview = Some((batch, keep));
        Ok(())
    }

    /// Writes the ticked people, exactly as previewed, and adds them to the
    /// list. Writes nothing if any of them would not load, or if their name
    /// or key has gone to someone else since the preview.
    fn save_batch(&mut self) -> Result<(), String> {
        let Some((batch, keep)) = &self.generate.preview else {
            return Err("Preview a batch first.".to_string());
        };
        let mut batch = batch.clone();
        let mut ticks = keep.iter();
        batch.npcs.retain(|_| ticks.next() == Some(&true));
        let registry = self.registry()?;
        for npc in &batch.npcs {
            if registry.has_key(&npc.person.key) || registry.has_name(&npc.person.name) {
                return Err(format!(
                    "Not saved: someone is already called {} ({}). Preview again.",
                    npc.person.name, npc.person.key
                ));
            }
        }
        let mut disk = self.disk.clone();
        disk.extend(
            batch
                .npcs
                .iter()
                .map(|npc| (npc.person.key.clone(), npc_file_text(npc, &batch.params))),
        );
        load_world_with(&self.main_text, self.factions_text.as_deref(), &disk)
            .map_err(|error| format!("Not saved: {error}"))?;

        let dir = logic::people_dir(&self.data_dir);
        let paths = write_batch(&batch, &dir)?;
        self.generate.preview = None;
        self.status = format!("Saved {} new people to {}.", paths.len(), dir.display());
        if let Err(message) = self.reload_disk() {
            self.status.push(' ');
            self.status.push_str(&message);
        }
        let first = self.people.len();
        for npc in batch.npcs {
            self.add_person(npc.person, false);
        }
        self.edited[first..].fill(false);
        self.select(Some(first));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::logic::{data_copy, scratch_dir, ScratchDir, TEST_MAIN};
    use super::*;
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;

    /// An editor on a scratch data folder that has the generator's data and
    /// no people files.
    fn editor() -> (EditorState, ScratchDir) {
        let dir = scratch_dir();
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        fs::create_dir_all(dir.join("gen")).unwrap();
        fs::copy(data.join(NPC_DATA_FILE), dir.join(NPC_DATA_FILE)).unwrap();
        // Line members need their Line's faction; the offices need people
        // files this folder lacks, so they stand empty.
        let factions = fs::read_to_string(data.join("factions.ron")).unwrap();
        let factions = logic::without_heads(Some(&factions));
        let (mut state, _) =
            EditorState::from_parts(TEST_MAIN.to_string(), factions, dir.to_path_buf()).unwrap();
        state.generate.place = "yhlgrym".to_string();
        state.generate.count = 4;
        (state, dir)
    }

    fn saved(dir: &Path) -> BTreeSet<String> {
        match fs::read_dir(logic::people_dir(dir)) {
            Ok(files) => files
                .map(|f| f.unwrap().file_name().into_string().unwrap())
                .collect(),
            Err(_) => BTreeSet::new(),
        }
    }

    #[test]
    fn a_preview_writes_nothing_and_a_save_writes_what_it_showed() {
        let (mut state, dir) = editor();
        let before = state.people.len();
        state.run_generate_action(GenerateAction::Preview);
        assert_eq!(state.generate.problem, None);
        assert!(saved(&dir).is_empty());
        assert_eq!(state.people.len(), before);

        let (batch, keep) = state.generate.preview.as_mut().unwrap();
        keep[1] = false;
        let keys: Vec<String> = batch.npcs.iter().map(|n| n.person.key.clone()).collect();
        state.run_generate_action(GenerateAction::Save);
        assert_eq!(state.generate.problem, None);
        let files = [0, 2, 3].map(|i| format!("{}.ron", keys[i]));
        assert_eq!(saved(&dir), files.into());
        assert_eq!(state.people.len(), before + 3);
        assert!(state.edited[before..].iter().all(|edited| !edited));
        assert!(state.people.iter().all(|p| p.key != keys[1]));
        assert!(state.generate.preview.is_none());
        state.refresh_problems();
        assert_eq!(state.problems, Vec::<String>::new());
    }

    #[test]
    fn two_batches_with_one_seed_share_nobody() {
        let (mut state, dir) = editor();
        for _ in 0..2 {
            state.run_generate_action(GenerateAction::Preview);
            state.run_generate_action(GenerateAction::Save);
            assert_eq!(state.generate.problem, None);
        }
        assert_eq!(saved(&dir).len(), 8);
        let names: BTreeSet<_> = state.people.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names.len(), state.people.len());
    }

    #[test]
    fn a_key_taken_since_the_preview_stops_the_save() {
        let (mut state, dir) = editor();
        state.run_generate_action(GenerateAction::Preview);
        let key = state.generate.preview.as_ref().unwrap().0.npcs[0]
            .person
            .key
            .clone();
        state.people[0].key = key.clone();
        state.run_generate_action(GenerateAction::Save);
        assert!(state.generate.problem.as_ref().unwrap().contains(&key));
        assert!(saved(&dir).is_empty());
    }

    #[test]
    fn a_place_with_no_region_says_why() {
        let (mut state, _dir) = editor();
        state.generate.place = "nihuloz".to_string();
        state.run_generate_action(GenerateAction::Preview);
        assert!(state.generate.preview.is_none());
        assert!(state.generate.problem.unwrap().contains("region"));
    }

    /// The real data: factions, everyone in data/people, and a new batch.
    #[test]
    fn a_batch_joins_the_real_people() {
        let dir = data_copy();
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        fs::create_dir_all(dir.join("gen")).unwrap();
        fs::copy(data.join(NPC_DATA_FILE), dir.join(NPC_DATA_FILE)).unwrap();
        let (mut state, _) = EditorState::load(&dir.join("world")).unwrap();
        let before = saved(&dir).len();
        state.generate.place = "klate".to_string();
        state.generate.count = 6;
        state.run_generate_action(GenerateAction::Preview);
        state.run_generate_action(GenerateAction::Save);
        assert_eq!(state.generate.problem, None);
        assert_eq!(saved(&dir).len(), before + 6);
        assert!(state.broken.is_empty(), "{:?}", state.broken);
    }
}
