//! Quests mode: the quest list on the left, and on the right a tab per
//! part of the selected quest: Overview, Stages, Graph, Dialogue and Test.
//! The logic it calls is in [`super::quest_doc`].

use super::condition::{self, outcome_editor, ConditionContext};
use super::dialogue::actions_editor;
use super::quest_doc::{self, Bench, BOX_H, BOX_W};
use super::trigger::{self, TriggerContext};
use super::widgets::faction_combo;
use super::{EditorContext, EditorState};
use bevy_egui::egui;
use std::path::Path;
use varif_core::{
    AdvanceKind, Choice, Command, Condition, FactionId, Node, Objective, QuestDef, QuestDialogue,
    QuestKind, RegionId, Start, Topic, TopicPlace, TopicRef, Transition, Trigger, BACK,
};

/// The tabs of a quest, in the order they are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QuestTab {
    #[default]
    Overview,
    Stages,
    Graph,
    Dialogue,
    Test,
}

impl QuestTab {
    const ALL: [QuestTab; 5] = [
        QuestTab::Overview,
        QuestTab::Stages,
        QuestTab::Graph,
        QuestTab::Dialogue,
        QuestTab::Test,
    ];

    fn label(self) -> &'static str {
        match self {
            QuestTab::Overview => "Overview",
            QuestTab::Stages => "Stages",
            QuestTab::Graph => "Branch graph",
            QuestTab::Dialogue => "Dialogue",
            QuestTab::Test => "Test",
        }
    }
}

/// Everything Quests mode holds.
#[derive(Default)]
pub struct QuestsMode {
    /// Every quest, with unsaved edits.
    pub quests: Vec<QuestDef>,
    /// The key each quest was saved under, or `None` for a new one.
    pub saved_key: Vec<Option<String>>,
    /// True for a quest edited since it was loaded or saved.
    pub edited: Vec<bool>,
    /// Quest files that do not parse, as (file stem, error).
    pub broken: Vec<(String, String)>,
    pub selected: Option<usize>,
    pub tab: QuestTab,
    /// The selected quest's errors and warnings.
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    /// True when the problems need working out again.
    pub dirty: bool,
    /// The stage open in the Stages tab.
    pub stage: Option<String>,
    /// The key typed for a stage rename.
    pub stage_rename: String,
    /// The person (index into the quest's dialogue) open in the Dialogue tab.
    pub person: Option<usize>,
    /// The node open in the Dialogue tab.
    pub node: Option<String>,
    /// The person key typed to add a dialogue.
    pub new_person: String,
    /// The test bench, once opened.
    pub bench: Option<Bench>,
    /// The flag typed on the bench.
    pub flag: String,
    /// The person key picked on the bench.
    pub bench_person: String,
    pub confirm_delete: bool,
}

impl QuestsMode {
    /// Reads `data/quests/`. The message, when there is one, is for the
    /// status line.
    pub fn load(data_dir: &Path) -> (QuestsMode, Option<String>) {
        let mut mode = QuestsMode::default();
        let message = match quest_doc::read_quests(data_dir) {
            Ok((quests, broken)) => {
                mode.saved_key = quests.iter().map(|q| Some(q.key.clone())).collect();
                mode.edited = vec![false; quests.len()];
                mode.quests = quests;
                let message = (!broken.is_empty()).then(|| {
                    format!(
                        "{} quest file(s) do not load and are set aside; see Quests mode.",
                        broken.len()
                    )
                });
                mode.broken = broken;
                message
            }
            Err(error) => Some(format!("Could not read data/quests/: {error}")),
        };
        (mode, message)
    }

    fn select(&mut self, index: Option<usize>) {
        self.selected = index;
        self.dirty = true;
        self.confirm_delete = false;
        self.stage = None;
        self.person = None;
        self.node = None;
        self.bench = None;
    }

    fn keys(&self) -> Vec<&str> {
        self.quests
            .iter()
            .map(|q| q.key.as_str())
            .chain(self.broken.iter().map(|(stem, _)| stem.as_str()))
            .collect()
    }
}

/// What a click in the quest panel asks for, carried out after drawing.
pub enum QuestAction {
    Select(usize),
    New,
    Duplicate,
    AskDelete,
    ConfirmDelete,
    CancelDelete,
    Save,
    SaveAll,
}

impl EditorState {
    /// Works out the selected quest's problems again, if they are stale.
    pub fn refresh_quest_problems(&mut self) {
        let mode = &mut self.quests;
        if !mode.dirty {
            return;
        }
        mode.dirty = false;
        mode.errors.clear();
        mode.warnings.clear();
        let Some(index) = mode.selected else {
            return;
        };
        let (errors, warnings) = quest_doc::check(
            &self.main_text,
            self.factions_text.as_deref(),
            &self.disk,
            &mode.quests,
            index,
        );
        mode.errors = errors;
        mode.warnings = warnings;
        let key = &mode.quests[index].key;
        let taken = mode
            .quests
            .iter()
            .enumerate()
            .any(|(i, q)| i != index && q.key == *key)
            || mode.broken.iter().any(|(stem, _)| stem == key);
        if taken {
            mode.errors
                .insert(0, format!("another quest file already has the key {key}"));
        }
    }

    pub fn run_quest_action(&mut self, action: QuestAction) {
        match action {
            QuestAction::Select(index) => self.quests.select(Some(index)),
            QuestAction::New => {
                let key = quest_doc::unique("new-quest", &self.quests.keys());
                self.quests
                    .quests
                    .push(quest_doc::new_quest(&key, QuestKind::Side));
                self.quests.saved_key.push(None);
                self.quests.edited.push(true);
                let at = self.quests.quests.len() - 1;
                self.quests.select(Some(at));
                self.status = format!("Started {key}. It is not saved yet.");
            }
            QuestAction::Duplicate => {
                let Some(index) = self.quests.selected else {
                    return;
                };
                let mut quest = self.quests.quests[index].clone();
                quest.key = quest_doc::unique(&format!("{}-copy", quest.key), &self.quests.keys());
                self.status = format!("Copied to {}. It is not saved yet.", quest.key);
                self.quests.quests.push(quest);
                self.quests.saved_key.push(None);
                self.quests.edited.push(true);
                let at = self.quests.quests.len() - 1;
                self.quests.select(Some(at));
            }
            QuestAction::AskDelete => self.quests.confirm_delete = true,
            QuestAction::CancelDelete => self.quests.confirm_delete = false,
            QuestAction::ConfirmDelete => self.delete_quest(),
            QuestAction::Save => {
                if let Some(index) = self.quests.selected {
                    self.save_quest(index);
                }
            }
            QuestAction::SaveAll => {
                let edited: Vec<usize> = (0..self.quests.quests.len())
                    .filter(|&i| self.quests.edited[i])
                    .collect();
                let mut saved = 0;
                for index in edited {
                    if self.save_quest(index) {
                        saved += 1;
                    }
                }
                if saved > 1 {
                    self.status = format!("Saved {saved} quests.");
                }
            }
        }
    }

    /// Saves the quest at `index`, unless it has errors. True if written.
    fn save_quest(&mut self, index: usize) -> bool {
        if let Some(old) = self.quests.saved_key[index].clone() {
            quest_doc::rekey_self(&mut self.quests.quests[index], &old);
        }
        let before = self.quests.selected;
        self.quests.selected = Some(index);
        self.quests.dirty = true;
        self.refresh_quest_problems();
        let errors = self.quests.errors.len();
        self.quests.selected = before;
        self.quests.dirty = true;
        let quest = &self.quests.quests[index];
        if errors > 0 {
            self.status = format!(
                "Not saved: {} has {errors} error(s); see below the list.",
                quest.key
            );
            return false;
        }
        match quest_doc::write_quest(&self.data_dir, quest) {
            Ok(path) => {
                let key = quest.key.clone();
                let mut status = format!("Saved {}.", path.display());
                if let Some(old) = self.quests.saved_key[index].clone() {
                    if old != key {
                        match quest_doc::delete_quest(&self.data_dir, &old) {
                            Ok(_) => status.push_str(&format!(" Renamed from {old}.")),
                            Err(error) => status
                                .push_str(&format!(" Could not remove the old {old}.ron: {error}")),
                        }
                    }
                }
                self.quests.saved_key[index] = Some(key);
                self.quests.edited[index] = false;
                self.status = status;
                true
            }
            Err(error) => {
                self.status = format!("Could not save: {error}");
                false
            }
        }
    }

    fn delete_quest(&mut self) {
        self.quests.confirm_delete = false;
        let Some(index) = self.quests.selected else {
            return;
        };
        let key = self.quests.quests[index].key.clone();
        if let Some(saved) = &self.quests.saved_key[index] {
            if let Err(error) = quest_doc::delete_quest(&self.data_dir, saved) {
                self.status = format!("Could not delete: {error}");
                return;
            }
            self.status = format!("Deleted data/quests/{saved}.ron.");
        } else {
            self.status = format!("Dropped the unsaved quest {key}.");
        }
        let mode = &mut self.quests;
        mode.quests.remove(index);
        mode.saved_key.remove(index);
        mode.edited.remove(index);
        let next = (!mode.quests.is_empty()).then(|| index.min(mode.quests.len() - 1));
        mode.select(next);
    }
}

/// The left panel: the list, its buttons, and the selected quest's problems.
pub fn panel(ui: &mut egui::Ui, state: &EditorState, actions: &mut Vec<QuestAction>) {
    let mode = &state.quests;
    ui.heading("Quests");
    ui.horizontal_wrapped(|ui| {
        if ui.button("New").clicked() {
            actions.push(QuestAction::New);
        }
        let selected = mode.selected.is_some();
        if ui
            .add_enabled(selected, egui::Button::new("Duplicate"))
            .clicked()
        {
            actions.push(QuestAction::Duplicate);
        }
        if ui
            .add_enabled(selected, egui::Button::new("Delete"))
            .clicked()
        {
            actions.push(QuestAction::AskDelete);
        }
        if ui
            .add_enabled(
                selected && mode.errors.is_empty(),
                egui::Button::new("Save"),
            )
            .clicked()
        {
            actions.push(QuestAction::Save);
        }
        if ui
            .add_enabled(
                mode.edited.iter().any(|e| *e),
                egui::Button::new("Save all"),
            )
            .clicked()
        {
            actions.push(QuestAction::SaveAll);
        }
    });
    ui.small("* edited, not yet saved to data/quests/");
    ui.separator();

    let list_height = (ui.available_height() * 0.55).max(120.0);
    egui::ScrollArea::vertical()
        .id_salt("quest_list")
        .max_height(list_height)
        .show(ui, |ui| {
            for kind in ["Main", "Faction", "Follower", "Region", "Side"] {
                let of_kind: Vec<usize> = (0..mode.quests.len())
                    .filter(|&i| mode.quests[i].kind.name() == kind)
                    .collect();
                if of_kind.is_empty() {
                    continue;
                }
                ui.strong(kind);
                for index in of_kind {
                    let quest = &mode.quests[index];
                    let mut label = format!("{} ({})", quest.name, quest.key);
                    if quest.hidden {
                        label.push_str(" [unseen]");
                    }
                    if mode.edited[index] {
                        label.push_str(" *");
                    }
                    if ui
                        .selectable_label(mode.selected == Some(index), label)
                        .clicked()
                    {
                        actions.push(QuestAction::Select(index));
                    }
                }
            }
            if mode.quests.is_empty() {
                ui.weak("No quests yet. New starts one.");
            }
        });

    ui.separator();
    ui.heading("Problems");
    egui::ScrollArea::vertical()
        .id_salt("quest_problems")
        .show(ui, |ui| {
            for (stem, error) in &mode.broken {
                ui.colored_label(
                    egui::Color32::LIGHT_RED,
                    format!("{stem}.ron does not load: {error}"),
                );
            }
            if mode.selected.is_none() {
                return;
            }
            if mode.errors.is_empty() && mode.warnings.is_empty() {
                ui.label("None found.");
            }
            for error in &mode.errors {
                ui.colored_label(egui::Color32::LIGHT_RED, format!("Error: {error}"));
            }
            for warning in &mode.warnings {
                ui.colored_label(egui::Color32::YELLOW, format!("Warning: {warning}"));
            }
        });
}

/// What the tabs offer in their drop-downs, gathered once a frame.
struct Lists {
    people: Vec<(String, String)>,
    quests: Vec<(String, String)>,
    conditions: ConditionContext,
}

/// The right side: the tabs of the selected quest.
pub fn central(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    context: &EditorContext,
    actions: &mut Vec<QuestAction>,
) {
    let Some(index) = state.quests.selected else {
        ui.weak("Pick a quest on the left, or start one with New.");
        return;
    };
    let lists = Lists {
        people: state
            .people
            .iter()
            .map(|p| (p.key.clone(), p.name.clone()))
            .collect(),
        quests: state
            .quests
            .quests
            .iter()
            .map(|q| (q.key.clone(), q.name.clone()))
            .collect(),
        conditions: ConditionContext {
            sites: Vec::new(),
            factions: context.factions.clone(),
        },
    };
    let tctx = TriggerContext {
        people: &lists.people,
        places: &context.places,
        regions: &context.regions,
        quests: &lists.quests,
        conditions: &lists.conditions,
    };

    ui.horizontal(|ui| {
        for tab in QuestTab::ALL {
            ui.selectable_value(&mut state.quests.tab, tab, tab.label());
        }
    });
    ui.separator();

    if state.quests.confirm_delete {
        ui.group(|ui| {
            ui.label(format!(
                "Delete {}? Its file in data/quests/ goes too.",
                state.quests.quests[index].key
            ));
            ui.horizontal(|ui| {
                if ui.button("Delete").clicked() {
                    actions.push(QuestAction::ConfirmDelete);
                }
                if ui.button("Cancel").clicked() {
                    actions.push(QuestAction::CancelDelete);
                }
            });
        });
    }

    if state.quests.tab == QuestTab::Test {
        test_tab(ui, state, index, &lists);
        return;
    }

    let mode = &mut state.quests;
    let before = mode.quests[index].clone();
    let mut quest = before.clone();
    egui::ScrollArea::both()
        .id_salt(("quest_tab", index))
        .show(ui, |ui| match mode.tab {
            QuestTab::Overview => overview_tab(ui, &mut quest, &tctx),
            QuestTab::Stages => stages_tab(ui, &mut quest, mode, &tctx, &lists),
            QuestTab::Graph => graph_tab(ui, &mut quest, mode),
            QuestTab::Dialogue => dialogue_tab(ui, &mut quest, mode, &lists),
            QuestTab::Test => {}
        });
    if quest != before {
        mode.quests[index] = quest;
        mode.edited[index] = true;
        mode.dirty = true;
        // The bench holds the quests as they were; it is stale now.
        mode.bench = None;
    }
}

fn overview_tab(ui: &mut egui::Ui, quest: &mut QuestDef, tctx: &TriggerContext) {
    egui::Grid::new("overview")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Key");
            ui.add(egui::TextEdit::singleline(&mut quest.key).hint_text("file name"));
            ui.end_row();
            ui.label("Name");
            ui.text_edit_singleline(&mut quest.name);
            ui.end_row();
            ui.label("Kind");
            ui.horizontal(|ui| kind_editor(ui, &mut quest.kind, tctx));
            ui.end_row();
            ui.label("Summary");
            ui.add(
                egui::TextEdit::multiline(&mut quest.summary)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            ui.end_row();
            ui.label("First stage");
            let stages: Vec<String> = quest.stages.iter().map(|s| s.key.clone()).collect();
            stage_pick(ui, "first", &mut quest.first, &stages);
            ui.end_row();
            ui.label("Unseen");
            ui.checkbox(
                &mut quest.hidden,
                "runs without the player knowing, until a stage reveals it",
            );
            ui.end_row();
        });

    ui.separator();
    ui.strong("Start");
    let mut index = match quest.start {
        Start::Manual => 0,
        Start::On(_) => 1,
        Start::AtStart => 2,
    };
    let before = index;
    ui.horizontal(|ui| {
        ui.radio_value(&mut index, 0, "by an action (Start quest)");
        ui.radio_value(&mut index, 1, "by itself when a trigger fires");
        ui.radio_value(&mut index, 2, "running from the start of the game");
    });
    if index != before {
        quest.start = match index {
            1 => Start::On(Trigger::FlagSet(String::new())),
            2 => Start::AtStart,
            _ => Start::Manual,
        };
    }
    if let Start::On(trigger) = &mut quest.start {
        trigger::ui(ui, "start", trigger, tctx);
    }

    ui.separator();
    ui.strong("Rules of the kind");
    let rules = &mut quest.rules;
    match &quest.kind {
        QuestKind::Main => {
            ui.label("A main quest is always known and cannot be abandoned.");
        }
        QuestKind::Side => {
            ui.label("A side quest may be abandoned by the player.");
        }
        QuestKind::Follower(_) => {
            ui.checkbox(
                &mut rules.pause,
                "pause while the follower is out of the party",
            );
            ui.checkbox(&mut rules.fail, "fail if the follower dies");
        }
        QuestKind::Faction(_) => {
            ui.checkbox(&mut rules.pause, "pause while the faction is out of play");
            ui.checkbox(&mut rules.members_only, "only for members");
            ui.add_enabled(
                rules.members_only,
                egui::Checkbox::new(&mut rules.fail, "fail if the player leaves the faction"),
            );
        }
        QuestKind::Region(_) => {
            ui.checkbox(
                &mut rules.only_in_region,
                "only moves on while the party is in the region",
            );
            ui.add_enabled(
                rules.only_in_region,
                egui::Checkbox::new(&mut rules.pause, "pause its clock outside the region"),
            );
        }
    }

    ui.separator();
    ui.strong("Notes");
    ui.add(
        egui::TextEdit::multiline(&mut quest.notes)
            .desired_rows(4)
            .desired_width(f32::INFINITY)
            .hint_text("for the writers; the game never shows these"),
    );
}

fn kind_editor(ui: &mut egui::Ui, kind: &mut QuestKind, tctx: &TriggerContext) {
    const NAMES: [&str; 5] = ["Main", "Faction", "Follower", "Region", "Side"];
    let mut index = NAMES.iter().position(|n| *n == kind.name()).unwrap_or(4);
    let before = index;
    egui::ComboBox::from_id_salt("kind")
        .selected_text(NAMES[index])
        .show_ui(ui, |ui| {
            for (i, name) in NAMES.iter().enumerate() {
                ui.selectable_value(&mut index, i, *name);
            }
        });
    if index != before {
        *kind = match index {
            0 => QuestKind::Main,
            1 => QuestKind::Faction(
                tctx.conditions
                    .factions
                    .first()
                    .map_or_else(|| FactionId::new(""), |f| f.id.clone()),
            ),
            2 => QuestKind::Follower(String::new()),
            3 => QuestKind::Region(RegionId::new(
                tctx.regions.first().map_or("", |(k, _)| k.as_str()),
            )),
            _ => QuestKind::Side,
        };
    }
    match kind {
        QuestKind::Faction(faction) => {
            faction_combo(ui, "kind_faction", faction, &tctx.conditions.factions)
        }
        QuestKind::Follower(person) => key_pick(ui, "kind_person", person, tctx.people),
        QuestKind::Region(region) => {
            let mut key = region.key().to_string();
            key_pick(ui, "kind_region", &mut key, tctx.regions);
            if key != region.key() {
                *region = RegionId::new(key);
            }
        }
        QuestKind::Main | QuestKind::Side => {}
    }
}

/// A drop-down over (key, name) options.
fn key_pick(ui: &mut egui::Ui, id: &str, value: &mut String, options: &[(String, String)]) {
    let shown = options
        .iter()
        .find(|(key, _)| key == value)
        .map(|(_, name)| name.clone())
        .unwrap_or_else(|| {
            if value.is_empty() {
                "pick one".into()
            } else {
                value.clone()
            }
        });
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for (key, name) in options {
                ui.selectable_value(value, key.clone(), format!("{name} ({key})"));
            }
        });
}

fn stage_pick(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    value: &mut String,
    stages: &[String],
) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(value.as_str())
        .show_ui(ui, |ui| {
            for key in stages {
                ui.selectable_value(value, key.clone(), key);
            }
        });
}

/// A change to the list of stages, made after drawing.
enum StageOp {
    Select(String),
    Add,
    Rename(String, String),
    Delete(String),
}

fn stages_tab(
    ui: &mut egui::Ui,
    quest: &mut QuestDef,
    mode: &mut QuestsMode,
    tctx: &TriggerContext,
    lists: &Lists,
) {
    let keys: Vec<String> = quest.stages.iter().map(|s| s.key.clone()).collect();
    if mode.stage.as_ref().is_none_or(|k| !keys.contains(k)) {
        mode.stage = keys.first().cloned();
    }
    let unreachable = quest.unreachable_stages();
    let mut ops = Vec::new();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(180.0);
            if ui.button("Add stage").clicked() {
                ops.push(StageOp::Add);
            }
            for key in &keys {
                let stage = quest.stage(key).expect("listed");
                let mut label = key.clone();
                if *key == quest.first {
                    label = format!("> {label}");
                }
                if let Some(outcome) = &stage.ending {
                    label.push_str(&format!(" [{}]", outcome.name()));
                }
                if unreachable.contains(key) {
                    label.push_str(" (unreached)");
                }
                if ui
                    .selectable_label(mode.stage.as_ref() == Some(key), label)
                    .clicked()
                {
                    ops.push(StageOp::Select(key.clone()));
                }
            }
        });
        ui.separator();
        ui.vertical(|ui| {
            let Some(at) = mode
                .stage
                .as_ref()
                .and_then(|k| quest.stages.iter().position(|s| s.key == *k))
            else {
                ui.weak("Add a stage.");
                return;
            };
            let quest_key = quest.key.clone();
            let topics: Vec<(String, String)> = quest
                .dialogue
                .iter()
                .flat_map(|d| {
                    d.topics
                        .iter()
                        .map(move |t| (d.person.clone(), t.key.clone()))
                })
                .collect();
            ui.push_id(("stage", at), |ui| {
                stage_editor(
                    ui, quest, at, &keys, &topics, &quest_key, mode, tctx, lists, &mut ops,
                );
            });
        });
    });
    for op in ops {
        match op {
            StageOp::Select(key) => mode.stage = Some(key),
            StageOp::Add => {
                let key = quest_doc::add_stage(quest, "stage");
                mode.stage = Some(key);
            }
            StageOp::Rename(old, new) => match quest_doc::rename_stage(quest, &old, &new) {
                Ok(()) => mode.stage = Some(new.trim().to_string()),
                Err(message) => mode.warnings.insert(0, message),
            },
            StageOp::Delete(key) => match quest_doc::delete_stage(quest, &key) {
                Ok(_) => mode.stage = None,
                Err(message) => mode.warnings.insert(0, message),
            },
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stage_editor(
    ui: &mut egui::Ui,
    quest: &mut QuestDef,
    at: usize,
    keys: &[String],
    topics: &[(String, String)],
    quest_key: &str,
    mode: &mut QuestsMode,
    tctx: &TriggerContext,
    lists: &Lists,
    ops: &mut Vec<StageOp>,
) {
    let stage = &mut quest.stages[at];
    if mode.stage_rename.is_empty() || !keys.contains(&mode.stage_rename) {
        mode.stage_rename = stage.key.clone();
    }
    ui.horizontal(|ui| {
        ui.label("Key");
        ui.text_edit_singleline(&mut mode.stage_rename);
        if ui.button("Rename").clicked() {
            ops.push(StageOp::Rename(
                stage.key.clone(),
                mode.stage_rename.clone(),
            ));
        }
        if ui.button("Delete stage").clicked() {
            ops.push(StageOp::Delete(stage.key.clone()));
        }
    });
    ui.label("Journal line on entering");
    ui.add(
        egui::TextEdit::multiline(&mut stage.journal)
            .desired_rows(2)
            .desired_width(f32::INFINITY),
    );
    ui.horizontal(|ui| {
        ui.label("Objective");
        ui.add(
            egui::TextEdit::singleline(&mut stage.objective)
                .hint_text("what the log shows as the current goal")
                .desired_width(f32::INFINITY),
        );
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut stage.reveal, "reveals an unseen quest");
        ui.label("Ending");
        outcome_editor(ui, &mut stage.ending);
    });
    if stage.ending.is_some() && !stage.exits.is_empty() {
        ui.colored_label(
            egui::Color32::YELLOW,
            "An ending has no ways out; its exits are never tried.",
        );
    }

    ui.separator();
    ui.collapsing("On entering, run", |ui| {
        actions_editor(ui, &mut stage.on_enter, &lists.conditions.factions);
    });

    ui.collapsing(
        format!("Topics attached at this stage ({})", stage.topics.len()),
        |ui| {
            let mut remove = None;
            for (i, topic) in stage.topics.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let current = format!("{} / {}", topic.person, topic.topic);
                    egui::ComboBox::from_id_salt(("topic", i))
                        .selected_text(current)
                        .show_ui(ui, |ui| {
                            for (person, key) in topics {
                                let chosen = topic.person == *person && topic.topic == *key;
                                if ui
                                    .selectable_label(chosen, format!("{person} / {key}"))
                                    .clicked()
                                {
                                    *topic = TopicRef {
                                        person: person.clone(),
                                        topic: key.clone(),
                                    };
                                }
                            }
                        });
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                stage.topics.remove(i);
            }
            if topics.is_empty() {
                ui.weak("This quest has no topics yet; add them in the Dialogue tab.");
            } else if ui.small_button("Attach a topic").clicked() {
                let (person, topic) = topics[0].clone();
                stage.topics.push(TopicRef { person, topic });
            }
        },
    );

    ui.separator();
    ui.strong("Objectives, in any order");
    let mut remove = None;
    for (i, objective) in stage.objectives.iter_mut().enumerate() {
        ui.push_id(("objective", i), |ui| {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut objective.key)
                            .hint_text("key")
                            .desired_width(100.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut objective.text)
                            .hint_text("what the log shows"),
                    );
                    ui.checkbox(&mut objective.optional, "optional");
                    ui.checkbox(&mut objective.hidden, "hidden until done");
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
                trigger::ui(ui, "trigger", &mut objective.trigger, tctx);
                ui.horizontal_top(|ui| {
                    ui.label("and when");
                    ui.vertical(|ui| {
                        condition::ui(ui, "when", &mut objective.when, &lists.conditions)
                    });
                });
                actions_editor(ui, &mut objective.actions, &lists.conditions.factions);
            });
        });
    }
    if let Some(i) = remove {
        stage.objectives.remove(i);
    }
    if ui.button("Add objective").clicked() {
        let taken: Vec<&str> = stage.objectives.iter().map(|o| o.key.as_str()).collect();
        let key = quest_doc::unique("objective", &taken);
        stage.objectives.push(Objective {
            key,
            text: String::new(),
            trigger: Trigger::Manual,
            when: Condition::Always,
            actions: Vec::new(),
            optional: false,
            hidden: false,
        });
    }

    ui.separator();
    ui.strong("Ways out, tried in order; the first to fire wins");
    let mut remove = None;
    let mut shift = None;
    let count = stage.exits.len();
    for (i, exit) in stage.exits.iter_mut().enumerate() {
        ui.push_id(("exit", i), |ui| {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("{}. go to", i + 1));
                    stage_pick(ui, "to", &mut exit.to, keys);
                    if ui
                        .add_enabled(i > 0, egui::Button::new("Up").small())
                        .clicked()
                    {
                        shift = Some((i, -1));
                    }
                    if ui
                        .add_enabled(i + 1 < count, egui::Button::new("Down").small())
                        .clicked()
                    {
                        shift = Some((i, 1));
                    }
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
                trigger::ui(ui, "trigger", &mut exit.trigger, tctx);
                ui.horizontal_top(|ui| {
                    ui.label("and when");
                    ui.vertical(|ui| condition::ui(ui, "when", &mut exit.when, &lists.conditions));
                });
                actions_editor(ui, &mut exit.actions, &lists.conditions.factions);
            });
        });
    }
    if let Some((i, by)) = shift {
        quest_doc::move_in(&mut stage.exits, i, by);
    }
    if let Some(i) = remove {
        stage.exits.remove(i);
    }
    ui.horizontal(|ui| {
        if ui.button("Add way out").clicked() {
            let to = keys
                .iter()
                .find(|k| **k != stage.key)
                .cloned()
                .unwrap_or_else(|| stage.key.clone());
            stage.ending = None;
            stage.exits.push(Transition {
                trigger: Trigger::Manual,
                when: Condition::Always,
                actions: Vec::new(),
                to,
            });
        }
        ui.weak(format!(
            "A choice can move this quest with Signal {{ quest: \"{quest_key}\", .. }}."
        ));
    });
}

/// The branch graph: a box per stage, an arrow per way out. Drag a box to
/// move it; click one to open it in Stages.
fn graph_tab(ui: &mut egui::Ui, quest: &mut QuestDef, mode: &mut QuestsMode) {
    ui.horizontal(|ui| {
        ui.label("Drag a stage to place it. Click one to open it.");
        if ui.button("Lay out again").clicked() {
            quest.layout.clear();
        }
    });
    let at = quest_doc::graph_positions(quest);
    let width = at.values().map(|p| p.0).fold(0.0, f32::max) + BOX_W + 40.0;
    let height = at.values().map(|p| p.1).fold(0.0, f32::max) + BOX_H + 40.0;
    let (response, painter) = ui.allocate_painter(
        egui::vec2(width.max(ui.available_width()), height.max(300.0)),
        egui::Sense::hover(),
    );
    let origin = response.rect.min + egui::vec2(20.0, 20.0);
    let rect_of = |key: &str| {
        at.get(key).map(|(x, y)| {
            egui::Rect::from_min_size(origin + egui::vec2(*x, *y), egui::vec2(BOX_W, BOX_H))
        })
    };
    let text = ui.visuals().text_color();
    let font = egui::FontId::proportional(12.0);
    let small = egui::FontId::proportional(10.0);

    for stage in &quest.stages {
        let Some(from) = rect_of(&stage.key) else {
            continue;
        };
        for (i, exit) in stage.exits.iter().enumerate() {
            let Some(to) = rect_of(&exit.to) else {
                continue;
            };
            let colour = egui::Color32::from_rgb(120, 160, 220);
            let stroke = egui::Stroke::new(1.5, colour);
            if exit.to == stage.key {
                let top = from.center_top();
                painter.circle_stroke(top + egui::vec2(0.0, -8.0), 8.0, stroke);
                continue;
            }
            let start = egui::pos2(from.right(), from.center().y + i as f32 * 6.0 - 6.0);
            let end = egui::pos2(to.left(), to.center().y);
            let (start, end) = if to.left() >= from.right() {
                (start, end)
            } else {
                (from.center_bottom(), to.center_top())
            };
            painter.arrow(start, end - start, stroke);
            let middle = start + (end - start) * 0.5;
            painter.text(
                middle + egui::vec2(0.0, -6.0),
                egui::Align2::CENTER_BOTTOM,
                format!("{}. {}", i + 1, exit.trigger.name()),
                small.clone(),
                colour,
            );
        }
    }

    let mut moved = None;
    for stage in &quest.stages {
        let Some(rect) = rect_of(&stage.key) else {
            continue;
        };
        let id = ui.id().with(("stage_box", &stage.key));
        let response = ui.interact(rect, id, egui::Sense::click_and_drag());
        let fill = match &stage.ending {
            Some(varif_core::Outcome::Succeeded) => egui::Color32::from_rgb(40, 90, 50),
            Some(varif_core::Outcome::Failed) => egui::Color32::from_rgb(110, 40, 40),
            Some(_) => egui::Color32::from_rgb(90, 80, 40),
            None => ui.visuals().extreme_bg_color,
        };
        painter.rect_filled(rect, 4.0, fill);
        let border = if mode.stage.as_deref() == Some(stage.key.as_str()) {
            egui::Stroke::new(2.0, egui::Color32::WHITE)
        } else if stage.key == quest.first {
            egui::Stroke::new(2.0, egui::Color32::from_rgb(220, 200, 100))
        } else {
            egui::Stroke::new(1.0, egui::Color32::GRAY)
        };
        painter.rect_stroke(rect, 4.0, border, egui::StrokeKind::Inside);
        painter.text(
            rect.center() + egui::vec2(0.0, -7.0),
            egui::Align2::CENTER_CENTER,
            &stage.key,
            font.clone(),
            text,
        );
        let under = match (&stage.ending, stage.objectives.len()) {
            (Some(outcome), _) => outcome.name(),
            (None, 0) => String::new(),
            (None, n) => format!("{n} objective(s)"),
        };
        painter.text(
            rect.center() + egui::vec2(0.0, 9.0),
            egui::Align2::CENTER_CENTER,
            under,
            small.clone(),
            text,
        );
        if response.dragged() {
            let (x, y) = at[&stage.key];
            let delta = response.drag_delta();
            moved = Some((stage.key.clone(), (x + delta.x, y + delta.y)));
        }
        if response.clicked() {
            mode.stage = Some(stage.key.clone());
            mode.tab = QuestTab::Stages;
        }
    }
    if let Some((key, (x, y))) = moved {
        // Keep the drawn positions of the others, so one drag does not
        // let the automatic layout move them.
        for (other, (ox, oy)) in &at {
            quest
                .layout
                .entry(other.clone())
                .or_insert((*ox as i32, *oy as i32));
        }
        quest
            .layout
            .insert(key, (x.max(0.0) as i32, y.max(0.0) as i32));
    }
}

/// A change to the quest's dialogue, made after drawing.
enum DialogueOp {
    AddPerson(String),
    RemovePerson(usize),
    AddTopic(usize),
    AddNode(usize),
    RemoveNode(usize, String),
    SelectNode(Option<String>),
}

fn dialogue_tab(ui: &mut egui::Ui, quest: &mut QuestDef, mode: &mut QuestsMode, lists: &Lists) {
    ui.label(
        "What this quest adds to conversations. A topic is a choice a stage attaches to \
         a person; it leads into the quest's own nodes, and a choice going to <back> \
         returns to where the topic was chosen.",
    );
    let mut ops = Vec::new();
    ui.horizontal(|ui| {
        for (i, dialogue) in quest.dialogue.iter().enumerate() {
            let name = lists
                .people
                .iter()
                .find(|(k, _)| *k == dialogue.person)
                .map_or(dialogue.person.clone(), |(_, n)| n.clone());
            if ui.selectable_label(mode.person == Some(i), name).clicked() {
                mode.person = Some(i);
                mode.node = None;
            }
        }
        let taken: Vec<&str> = quest.dialogue.iter().map(|d| d.person.as_str()).collect();
        let free: Vec<(String, String)> = lists
            .people
            .iter()
            .filter(|(k, _)| !taken.contains(&k.as_str()))
            .cloned()
            .collect();
        key_pick(ui, "new_person", &mut mode.new_person, &free);
        if ui
            .add_enabled(!mode.new_person.is_empty(), egui::Button::new("Add person"))
            .clicked()
        {
            ops.push(DialogueOp::AddPerson(std::mem::take(&mut mode.new_person)));
        }
    });
    if mode.person.is_some_and(|i| i >= quest.dialogue.len()) {
        mode.person = None;
    }
    let Some(at) = mode.person else {
        ui.weak("Pick a person, or add one.");
        apply_dialogue_ops(ops, quest, mode);
        return;
    };
    ui.separator();
    let quest_key = quest.key.clone();
    let dialogue = &mut quest.dialogue[at];
    let nodes: Vec<String> = dialogue.nodes.iter().map(|n| n.key.clone()).collect();

    ui.horizontal(|ui| {
        ui.heading(format!("Topics for {}", dialogue.person));
        if ui.small_button("Add topic").clicked() {
            ops.push(DialogueOp::AddTopic(at));
        }
        if ui.small_button("Remove this person").clicked() {
            ops.push(DialogueOp::RemovePerson(at));
        }
    });
    let mut remove_topic = None;
    for (i, topic) in dialogue.topics.iter_mut().enumerate() {
        ui.push_id(("topic", i), |ui| {
            ui.group(|ui| {
                topic_editor(ui, topic, &nodes, &quest_key, lists);
                if ui.small_button("Remove topic").clicked() {
                    remove_topic = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove_topic {
        dialogue.topics.remove(i);
    }

    ui.separator();
    ui.horizontal(|ui| {
        ui.heading("Nodes");
        if ui.small_button("Add node").clicked() {
            ops.push(DialogueOp::AddNode(at));
        }
    });
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(160.0);
            for key in &nodes {
                if ui
                    .selectable_label(mode.node.as_ref() == Some(key), key)
                    .clicked()
                {
                    ops.push(DialogueOp::SelectNode(Some(key.clone())));
                }
            }
        });
        ui.separator();
        ui.vertical(|ui| {
            let Some(index) = mode
                .node
                .as_ref()
                .and_then(|k| dialogue.nodes.iter().position(|n| n.key == *k))
            else {
                ui.weak("Pick a node.");
                return;
            };
            let node = &mut dialogue.nodes[index];
            ui.push_id(("node", index), |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "{} (from elsewhere: {quest_key}/{})",
                        node.key, node.key
                    ));
                    if ui.small_button("Delete node").clicked() {
                        ops.push(DialogueOp::RemoveNode(at, node.key.clone()));
                    }
                });
                node_editor(ui, node, &nodes, lists);
            });
        });
    });
    apply_dialogue_ops(ops, quest, mode);
}

fn apply_dialogue_ops(ops: Vec<DialogueOp>, quest: &mut QuestDef, mode: &mut QuestsMode) {
    for op in ops {
        match op {
            DialogueOp::AddPerson(person) => {
                quest.dialogue.push(QuestDialogue {
                    person,
                    topics: Vec::new(),
                    nodes: Vec::new(),
                });
                mode.person = Some(quest.dialogue.len() - 1);
                mode.node = None;
            }
            DialogueOp::RemovePerson(at) => {
                let person = quest.dialogue.remove(at).person;
                for stage in &mut quest.stages {
                    stage.topics.retain(|t| t.person != person);
                }
                mode.person = None;
            }
            DialogueOp::AddTopic(at) => {
                let node_count = quest.dialogue[at].nodes.len();
                quest_doc::add_topic(&mut quest.dialogue[at]);
                if let Some(node) = quest.dialogue[at].nodes.get(node_count) {
                    mode.node = Some(node.key.clone());
                }
            }
            DialogueOp::AddNode(at) => {
                mode.node = Some(quest_doc::add_node(&mut quest.dialogue[at]));
            }
            DialogueOp::RemoveNode(at, key) => {
                let dialogue = &mut quest.dialogue[at];
                dialogue.nodes.retain(|n| n.key != key);
                let gone = Some(key.clone());
                for choice in dialogue
                    .topics
                    .iter_mut()
                    .map(|t| &mut t.choice)
                    .chain(dialogue.nodes.iter_mut().flat_map(|n| n.choices.iter_mut()))
                {
                    if choice.next == gone {
                        choice.next = None;
                    }
                }
                mode.node = None;
            }
            DialogueOp::SelectNode(key) => mode.node = key,
        }
    }
}

fn topic_editor(
    ui: &mut egui::Ui,
    topic: &mut Topic,
    nodes: &[String],
    quest_key: &str,
    lists: &Lists,
) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut topic.key)
                .hint_text("key")
                .desired_width(100.0),
        );
        ui.weak(format!("({quest_key}/{})", topic.key));
        ui.add(
            egui::TextEdit::singleline(&mut topic.choice.text).hint_text("what the player says"),
        );
    });
    ui.horizontal(|ui| {
        ui.label("offered");
        let mut index = match topic.at {
            TopicPlace::Hubs => 0,
            TopicPlace::Node(_) => 1,
            TopicPlace::Opening => 2,
        };
        let before = index;
        egui::ComboBox::from_id_salt("at")
            .selected_text(["at every hub", "at one node", "as the opening"][index])
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut index, 0, "at every hub");
                ui.selectable_value(&mut index, 1, "at one node");
                ui.selectable_value(&mut index, 2, "as the opening");
            });
        if index != before {
            topic.at = match index {
                1 => TopicPlace::Node(String::new()),
                2 => TopicPlace::Opening,
                _ => TopicPlace::Hubs,
            };
        }
        if let TopicPlace::Node(node) = &mut topic.at {
            ui.add(
                egui::TextEdit::singleline(node)
                    .hint_text("a node of the person's tree")
                    .desired_width(140.0),
            );
        }
        ui.checkbox(&mut topic.once, "once");
        ui.label("then go to");
        next_pick(ui, "next", &mut topic.choice.next, nodes);
    });
    ui.horizontal_top(|ui| {
        ui.label("offered when");
        ui.vertical(|ui| condition::ui(ui, "when", &mut topic.choice.when, &lists.conditions));
    });
    actions_editor(ui, &mut topic.choice.actions, &lists.conditions.factions);
}

/// A drop-down over where a choice goes: End, back to the hub, or a node of
/// this quest's dialogue.
fn next_pick(ui: &mut egui::Ui, id: &str, value: &mut Option<String>, nodes: &[String]) {
    let shown = match value.as_deref() {
        None => "End".to_string(),
        Some(BACK) => "back to the hub".to_string(),
        Some(key) => key.to_string(),
    };
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            ui.selectable_value(value, None, "End");
            ui.selectable_value(value, Some(BACK.to_string()), "back to the hub");
            for key in nodes {
                ui.selectable_value(value, Some(key.clone()), key);
            }
        });
}

fn node_editor(ui: &mut egui::Ui, node: &mut Node, nodes: &[String], lists: &Lists) {
    ui.label("NPC says");
    ui.add(
        egui::TextEdit::multiline(&mut node.line)
            .desired_rows(3)
            .desired_width(f32::INFINITY),
    );
    ui.checkbox(&mut node.hub, "hub: offers the person's topics here too");
    let mut remove = None;
    for (index, choice) in node.choices.iter_mut().enumerate() {
        ui.push_id(("choice", index), |ui| {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("{}.", index + 1));
                    ui.add(
                        egui::TextEdit::singleline(&mut choice.text)
                            .hint_text("what the player says"),
                    );
                    if ui.small_button("Remove").clicked() {
                        remove = Some(index);
                    }
                });
                ui.horizontal_top(|ui| {
                    ui.label("offered when");
                    ui.vertical(|ui| {
                        condition::ui(ui, "when", &mut choice.when, &lists.conditions)
                    });
                });
                actions_editor(ui, &mut choice.actions, &lists.conditions.factions);
                ui.horizontal(|ui| {
                    ui.label("then go to");
                    next_pick(ui, "next", &mut choice.next, nodes);
                });
            });
        });
    }
    if let Some(index) = remove {
        node.choices.remove(index);
    }
    if ui.button("Add choice").clicked() {
        node.choices.push(Choice {
            text: String::new(),
            when: Condition::Always,
            actions: Vec::new(),
            next: Some(BACK.to_string()),
        });
    }
}

/// The test bench: a sandbox of the world with every quest as edited.
fn test_tab(ui: &mut egui::Ui, state: &mut EditorState, index: usize, lists: &Lists) {
    let key = state.quests.quests[index].key.clone();
    ui.horizontal(|ui| {
        let label = if state.quests.bench.is_some() {
            "Reset the sandbox"
        } else {
            "Open a sandbox"
        };
        if ui.button(label).clicked() {
            match Bench::new(
                &state.main_text,
                state.factions_text.as_deref(),
                &state.disk,
                &state.quests.quests,
                &key,
            ) {
                Ok(bench) => state.quests.bench = Some(bench),
                Err(error) => state.status = format!("The sandbox does not load: {error}"),
            }
        }
        ui.weak("The sandbox uses the people files on disk and the quests as edited here.");
    });
    let mode = &mut state.quests;
    let Some(bench) = mode.bench.as_mut() else {
        return;
    };
    let quest = mode.quests[index].clone();
    ui.separator();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(ui.available_width() * 0.5);
            bench_controls(
                ui,
                bench,
                &quest,
                &mut mode.flag,
                &mut mode.bench_person,
                lists,
            );
        });
        ui.separator();
        ui.vertical(|ui| {
            ui.strong("Log");
            egui::ScrollArea::vertical()
                .id_salt("bench_log")
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in &bench.log {
                        ui.label(line);
                    }
                });
        });
    });
}

fn bench_controls(
    ui: &mut egui::Ui,
    bench: &mut Bench,
    quest: &QuestDef,
    flag: &mut String,
    person: &mut String,
    lists: &Lists,
) {
    let key = quest.key.clone();
    match bench.world.quest_state(&key).cloned() {
        None => {
            ui.label("Not started.");
            if ui.button("Start the quest").clicked() {
                bench.run(Command::StartQuest { quest: key.clone() });
            }
        }
        Some(qs) => {
            let seen = if qs.known { "" } else { ", unseen" };
            match &qs.outcome {
                Some(outcome) => {
                    ui.label(format!("Ended: {} at {}{seen}", outcome.name(), qs.stage))
                }
                None => ui.label(format!(
                    "At {} for {} min (quest {} min){seen}",
                    qs.stage, qs.stage_minutes, qs.quest_minutes
                )),
            };
            let path: Vec<&str> = qs.path.iter().map(|(s, _)| s.as_str()).collect();
            ui.weak(format!("Path: {}", path.join(" > ")));
            if qs.outcome.is_none() {
                if let Some(stage) = quest.stage(&qs.stage) {
                    for objective in &stage.objectives {
                        let done = qs.objectives.contains(&objective.key);
                        ui.horizontal(|ui| {
                            ui.label(if done { "[x]" } else { "[ ]" });
                            ui.label(if objective.text.is_empty() {
                                &objective.key
                            } else {
                                &objective.text
                            });
                            if !done && ui.small_button("Complete").clicked() {
                                let result = bench.world.complete_objective(&key, &objective.key);
                                bench.result(result);
                            }
                        });
                    }
                    for (i, exit) in stage.exits.iter().enumerate() {
                        if ui
                            .button(format!(
                                "Take way out {}: {} to {}",
                                i + 1,
                                exit.trigger.name(),
                                exit.to
                            ))
                            .clicked()
                        {
                            let result = bench.world.take_exit(&key, i);
                            bench.result(result);
                        }
                    }
                }
                if quest.kind == QuestKind::Side && ui.button("Abandon").clicked() {
                    bench.run(Command::AbandonQuest { quest: key.clone() });
                }
            }
            ui.horizontal(|ui| {
                ui.label("Jump to stage");
                for stage in &quest.stages {
                    if ui.small_button(&stage.key).clicked() {
                        bench.run(Command::SetQuestStage {
                            quest: key.clone(),
                            stage: stage.key.clone(),
                        });
                    }
                }
            });
        }
    }

    ui.separator();
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(flag)
                .hint_text("flag")
                .desired_width(120.0),
        );
        if ui.button("Set").clicked() {
            bench.set_flag(flag, true);
        }
        if ui.button("Clear").clicked() {
            bench.set_flag(flag, false);
        }
    });
    ui.horizontal(|ui| {
        for (label, minutes) in [
            ("+1 hour", 60),
            ("+1 day", 24 * 60),
            ("+1 week", 7 * 24 * 60),
        ] {
            if ui.button(label).clicked() {
                let moved = bench.world.advance(minutes, AdvanceKind::Pass);
                bench.log.push(format!("{label}."));
                bench.result(Ok(moved.events));
            }
        }
    });
    ui.horizontal(|ui| {
        key_pick(ui, "bench_person", person, &lists.people);
        let id = bench.world.person_by_key(person);
        ui.add_enabled_ui(id.is_some(), |ui| {
            if ui.button("Talk").clicked() {
                bench.talk_to(person);
            }
            if let Some(id) = id {
                if ui.button("Kill").clicked() {
                    bench.run(Command::Kill {
                        person: id,
                        by: bench.world.player_id(),
                    });
                }
                if ui.button("Attack").clicked() {
                    bench.run(Command::Attack {
                        person: id,
                        by: bench.world.player_id(),
                    });
                }
            }
        });
    });
    if let Some(id) = bench.world.conversation {
        ui.group(|ui| {
            if let Some(line) = bench.world.npc_line() {
                ui.label(format!("\"{line}\""));
            }
            let options = bench.world.dialogue_options(id);
            let mut said = None;
            for (i, option) in options.iter().enumerate() {
                if ui.button(format!("{}. {}", i + 1, option.text)).clicked() {
                    said = Some(i);
                }
            }
            if ui.button("Leave").clicked() {
                bench.run(Command::EndConversation);
            }
            if let Some(line) = said {
                bench.run(Command::Say { line });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::logic::{scratch_dir, TEST_MAIN};

    fn state(dir: &Path) -> (EditorState, EditorContext) {
        EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf()).unwrap()
    }

    /// Draws Quests mode once, headless, with no input.
    fn draw(
        ctx: &egui::Context,
        state: &mut EditorState,
        context: &EditorContext,
    ) -> Vec<QuestAction> {
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            panel(ui, state, &mut actions);
            central(ui, state, context, &mut actions);
        });
        output.textures_delta.clear();
        actions
    }

    /// A quest with a topic for Hest that signals the quest to its end.
    fn ask_hest(state: &mut EditorState) -> usize {
        state.run_quest_action(QuestAction::New);
        let index = state.quests.selected.unwrap();
        let quest = &mut state.quests.quests[index];
        quest.key = "ask-hest".into();
        quest.start = Start::AtStart;
        quest.dialogue.push(QuestDialogue {
            person: "hest".into(),
            topics: Vec::new(),
            nodes: Vec::new(),
        });
        let topic = quest_doc::add_topic(&mut quest.dialogue[0]);
        quest.dialogue[0].topics[0].choice.text = "About the ledger".into();
        quest.dialogue[0].nodes[0].choices[0].actions = vec![varif_core::Action::Signal {
            quest: "ask-hest".into(),
            name: "asked".into(),
        }];
        quest.stages[0].topics.push(TopicRef {
            person: "hest".into(),
            topic,
        });
        quest.stages[0].exits[0].trigger = Trigger::Signal("asked".into());
        state.quests.dirty = true;
        index
    }

    #[test]
    fn every_tab_draws_without_changing_the_quest() {
        let dir = scratch_dir();
        let (mut state, context) = state(&dir);
        state.mode = super::super::Mode::Quests;
        let index = ask_hest(&mut state);
        state.quests.edited[index] = false;
        state.quests.person = Some(0);
        state.quests.node = Some("node".into());
        let ctx = egui::Context::default();
        for tab in QuestTab::ALL {
            state.quests.tab = tab;
            let before = state.quests.quests[index].clone();
            // Twice: the first frame lays out, the second is steady.
            draw(&ctx, &mut state, &context);
            let actions = draw(&ctx, &mut state, &context);
            assert!(actions.is_empty(), "{tab:?}");
            assert_eq!(state.quests.quests[index], before, "{tab:?}");
            assert!(!state.quests.edited[index], "{tab:?}");
        }
    }

    #[test]
    fn a_new_quest_saves_and_loads_again() {
        let dir = scratch_dir();
        let (mut state, _) = state(&dir);
        let index = ask_hest(&mut state);
        state.refresh_quest_problems();
        assert!(state.quests.errors.is_empty(), "{:?}", state.quests.errors);
        state.run_quest_action(QuestAction::Save);
        assert!(!state.quests.edited[index], "{}", state.status);
        let (again, _) = super::QuestsMode::load(&dir);
        assert_eq!(again.quests, vec![state.quests.quests[index].clone()]);

        // A rename saves under the new key and removes the old file.
        state.quests.quests[index].key = "ask-hest-2".into();
        state.run_quest_action(QuestAction::Save);
        let (again, _) = super::QuestsMode::load(&dir);
        assert_eq!(again.quests.len(), 1);
        assert_eq!(again.quests[0].key, "ask-hest-2");

        state.run_quest_action(QuestAction::ConfirmDelete);
        let (again, _) = super::QuestsMode::load(&dir);
        assert!(again.quests.is_empty());
    }

    #[test]
    fn a_quest_with_errors_is_not_saved() {
        let dir = scratch_dir();
        let (mut state, _) = state(&dir);
        let index = ask_hest(&mut state);
        state.quests.quests[index].stages[0].exits[0].to = "nowhere".into();
        state.run_quest_action(QuestAction::Save);
        assert!(state.status.starts_with("Not saved"), "{}", state.status);
        assert!(state.quests.edited[index]);
    }

    #[test]
    fn the_bench_runs_a_topic_through_to_the_end() {
        let dir = scratch_dir();
        let (mut state, _) = state(&dir);
        ask_hest(&mut state);
        let mut bench = Bench::new(
            &state.main_text,
            None,
            &state.disk,
            &state.quests.quests,
            "ask-hest",
        )
        .unwrap();
        assert_eq!(bench.world.quest_state("ask-hest").unwrap().stage, "start");
        bench.talk_to("hest");
        let id = bench.world.person_by_key("hest").unwrap();
        let options = bench.world.dialogue_options(id);
        let at = options
            .iter()
            .position(|o| o.text == "About the ledger")
            .unwrap_or_else(|| panic!("no topic in {options:?}: {:?}", bench.log));
        bench.run(Command::Say { line: at });
        // The node's one choice signals the quest and goes back.
        bench.run(Command::Say { line: 0 });
        let qs = bench.world.quest_state("ask-hest").unwrap();
        assert_eq!(
            qs.outcome,
            Some(varif_core::Outcome::Succeeded),
            "{:?}",
            bench.log
        );
        assert!(bench.log.iter().any(|l| l.contains("ended")));
    }
}
