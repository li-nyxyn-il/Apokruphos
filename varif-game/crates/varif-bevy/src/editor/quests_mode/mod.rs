//! Quests mode: the quest list on the left, and on the right a tab per
//! part of the selected quest: Overview, Stages, Graph, Dialogue and Test.
//! The logic it calls is in [`super::quest_doc`].

use super::condition::{self, outcome_editor, ConditionContext};
use super::dialogue::actions_editor;
use super::quest_doc::{self, Bench, BOX_H, BOX_W};
use super::trigger::{self, TriggerContext};
use super::widgets::{faction_combo, key_combo, key_pick};
use super::{EditorContext, EditorState};
use bevy_egui::egui;
use std::path::Path;
use varif_core::{
    AdvanceKind, Choice, Command, Condition, FactionId, Node, Objective, QuestDef, QuestDialogue,
    QuestKind, RegionId, Start, Topic, TopicPlace, TopicRef, Transition, Trigger, BACK,
};

mod dialogue_tab;
mod graph_tab;
mod stages_tab;
mod test_tab;

use dialogue_tab::dialogue_tab;
use graph_tab::graph_tab;
use stages_tab::{stage_pick, stages_tab};
use test_tab::test_tab;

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
        QuestKind::Between(..) => {
            ui.checkbox(
                &mut rules.pause,
                "pause while either of them is out of the party",
            );
            ui.checkbox(&mut rules.fail, "fail if either of them dies");
            ui.label("Until it has succeeded, the two never sit at one fire.");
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
    const NAMES: [&str; 6] = [
        "Main",
        "Faction",
        "Follower",
        "Region",
        "Side",
        "Between two",
    ];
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
            5 => QuestKind::Between(String::new(), String::new()),
            _ => QuestKind::Side,
        };
    }
    match kind {
        QuestKind::Faction(faction) => {
            faction_combo(ui, "kind_faction", faction, &tctx.conditions.factions)
        }
        QuestKind::Follower(person) => key_pick(ui, "kind_person", person, tctx.people, "one"),
        QuestKind::Between(one, other) => {
            key_pick(ui, "kind_one", one, tctx.people, "one");
            key_pick(ui, "kind_other", other, tctx.people, "the other");
        }
        QuestKind::Region(region) => {
            let mut key = region.key().to_string();
            key_pick(ui, "kind_region", &mut key, tctx.regions, "one");
            if key != region.key() {
                *region = RegionId::new(key);
            }
        }
        QuestKind::Main | QuestKind::Side => {}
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

    /// A new quest is saved only once it has no errors, and then loads
    /// again; a rename moves its file and a delete removes it.
    #[test]
    fn a_new_quest_saves_and_loads_again() {
        let dir = scratch_dir();
        let (mut state, _) = state(&dir);
        let index = ask_hest(&mut state);

        // A quest with errors is not saved.
        let to = std::mem::replace(
            &mut state.quests.quests[index].stages[0].exits[0].to,
            "nowhere".into(),
        );
        state.run_quest_action(QuestAction::Save);
        assert!(state.status.starts_with("Not saved"), "{}", state.status);
        assert!(state.quests.edited[index]);
        assert!(super::QuestsMode::load(&dir).0.quests.is_empty());
        state.quests.quests[index].stages[0].exits[0].to = to;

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
