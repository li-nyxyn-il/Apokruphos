//! The trigger editor: a picker over every [`Trigger`] with the fields of
//! the one chosen, used by Quests mode for exits, objectives and starts.

use super::condition::{self, outcome_editor, ConditionContext};
use super::widgets::{faction_combo, role_combo};
use bevy_egui::egui;
use std::hash::Hash;
use varif_core::{
    Condition, Date, FactionId, FactionKind, RegionId, RoleId, Trigger, Who, DAYS_PER_WEEK,
};

/// What the trigger editor offers in its drop-downs.
pub struct TriggerContext<'a> {
    /// People, as (key, name).
    pub people: &'a [(String, String)],
    /// Places, as (key, name), each with its sites as (key, name).
    pub places: &'a [super::PlaceInfo],
    /// Regions, as (key, name).
    pub regions: &'a [(String, String)],
    /// Quests, as (key, name).
    pub quests: &'a [(String, String)],
    pub conditions: &'a ConditionContext,
}

/// Every trigger, in the picker's order, as a blank of each.
fn blanks() -> Vec<Trigger> {
    vec![
        Trigger::Signal(String::new()),
        Trigger::ReachedNode {
            person: String::new(),
            node: String::new(),
        },
        Trigger::TalkedTo(String::new()),
        Trigger::EnteredPlace(String::new()),
        Trigger::EnteredSite {
            place: String::new(),
            site: String::new(),
        },
        Trigger::EnteredRegion(RegionId::new("")),
        Trigger::AtPlace(String::new()),
        Trigger::Killed {
            who: Who::Person(String::new()),
            count: 1,
        },
        Trigger::Attacked {
            who: Who::Person(String::new()),
            count: 1,
        },
        Trigger::Recruited(String::new()),
        Trigger::Dismissed(String::new()),
        Trigger::Has {
            item: String::new(),
            count: 1,
        },
        Trigger::Acquired(String::new()),
        Trigger::HandedOver {
            item: String::new(),
            to: None,
        },
        Trigger::Date {
            date: Date {
                year: 0,
                day_of_year: 0,
            },
            hour: 0,
        },
        Trigger::StageAge { days: 1, hours: 0 },
        Trigger::QuestAge { days: 1, hours: 0 },
        Trigger::JoinedFaction(FactionId::new("")),
        Trigger::LeftFaction(FactionId::new("")),
        Trigger::FormedFaction(None),
        Trigger::GainedRole {
            faction: FactionId::new(""),
            role: RoleId::new(""),
        },
        Trigger::CrimeRecorded {
            kind: None,
            by: None,
        },
        Trigger::Pardoned(FactionId::new("")),
        Trigger::FlagSet(String::new()),
        Trigger::FlagCleared(String::new()),
        Trigger::QuestStage {
            quest: String::new(),
            stage: String::new(),
        },
        Trigger::QuestEnded {
            quest: String::new(),
            outcome: None,
        },
        Trigger::ObjectivesDone,
        Trigger::When(Condition::Always),
        Trigger::Manual,
    ]
}

/// A blank trigger of the kind at `index` of the picker, keeping whatever
/// person, place or faction the old one named when the new one takes the
/// same.
pub fn switch_variant(old: &Trigger, index: usize) -> Trigger {
    let mut new = blanks().swap_remove(index);
    let person = match old {
        Trigger::TalkedTo(p) | Trigger::Recruited(p) | Trigger::Dismissed(p) => Some(p.clone()),
        Trigger::ReachedNode { person, .. } => Some(person.clone()),
        _ => None,
    };
    let faction = match old {
        Trigger::JoinedFaction(f) | Trigger::LeftFaction(f) | Trigger::Pardoned(f) => {
            Some(f.clone())
        }
        Trigger::GainedRole { faction, .. } => Some(faction.clone()),
        _ => None,
    };
    match &mut new {
        Trigger::TalkedTo(p) | Trigger::Recruited(p) | Trigger::Dismissed(p) => {
            if let Some(person) = person {
                *p = person;
            }
        }
        Trigger::ReachedNode { person: p, .. } => {
            if let Some(person) = person {
                *p = person;
            }
        }
        Trigger::JoinedFaction(f) | Trigger::LeftFaction(f) | Trigger::Pardoned(f) => {
            if let Some(faction) = faction {
                *f = faction;
            }
        }
        Trigger::GainedRole { faction: f, .. } => {
            if let Some(faction) = faction {
                *f = faction;
            }
        }
        _ => {}
    }
    new
}

fn index_of(trigger: &Trigger) -> usize {
    let name = trigger.name();
    blanks()
        .iter()
        .position(|t| t.name() == name)
        .expect("every trigger is in the picker")
}

/// Edits `trigger`. `id_salt` keeps two editors on screen apart.
pub fn ui(
    ui: &mut egui::Ui,
    id_salt: impl Hash + std::fmt::Debug,
    trigger: &mut Trigger,
    context: &TriggerContext,
) {
    ui.push_id(id_salt, |ui| {
        let all = blanks();
        let mut chosen = index_of(trigger);
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("trigger")
                .selected_text(trigger.name())
                .show_ui(ui, |ui| {
                    for (index, blank) in all.iter().enumerate() {
                        ui.selectable_value(&mut chosen, index, blank.name());
                    }
                });
            if chosen != index_of(trigger) {
                *trigger = switch_variant(trigger, chosen);
            }
            fields(ui, trigger, context);
        });
        if let Trigger::When(condition) = trigger {
            ui.indent("when", |ui| {
                condition::ui(ui, "condition", condition, context.conditions)
            });
        }
        ui.weak(explain(trigger));
    });
}

/// One line on when the trigger fires.
pub fn explain(trigger: &Trigger) -> &'static str {
    match trigger {
        Trigger::Signal(_) => "Fires when a dialogue choice sends this signal to the quest.",
        Trigger::ReachedNode { .. } => {
            "Fires while the conversation is at the node. A quest node is written quest/node."
        }
        Trigger::TalkedTo(_) => "Fires when a conversation with the person ends.",
        Trigger::EnteredPlace(_) => "Fires when the party arrives at the place.",
        Trigger::EnteredSite { .. } => "Fires when the party comes to the site.",
        Trigger::EnteredRegion(_) => "Fires when the party arrives at a place of the region.",
        Trigger::AtPlace(_) => "Fires whenever the party is at the place.",
        Trigger::Killed { .. } => "Counts kills since the stage began (combat is a placeholder).",
        Trigger::Attacked { .. } => "Counts attacks since the stage began.",
        Trigger::Recruited(_) => "Fires when the person joins the party.",
        Trigger::Dismissed(_) => "Fires when the person is sent away.",
        Trigger::Has { .. } => "Fires whenever the player holds this many.",
        Trigger::Acquired(_) => "Fires when the player is given or granted the item.",
        Trigger::HandedOver { .. } => "Fires when the player hands the item over.",
        Trigger::Date { .. } => "Fires once the clock reaches the date and hour.",
        Trigger::StageAge { .. } => "Fires after this long at the stage, paused time not counted.",
        Trigger::QuestAge { .. } => "Fires this long after the start, paused time not counted.",
        Trigger::JoinedFaction(_) => "Fires when the player joins the faction.",
        Trigger::LeftFaction(_) => "Fires when the player leaves the faction.",
        Trigger::FormedFaction(_) => "Fires when the player forms a faction (a stub for now).",
        Trigger::GainedRole { .. } => "Fires when the player takes the role.",
        Trigger::CrimeRecorded { .. } => "Fires when a faction records a crime by the player.",
        Trigger::Pardoned(_) => "Fires when the faction pardons the player.",
        Trigger::FlagSet(_) => "Fires when the flag is set.",
        Trigger::FlagCleared(_) => "Fires when the flag is cleared.",
        Trigger::QuestStage { .. } => "Fires once the other quest has been at the stage.",
        Trigger::QuestEnded { .. } => "Fires once the other quest is over.",
        Trigger::ObjectivesDone => "Fires when every required objective of the stage is done.",
        Trigger::When(_) => "Fires whenever the condition holds, read with no NPC.",
        Trigger::Manual => "Never fires: only Set quest stage, or the test bench, takes it.",
    }
}

/// A drop-down over (key, name) options for a key. A key not offered
/// shows as it is, and a text box beside lets any key be typed.
fn key_pick(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut String,
    options: &[(String, String)],
    hint: &str,
) {
    let shown = options
        .iter()
        .find(|(key, _)| key == value)
        .map(|(_, name)| name.clone())
        .unwrap_or_else(|| {
            if value.is_empty() {
                format!("pick {hint}")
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

fn text(ui: &mut egui::Ui, value: &mut String, hint: &str) {
    ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(hint)
            .desired_width(120.0),
    );
}

fn place_options(context: &TriggerContext) -> Vec<(String, String)> {
    context
        .places
        .iter()
        .map(|(key, name, _)| (key.clone(), name.clone()))
        .collect()
}

fn region_pick(ui: &mut egui::Ui, value: &mut RegionId, context: &TriggerContext) {
    let mut key = value.key().to_string();
    key_pick(ui, "region", &mut key, context.regions, "a region");
    if key != value.key() {
        *value = RegionId::new(key);
    }
}

fn who_editor(ui: &mut egui::Ui, who: &mut Who, context: &TriggerContext) {
    const NAMES: [&str; 4] = ["a person", "a member of", "a role holder in", "anyone"];
    let mut index = match who {
        Who::Person(_) => 0,
        Who::MemberOf(_) => 1,
        Who::Role { .. } => 2,
        Who::Any => 3,
    };
    let before = index;
    egui::ComboBox::from_id_salt("who")
        .selected_text(NAMES[index])
        .show_ui(ui, |ui| {
            for (i, name) in NAMES.iter().enumerate() {
                ui.selectable_value(&mut index, i, *name);
            }
        });
    if index != before {
        let faction = context
            .conditions
            .factions
            .first()
            .map_or_else(|| FactionId::new(""), |f| f.id.clone());
        *who = match index {
            0 => Who::Person(String::new()),
            1 => Who::MemberOf(faction),
            2 => Who::Role {
                faction,
                role: RoleId::new(""),
            },
            _ => Who::Any,
        };
    }
    let factions = &context.conditions.factions;
    match who {
        Who::Person(person) => key_pick(ui, "person", person, context.people, "a person"),
        Who::MemberOf(faction) => faction_combo(ui, "faction", faction, factions),
        Who::Role { faction, role } => {
            faction_combo(ui, "faction", faction, factions);
            role_combo(ui, "role", role, faction, factions);
        }
        Who::Any => {}
    }
}

fn optional_faction(ui: &mut egui::Ui, value: &mut Option<FactionId>, context: &TriggerContext) {
    let mut any = value.is_none();
    ui.checkbox(&mut any, "any faction");
    if any {
        *value = None;
    } else {
        let faction = value.get_or_insert_with(|| {
            context
                .conditions
                .factions
                .first()
                .map_or_else(|| FactionId::new(""), |f| f.id.clone())
        });
        faction_combo(ui, "by", faction, &context.conditions.factions);
    }
}

fn fields(ui: &mut egui::Ui, trigger: &mut Trigger, context: &TriggerContext) {
    let factions = &context.conditions.factions;
    match trigger {
        Trigger::Signal(name) => text(ui, name, "signal name"),
        Trigger::ReachedNode { person, node } => {
            key_pick(ui, "person", person, context.people, "a person");
            text(ui, node, "node or quest/node");
        }
        Trigger::TalkedTo(person) | Trigger::Recruited(person) | Trigger::Dismissed(person) => {
            key_pick(ui, "person", person, context.people, "a person")
        }
        Trigger::EnteredPlace(place) | Trigger::AtPlace(place) => {
            key_pick(ui, "place", place, &place_options(context), "a place")
        }
        Trigger::EnteredSite { place, site } => {
            key_pick(ui, "place", place, &place_options(context), "a place");
            let sites = context
                .places
                .iter()
                .find(|(key, _, _)| key == place)
                .map(|(_, _, sites)| sites.clone())
                .unwrap_or_default();
            key_pick(ui, "site", site, &sites, "a site");
        }
        Trigger::EnteredRegion(region) => region_pick(ui, region, context),
        Trigger::Killed { who, count } | Trigger::Attacked { who, count } => {
            who_editor(ui, who, context);
            ui.label("count");
            ui.add(egui::DragValue::new(count).range(1..=999));
        }
        Trigger::Has { item, count } => {
            text(ui, item, "item name");
            ui.label("count");
            ui.add(egui::DragValue::new(count).range(1..=9999));
        }
        Trigger::Acquired(item) => text(ui, item, "item name"),
        Trigger::HandedOver { item, to } => {
            text(ui, item, "item name");
            let mut anyone = to.is_none();
            ui.checkbox(&mut anyone, "to anyone");
            if anyone {
                *to = None;
            } else {
                let person = to.get_or_insert_with(String::new);
                key_pick(ui, "to", person, context.people, "a person");
            }
        }
        Trigger::Date { date, hour } => {
            ui.label("year");
            ui.add(egui::DragValue::new(&mut date.year).range(0..=99_999));
            ui.label("day of year");
            ui.add(egui::DragValue::new(&mut date.day_of_year).range(0..=999));
            ui.label("hour");
            ui.add(egui::DragValue::new(hour).range(0..=23));
        }
        Trigger::StageAge { days, hours } | Trigger::QuestAge { days, hours } => {
            ui.add(egui::DragValue::new(days).range(0..=9999));
            ui.label("days");
            ui.add(egui::DragValue::new(hours).range(0..=23));
            ui.label(format!("hours (a week is {DAYS_PER_WEEK} days)"));
        }
        Trigger::JoinedFaction(faction)
        | Trigger::LeftFaction(faction)
        | Trigger::Pardoned(faction) => faction_combo(ui, "faction", faction, factions),
        Trigger::FormedFaction(kind) => {
            let mut any = kind.is_none();
            ui.checkbox(&mut any, "any kind");
            if any {
                *kind = None;
            } else {
                let value = kind.get_or_insert(FactionKind::Other);
                egui::ComboBox::from_id_salt("kind")
                    .selected_text(value.name())
                    .show_ui(ui, |ui| {
                        for option in FactionKind::ALL {
                            ui.selectable_value(value, option, option.name());
                        }
                    });
            }
        }
        Trigger::GainedRole { faction, role } => {
            faction_combo(ui, "faction", faction, factions);
            role_combo(ui, "role", role, faction, factions);
        }
        Trigger::CrimeRecorded { kind, by } => {
            let mut any = kind.is_none();
            ui.checkbox(&mut any, "any crime");
            if any {
                *kind = None;
            } else {
                text(ui, kind.get_or_insert_with(String::new), "crime kind");
            }
            optional_faction(ui, by, context);
        }
        Trigger::FlagSet(flag) | Trigger::FlagCleared(flag) => text(ui, flag, "flag"),
        Trigger::QuestStage { quest, stage } => {
            key_pick(ui, "quest", quest, context.quests, "a quest");
            text(ui, stage, "stage key");
        }
        Trigger::QuestEnded { quest, outcome } => {
            key_pick(ui, "quest", quest, context.quests, "a quest");
            ui.label("with");
            outcome_editor(ui, outcome);
        }
        Trigger::ObjectivesDone | Trigger::When(_) | Trigger::Manual => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_trigger_has_its_own_place_in_the_picker() {
        let all = blanks();
        for (index, trigger) in all.iter().enumerate() {
            assert_eq!(index_of(trigger), index, "{}", trigger.name());
        }
    }

    #[test]
    fn switching_keeps_the_person() {
        let old = Trigger::TalkedTo("hest".into());
        let at = index_of(&Trigger::Recruited(String::new()));
        assert_eq!(switch_variant(&old, at), Trigger::Recruited("hest".into()));
    }
}
