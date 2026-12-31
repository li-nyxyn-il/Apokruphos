//! Factions mode: the editor over `factions.ron`. A faction list and its
//! problems on the left; on the right the selected faction's key, name,
//! head, members and what it feels toward every other faction. The logic is
//! in [`FactionDoc`](super::faction_doc::FactionDoc); this is the drawing and
//! the state methods the clicks call.

use bevy_egui::egui;
use varif_core::{
    factions_file_text, legacy_factions, load_world_with, person_file_text, FactionEntry,
    FactionKind, FactionRole, FactionsFile, Hostility, RoleId, BASE_ROLE_WEIGHT,
    DEFAULT_CHILD_SHARE, DEFAULT_PARENT_SHARE, MAX_HOSTILITY, MIN_HOSTILITY,
};

use super::faction_doc::FactionDoc;
use super::logic::{is_saved, write_person};
use super::widgets::{enum_combo, key_combo};
use super::{EditorContext, EditorState, Mode};

/// The key of the faction every follower belongs to.
const PLAYER: &str = "player";

/// What a click in Factions mode asks for. Collected while drawing and
/// carried out afterwards, as the people panel does.
pub enum FactionAction {
    Select(String),
    New,
    Duplicate,
    Delete,
    Rename,
    Save,
    OpenPerson(String),
}

/// The file the editor starts from when there is no `factions.ron`: the four
/// old factions with their old hostility.
pub fn legacy_file() -> FactionsFile {
    let hostility = Hostility::legacy();
    let factions = legacy_factions();
    FactionsFile {
        default_hostility: hostility.default_index(),
        factions: factions
            .iter()
            .map(|faction| FactionEntry {
                key: faction.id.key().to_string(),
                name: faction.name.clone(),
                joinable: faction.joinable,
                head: None,
                notes: faction.notes.clone(),
                hostility: factions
                    .iter()
                    .filter(|other| hostility.is_set(&faction.id, &other.id))
                    .map(|other| {
                        (
                            other.id.key().to_string(),
                            hostility.get(&faction.id, &other.id),
                        )
                    })
                    .collect(),
                ..FactionEntry::default()
            })
            .collect(),
        role_sets: Default::default(),
        crime_kinds: Vec::new(),
    }
}

impl EditorState {
    /// Changes the mode. The factions' problems are worked out again on
    /// entering Factions, since people may have been saved meanwhile.
    pub fn set_mode(&mut self, mode: Mode) {
        if mode == Mode::Factions && self.mode != Mode::Factions {
            self.faction_stale = true;
        }
        // Leaving World mode ends any typing, so it is a step of its own.
        self.world.doc.end_typing();
        // World view sculpts Terrain mode's ground, and the other way round.
        self.terrain.end_stroke();
        self.terrain.look_again();
        self.mode = mode;
    }

    /// Switches to People mode and selects the person, for the Members list.
    pub fn open_person(&mut self, key: &str) {
        match self.people.iter().position(|file| file.key == key) {
            Some(index) => {
                self.mode = Mode::People;
                self.select(Some(index));
            }
            None => self.status = format!("There is no person {key} in the list."),
        }
    }

    fn select_faction(&mut self, key: Option<String>) {
        self.rename_to = key.clone().unwrap_or_default();
        self.selected_faction = key;
    }

    /// Works out the factions file's problems again, if they are stale.
    pub fn refresh_faction_problems(&mut self) {
        if !self.faction_stale {
            return;
        }
        self.faction_stale = false;
        let people = self.faction_check_people();
        self.faction_problems = self.faction_doc.problems(&self.main_text, &people);
    }

    /// Indexes of the saved people a faction rename changed and Save factions
    /// should write: still on disk under the key they hold.
    fn renamed_saved_people(&self) -> Vec<usize> {
        self.people
            .iter()
            .enumerate()
            .filter(|(index, file)| {
                self.renamed_people.contains(&file.key)
                    && self.saved_key[*index] == file.key
                    && is_saved(&self.disk, &file.key)
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// The people files the factions file is checked against: those on disk,
    /// with the renamed people as edited, since they are written with it.
    fn faction_check_people(&self) -> Vec<(String, String)> {
        let renamed = self.renamed_saved_people();
        self.disk
            .iter()
            .map(
                |(stem, text)| match renamed.iter().find(|&&i| self.people[i].key == *stem) {
                    Some(&i) => (stem.clone(), person_file_text(&self.people[i])),
                    None => (stem.clone(), text.clone()),
                },
            )
            .collect()
    }

    /// Writes `factions.ron`, and in the same step the people a rename
    /// changed, after checking them together. Nothing is written if the
    /// check fails. The people tabs and the checks see the result at once.
    pub fn save_factions(&mut self, context: &mut EditorContext) {
        self.faction_stale = true;
        self.refresh_faction_problems();
        if let Some(problem) = &self.faction_problems {
            self.status = format!("Not saved: {problem}");
            return;
        }
        let renamed = self.renamed_saved_people();
        let check = self.faction_check_people();
        if let Err(error) = self
            .faction_doc
            .save(&self.data_dir, &self.main_text, &check)
        {
            self.status = format!("Could not save factions.ron: {error}");
            return;
        }
        let mut written = 0;
        let mut failures = Vec::new();
        for &index in &renamed {
            match write_person(&self.data_dir, &self.people[index]) {
                Ok(_) => {
                    written += 1;
                    self.edited[index] = false;
                    let key = self.people[index].key.clone();
                    self.renamed_people.retain(|k| *k != key);
                }
                Err(error) => failures.push(format!("{}: {error}", self.people[index].key)),
            }
        }
        let mut status = match written {
            0 => "Saved factions.ron.".to_string(),
            1 => "Saved factions.ron and 1 renamed person.".to_string(),
            n => format!("Saved factions.ron and {n} renamed people."),
        };
        if !failures.is_empty() {
            status.push_str(&format!(" Could not save: {}.", failures.join("; ")));
        }
        let text = factions_file_text(&self.faction_doc.file);
        // The saved text first: the people folder is split against it, and
        // a person just written with a renamed faction does not load against
        // the old one.
        self.factions_text = Some(text.clone());
        if let Err(message) = self.reload_disk() {
            status.push(' ');
            status.push_str(&message);
        }
        match load_world_with(&self.main_text, Some(&text), &self.disk) {
            Ok(world) => {
                context.factions = world.factions;
                context.hostility = world.hostility;
            }
            Err(error) => {
                status.push_str(&format!(" The world does not load with it: {error}"));
            }
        }
        self.status = status;
        self.dirty = true;
    }

    pub fn run_faction_action(&mut self, action: FactionAction, context: &mut EditorContext) {
        match action {
            FactionAction::Select(key) => self.select_faction(Some(key)),
            FactionAction::New => {
                let key = self.faction_doc.new_faction();
                self.status = format!("Added {key}. It is not saved yet.");
                self.select_faction(Some(key));
                self.faction_stale = true;
            }
            FactionAction::Duplicate => {
                let Some(key) = self.selected_faction.clone() else {
                    return;
                };
                if let Some(copy) = self.faction_doc.duplicate(&key) {
                    self.status = format!("Copied {key} to {copy}. It is not saved yet.");
                    self.select_faction(Some(copy));
                    self.faction_stale = true;
                }
            }
            FactionAction::Delete => self.delete_faction(),
            FactionAction::Rename => self.rename_faction(),
            FactionAction::Save => self.save_factions(context),
            FactionAction::OpenPerson(key) => self.open_person(&key),
        }
    }

    fn delete_faction(&mut self) {
        let Some(key) = self.selected_faction.clone() else {
            return;
        };
        let at = self
            .faction_doc
            .file
            .factions
            .iter()
            .position(|f| f.key == key)
            .unwrap_or(0);
        match self.faction_doc.delete(&key, &self.main_text, &self.people) {
            Ok(()) => {
                let factions = &self.faction_doc.file.factions;
                let next = factions
                    .get(at.min(factions.len().saturating_sub(1)))
                    .map(|f| f.key.clone());
                self.status = format!("Removed {key}. It is not saved yet.");
                self.select_faction(next);
                self.faction_stale = true;
            }
            Err(reasons) => {
                self.status = format!("Cannot delete {key}: {}", reasons.join(" "));
            }
        }
    }

    /// The names of the factions that have `key` as their head, in the saved
    /// `factions.ron` or in the document being edited.
    pub(super) fn factions_headed_by(&self, key: &str) -> Vec<String> {
        let saved = self
            .factions_text
            .as_deref()
            .and_then(|text| varif_core::parse_factions_file(text).ok());
        let mut found = Vec::new();
        for file in saved.iter().chain(std::iter::once(&self.faction_doc.file)) {
            for entry in &file.factions {
                if entry.head.as_deref() == Some(key) && !found.contains(&entry.name) {
                    found.push(entry.name.clone());
                }
            }
        }
        found
    }

    pub(super) fn rename_faction(&mut self) {
        let Some(old) = self.selected_faction.clone() else {
            return;
        };
        let new = self.rename_to.trim().to_string();
        match self
            .faction_doc
            .rename(&old, &new, &self.main_text, &mut self.people)
        {
            Ok(changed) => {
                for (index, file) in self.people.iter().enumerate() {
                    if changed.contains(&file.key) {
                        self.edited[index] = true;
                        if !self.renamed_people.contains(&file.key) {
                            self.renamed_people.push(file.key.clone());
                        }
                    }
                }
                self.dirty = true;
                self.status = if changed.is_empty() {
                    format!("Renamed {old} to {new}. It is not saved yet.")
                } else {
                    format!(
                        "Renamed {old} to {new}. These people changed and are saved with Save factions: {}.",
                        changed.join(", ")
                    )
                };
                self.select_faction(Some(new));
                self.faction_stale = true;
            }
            Err(error) => self.status = error.to_string(),
        }
    }
}

/// The "People | Factions | World" selector. Returns the mode picked, if it
/// changed.
pub fn mode_switch(ui: &mut egui::Ui, current: Mode) -> Option<Mode> {
    let mut mode = current;
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut mode, Mode::People, "People");
        ui.selectable_value(&mut mode, Mode::Factions, "Factions");
        ui.selectable_value(&mut mode, Mode::World, "World");
        ui.selectable_value(&mut mode, Mode::View, "World view");
        ui.selectable_value(&mut mode, Mode::Quests, "Quests");
        ui.selectable_value(&mut mode, Mode::Terrain, "Terrain");
    });
    (mode != current).then_some(mode)
}

/// The left panel: the list, New, Duplicate and Delete, and the problems.
pub fn panel(ui: &mut egui::Ui, state: &EditorState, actions: &mut Vec<FactionAction>) {
    ui.heading("Factions");
    ui.horizontal_wrapped(|ui| {
        if ui.button("New").clicked() {
            actions.push(FactionAction::New);
        }
        let selected = state.selected_faction.is_some();
        if ui
            .add_enabled(selected, egui::Button::new("Duplicate"))
            .clicked()
        {
            actions.push(FactionAction::Duplicate);
        }
        if ui
            .add_enabled(selected, egui::Button::new("Delete"))
            .clicked()
        {
            actions.push(FactionAction::Delete);
        }
    });
    ui.separator();

    let list_height = (ui.available_height() * 0.6).max(120.0);
    egui::ScrollArea::vertical()
        .id_salt("faction_list")
        .max_height(list_height)
        .show(ui, |ui| {
            for faction in &state.faction_doc.file.factions {
                let chosen = state.selected_faction.as_deref() == Some(faction.key.as_str());
                let label = format!("{} ({})", faction.name, faction.key);
                if ui.selectable_label(chosen, label).clicked() {
                    actions.push(FactionAction::Select(faction.key.clone()));
                }
            }
        });

    ui.separator();
    ui.strong("Problems");
    match &state.faction_problems {
        Some(problem) => {
            ui.add(
                egui::Label::new(egui::RichText::new(problem).color(egui::Color32::LIGHT_RED))
                    .wrap(),
            );
        }
        None => {
            ui.label("None.");
        }
    }
}

/// One hostility cell: a 0 to 100 number, greyed while it is only the
/// default, with a reset button once it is set. `Some(Some(n))` is a new
/// value and `Some(None)` is a reset.
fn cell(ui: &mut egui::Ui, label: &str, value: u32, is_set: bool) -> Option<Option<u32>> {
    let mut change = None;
    ui.horizontal(|ui| {
        ui.label(label);
        let mut shown = value.clamp(MIN_HOSTILITY, MAX_HOSTILITY);
        let response = ui
            .scope(|ui| {
                if !is_set {
                    let grey = ui.visuals().weak_text_color();
                    ui.visuals_mut().override_text_color = Some(grey);
                }
                ui.add(egui::DragValue::new(&mut shown).range(MIN_HOSTILITY..=MAX_HOSTILITY))
            })
            .inner;
        if response.changed() {
            change = Some(Some(shown.clamp(MIN_HOSTILITY, MAX_HOSTILITY)));
        }
        if is_set && ui.small_button("reset").clicked() {
            change = Some(None);
        }
    });
    change
}

/// One row of the hostility grid: the other faction's key and name, this
/// faction's number toward it and its number toward this one.
type Row = (String, String, Option<u32>, Option<u32>);

/// The right panel: the selected faction.
pub fn central(ui: &mut egui::Ui, state: &mut EditorState, actions: &mut Vec<FactionAction>) {
    let EditorState {
        faction_doc,
        selected_faction,
        rename_to,
        faction_stale,
        faction_problems,
        people,
        ..
    } = state;
    let before = faction_doc.file.clone();

    let save_enabled = faction_doc.is_dirty() && faction_problems.is_none();
    ui.horizontal(|ui| {
        if ui
            .add_enabled(save_enabled, egui::Button::new("Save factions"))
            .clicked()
        {
            actions.push(FactionAction::Save);
        }
        if faction_doc.is_dirty() {
            ui.weak("Unsaved changes.");
        }
    });
    ui.horizontal(|ui| {
        ui.label("Default hostility for pairs with no number of their own");
        ui.add(
            egui::DragValue::new(&mut faction_doc.file.default_hostility)
                .range(MIN_HOSTILITY..=MAX_HOSTILITY),
        );
        faction_doc.file.default_hostility = faction_doc
            .file
            .default_hostility
            .clamp(MIN_HOSTILITY, MAX_HOSTILITY);
    });
    ui.separator();

    // The default above may have changed even when no faction is picked.
    if faction_doc.file != before {
        *faction_stale = true;
    }
    let Some(key) = selected_faction.clone() else {
        ui.label("Pick a faction from the list, or start a New one.");
        return;
    };
    let Some(at) = faction_doc.file.factions.iter().position(|f| f.key == key) else {
        ui.label("Pick a faction from the list, or start a New one.");
        return;
    };
    let is_player = key == PLAYER;
    let (primary, secondary) = faction_doc.members(&key, people);
    let default = faction_doc.file.default_hostility;
    let rows: Vec<Row> = faction_doc
        .file
        .factions
        .iter()
        .filter(|other| other.key != key)
        .map(|other| {
            (
                other.key.clone(),
                other.name.clone(),
                faction_doc.file.factions[at]
                    .hostility
                    .get(&other.key)
                    .copied(),
                other.hostility.get(&key).copied(),
            )
        })
        .collect();

    egui::ScrollArea::vertical()
        .id_salt("faction_body")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Key");
                if is_player {
                    ui.label(&key);
                    ui.weak("(fixed)");
                } else {
                    ui.text_edit_singleline(rename_to);
                    if ui.button("Rename").clicked() {
                        actions.push(FactionAction::Rename);
                    }
                }
            });

            let entry = &mut faction_doc.file.factions[at];
            ui.horizontal(|ui| {
                ui.label("Name");
                ui.text_edit_singleline(&mut entry.name);
            });
            if is_player {
                entry.joinable = false;
            }
            ui.add_enabled(
                !is_player,
                egui::Checkbox::new(&mut entry.joinable, "Joinable"),
            );
            ui.label("Notes");
            ui.add(
                egui::TextEdit::multiline(&mut entry.notes)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );

            let mut head = entry.head.clone();
            ui.horizontal(|ui| {
                ui.label("Head");
                let shown = head.clone().unwrap_or_else(|| "None".to_string());
                egui::ComboBox::from_id_salt("faction_head")
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut head, None, "None");
                        for member in primary.iter().chain(&secondary) {
                            ui.selectable_value(&mut head, Some(member.clone()), member);
                        }
                    });
            });
            if head != faction_doc.file.factions[at].head {
                faction_doc.set_head(&key, head);
            }

            ui.separator();
            ui.strong("Place in the tree");
            place_in_tree(ui, faction_doc, at, &key);

            ui.separator();
            ui.strong("Roles");
            roles(ui, faction_doc, at, &primary, &secondary);

            ui.separator();
            ui.strong("Members");
            for (title, list) in [("Primary", &primary), ("Secondary", &secondary)] {
                ui.label(title);
                if list.is_empty() {
                    ui.weak("Nobody.");
                }
                for member in list {
                    if ui.link(member).clicked() {
                        actions.push(FactionAction::OpenPerson(member.clone()));
                    }
                }
            }

            ui.separator();
            ui.strong("Hostility");
            ui.small("0 is the most hostile and 100 the least. Grey numbers are the default.");
            let name = faction_doc.file.factions[at].name.clone();
            let mut changes: Vec<(String, String, Option<u32>)> = Vec::new();
            for (other_key, other_name, toward, from) in &rows {
                ui.push_id(other_key, |ui| {
                    if let Some(change) = cell(
                        ui,
                        &format!("{name} toward {other_name}"),
                        toward.unwrap_or(default),
                        toward.is_some(),
                    ) {
                        changes.push((key.clone(), other_key.clone(), change));
                    }
                    if let Some(change) = cell(
                        ui,
                        &format!("{other_name} toward {name}"),
                        from.unwrap_or(default),
                        from.is_some(),
                    ) {
                        changes.push((other_key.clone(), key.clone(), change));
                    }
                });
                ui.add_space(4.0);
            }
            for (from, toward, change) in changes {
                match change {
                    Some(index) => faction_doc.set_hostility(&from, &toward, index),
                    None => faction_doc.reset_hostility(&from, &toward),
                }
            }
        });

    if faction_doc.file != before {
        *faction_stale = true;
    }
}

/// Kind, parent, active flag and grievance shares.
fn place_in_tree(ui: &mut egui::Ui, faction_doc: &mut FactionDoc, at: usize, key: &str) {
    // A parent may not be the faction itself or one of its own subfactions.
    let below = faction_doc.subtree(key);
    let parents: Vec<(String, String)> = faction_doc
        .file
        .factions
        .iter()
        .filter(|f| !below.contains(&f.key))
        .map(|f| (f.key.clone(), format!("{} ({})", f.name, f.kind.name())))
        .collect();
    let entry = &mut faction_doc.file.factions[at];
    ui.horizontal(|ui| {
        ui.label("Kind");
        enum_combo(
            ui,
            "faction_kind",
            &mut entry.kind,
            &FactionKind::ALL,
            FactionKind::name,
        );
    });
    ui.horizontal(|ui| {
        ui.label("Parent");
        key_combo(ui, "faction_parent", &mut entry.parent, &parents);
    });
    if let Some(expected) = entry.kind.expected_parent() {
        ui.small(format!(
            "A {} usually sits under a {}.",
            entry.kind.name(),
            expected.name()
        ));
    }
    ui.checkbox(&mut entry.active, "Active in the game at the start");
    for (label, value, default, help) in [
        (
            "Share sent up",
            &mut entry.parent_share,
            DEFAULT_PARENT_SHARE,
            "Percent of the grievance felt here that its parent feels too.",
        ),
        (
            "Share sent down",
            &mut entry.child_share,
            DEFAULT_CHILD_SHARE,
            "Percent of this faction's own grievance that each subfaction feels.",
        ),
    ] {
        ui.horizontal(|ui| {
            ui.label(label).on_hover_text(help);
            let mut set = value.is_some();
            if ui.checkbox(&mut set, "own").changed() {
                *value = set.then_some(default);
            }
            match value {
                Some(share) => {
                    ui.add(egui::DragValue::new(share).range(0..=100).suffix("%"));
                }
                None => {
                    ui.weak(format!("{default}% (default)"));
                }
            }
        });
    }
}

/// The role set, the faction's own roles, and who holds each role.
fn roles(
    ui: &mut egui::Ui,
    faction_doc: &mut FactionDoc,
    at: usize,
    primary: &[String],
    secondary: &[String],
) {
    let sets: Vec<(String, String)> = faction_doc
        .file
        .role_sets
        .keys()
        .map(|k| (k.clone(), k.clone()))
        .collect();
    let resolved = faction_doc.roles_of(at);
    let entry = &mut faction_doc.file.factions[at];
    ui.horizontal(|ui| {
        ui.label("Role set");
        key_combo(ui, "faction_role_set", &mut entry.role_set, &sets);
    });
    ui.small("Roles of the faction's own replace a set role with the same key.");

    let mut remove_role = None;
    for (index, role) in entry.roles.iter_mut().enumerate() {
        ui.push_id(("own_role", index), |ui| {
            role_editor(ui, role);
            if ui.small_button("Remove role").clicked() {
                remove_role = Some(index);
            }
        });
    }
    if let Some(index) = remove_role {
        entry.roles.remove(index);
    }
    if ui.button("Add a role of its own").clicked() {
        let n = entry.roles.len() + 1;
        entry.roles.push(FactionRole {
            key: RoleId::new(format!("role-{n}")),
            name: format!("Role {n}"),
            unique: false,
            weight: BASE_ROLE_WEIGHT,
            head: false,
            default: false,
            notes: String::new(),
        });
    }

    ui.add_space(4.0);
    ui.label("Holders");
    ui.small(
        "The head role's holder is the Head above. Members not named here hold the default role.",
    );
    let members: Vec<&String> = primary.iter().chain(secondary).collect();
    for role in resolved.iter().filter(|r| !r.head) {
        ui.push_id(("holders", &role.key.0), |ui| {
            ui.horizontal_wrapped(|ui| {
                let mut tags = Vec::new();
                if role.unique {
                    tags.push("unique".to_string());
                }
                if role.default {
                    tags.push("default".to_string());
                }
                tags.push(format!("weight {}", role.weight));
                ui.strong(&role.name);
                ui.weak(format!("({})", tags.join(", ")));
            });
            let held = entry.holders.entry(role.key.0.clone()).or_default();
            let mut drop = None;
            for (index, person) in held.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(person);
                    if ui.small_button("x").clicked() {
                        drop = Some(index);
                    }
                });
            }
            if let Some(index) = drop {
                held.remove(index);
            }
            let full = role.unique && !held.is_empty();
            if !full {
                let mut pick: Option<String> = None;
                egui::ComboBox::from_id_salt("add_holder")
                    .selected_text("Add holder")
                    .show_ui(ui, |ui| {
                        for member in &members {
                            if !held.contains(member) {
                                ui.selectable_value(
                                    &mut pick,
                                    Some((*member).clone()),
                                    member.as_str(),
                                );
                            }
                        }
                    });
                if let Some(person) = pick {
                    held.push(person);
                }
            }
            if held.is_empty() {
                entry.holders.remove(&role.key.0);
            }
        });
    }
}

/// The fields of one role.
fn role_editor(ui: &mut egui::Ui, role: &mut FactionRole) {
    ui.horizontal(|ui| {
        ui.label("Key");
        ui.add(egui::TextEdit::singleline(&mut role.key.0).desired_width(100.0));
        ui.label("Name");
        ui.add(egui::TextEdit::singleline(&mut role.name).desired_width(140.0));
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut role.unique, "Unique");
        ui.checkbox(&mut role.head, "Head");
        ui.checkbox(&mut role.default, "Default");
        ui.label("Weight").on_hover_text("Percent of a crime's weight when the victim holds this role. 100 is an ordinary member.");
        ui.add(egui::DragValue::new(&mut role.weight).range(0..=1000).suffix("%"));
    });
}
