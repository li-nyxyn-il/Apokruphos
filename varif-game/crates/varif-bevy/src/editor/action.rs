//! The action builder: an editor for one dialogue [`Action`], used by the
//! Dialogue tab for the actions of a choice.

use super::widgets::{
    enum_combo, faction_combo, item_editor, knowledge_editor, new_item, new_knowledge, role_combo,
    ItemEditorOptions,
};
use crate::reason_combo::reason_combo;
use bevy_egui::egui;
use std::hash::Hash;
use varif_core::combat::Severity;
use varif_core::{Action, Faction, FactionId, Reason, RoleId, Tone, MAX_TALE_SIZE};

const NAMES: [&str; 51] = [
    "Change attitude by",
    "Set attitude to",
    "Change faction hostility",
    "Give an item to the player",
    "Take an item from the player",
    "Grant a new item",
    "Recruit into the party",
    "Set recruitable",
    "Set a flag",
    "Clear a flag",
    "Write a journal entry",
    "Start combat",
    "Dismiss from the party",
    "Reveal to the player",
    "Give the NPC a faction role",
    "Take a faction role from the NPC",
    "Record a crime against the NPC",
    "Pardon the player's crimes",
    "Start a quest",
    "Move a quest to a stage",
    "Reveal an unseen quest",
    "Fail a quest",
    "Signal a quest",
    "Attach a topic",
    "Detach a topic",
    "Player joins a faction",
    "Player leaves a faction",
    "Pay the NPC in coins",
    "Teach the player the litany",
    "Open a trade with the player",
    "Lift a haunt from the player",
    "Take places in a caravan",
    "Wait until an hour",
    "Wound the player",
    "Repay a ransom",
    "Give yourself up to the law",
    "Start a tale of the player",
    "Do a grave act",
    "Understand an Insight",
    "Give the NPC a captive",
    "Find an Apokruphal teaching",
    "Sell the NPC a captive",
    "Buy back someone sold",
    "Find a text",
    "Do the Scholar's task of a tongue",
    "Do what companions care about",
    "Change why a companion follows",
    "A companion goes on alone",
    "A companion goes home",
    "Send a companion out",
    "Take a mark off the map",
];

/// Which variant this is, as an index into [`NAMES`].
fn variant_index(action: &Action) -> usize {
    match action {
        Action::ChangeAttitude(_) => 0,
        Action::SetAttitude(_) => 1,
        Action::ChangeHostility { .. } => 2,
        Action::GiveItem { .. } => 3,
        Action::TakeItem { .. } => 4,
        Action::GrantItem(_) => 5,
        Action::Recruit => 6,
        Action::SetRecruitable(_) => 7,
        Action::SetFlag(_) => 8,
        Action::ClearFlag(_) => 9,
        Action::WriteJournal(_) => 10,
        Action::StartCombat => 11,
        Action::Dismiss => 12,
        Action::Reveal(_) => 13,
        Action::AssignRole { .. } => 14,
        Action::RemoveRole { .. } => 15,
        Action::RecordCrime { .. } => 16,
        Action::PardonCrimes(_) => 17,
        Action::StartQuest(_) => 18,
        Action::SetQuestStage { .. } => 19,
        Action::RevealQuest(_) => 20,
        Action::FailQuest(_) => 21,
        Action::Signal { .. } => 22,
        Action::AddTopic { .. } => 23,
        Action::RemoveTopic { .. } => 24,
        Action::JoinFaction { .. } => 25,
        Action::LeaveFaction(_) => 26,
        Action::Pay { .. } => 27,
        Action::TeachLitany => 28,
        Action::ShowWares => 29,
        Action::LiftHaunt => 30,
        Action::JoinCaravan { .. } => 31,
        Action::WaitUntil { .. } => 32,
        Action::WoundPlayer(_) => 33,
        Action::RepayDebt => 34,
        Action::AnswerToLaw { .. } => 35,
        Action::StartTale { .. } => 36,
        Action::GraveAct(_) => 37,
        Action::Insight(_) => 38,
        Action::GiveUpCaptive { .. } => 39,
        Action::FindTeaching(_) => 40,
        Action::SellCaptive { .. } => 41,
        Action::BuyBack { .. } => 42,
        Action::FindText(_) => 43,
        Action::ScholarTask(_) => 44,
        Action::Show(_) => 45,
        Action::SetReason { .. } => 46,
        Action::GoOnAlone { .. } => 47,
        Action::GoHome { .. } => 48,
        Action::SendOut(_) => 49,
        Action::Unmark(_) => 50,
    }
}

/// A fresh action of variant `index`.
pub fn default_of(index: usize) -> Action {
    match index {
        0 => Action::ChangeAttitude(5),
        1 => Action::SetAttitude(50),
        2 => Action::ChangeHostility {
            from: FactionId::ECUMENCI,
            toward: FactionId::PLAYER,
            by: 5,
        },
        3 => Action::GiveItem {
            item: String::new(),
            count: 1,
        },
        4 => Action::TakeItem {
            item: String::new(),
            count: 1,
        },
        5 => Action::GrantItem(new_item()),
        6 => Action::Recruit,
        7 => Action::SetRecruitable(true),
        8 => Action::SetFlag(String::new()),
        9 => Action::ClearFlag(String::new()),
        10 => Action::WriteJournal("ASSUMPTION: journal entry to be written".to_string()),
        12 => Action::Dismiss,
        50 => Action::Unmark(String::new()),
        13 => Action::Reveal(new_knowledge()),
        14 => Action::AssignRole {
            faction: FactionId::ECUMENCI,
            role: RoleId::new(RoleId::HEAD),
        },
        15 => Action::RemoveRole {
            faction: FactionId::ECUMENCI,
            role: RoleId::new(RoleId::HEAD),
        },
        16 => Action::RecordCrime {
            kind: "assault".to_string(),
        },
        17 => Action::PardonCrimes(FactionId::ECUMENCI),
        18 => Action::StartQuest(String::new()),
        19 => Action::SetQuestStage {
            quest: String::new(),
            stage: String::new(),
        },
        20 => Action::RevealQuest(String::new()),
        21 => Action::FailQuest(String::new()),
        22 => Action::Signal {
            quest: String::new(),
            name: String::new(),
        },
        23 => Action::AddTopic {
            person: None,
            topic: String::new(),
        },
        24 => Action::RemoveTopic {
            person: None,
            topic: String::new(),
        },
        25 => Action::JoinFaction {
            faction: FactionId::ECUMENCI,
            role: None,
        },
        26 => Action::LeaveFaction(FactionId::ECUMENCI),
        27 => Action::Pay { copper: 1 },
        28 => Action::TeachLitany,
        29 => Action::ShowWares,
        30 => Action::LiftHaunt,
        31 => Action::JoinCaravan {
            to: String::new(),
            guard: false,
        },
        32 => Action::WaitUntil { hour: 6 },
        33 => Action::WoundPlayer(Severity::Light),
        34 => Action::RepayDebt,
        35 => Action::AnswerToLaw { pay: false },
        36 => Action::StartTale {
            key: String::new(),
            text: String::new(),
            at: None,
            tone: Tone::Honoured,
            size: 1,
        },
        37 => Action::GraveAct(varif_core::favor::KILL_THE_YIELDED.to_string()),
        38 => Action::Insight(String::new()),
        39 => Action::GiveUpCaptive {
            captive: String::new(),
            ransom: false,
        },
        40 => Action::FindTeaching(varif_core::Beyond::Grymsiere),
        41 => Action::SellCaptive {
            captive: String::new(),
        },
        42 => Action::BuyBack {
            person: String::new(),
        },
        43 => Action::FindText(String::new()),
        44 => Action::ScholarTask(varif_core::Tongue::Yhlgori),
        45 => Action::Show(varif_core::Act::KeptWord),
        46 => Action::SetReason {
            person: None,
            reason: varif_core::Reason::Bond,
        },
        47 => Action::GoOnAlone { person: None },
        48 => Action::GoHome { person: None },
        49 => Action::SendOut(varif_core::Task::Scout),
        _ => Action::StartCombat,
    }
}

/// Turns `old` into variant `to`, keeping the item and count between
/// Give and Take, and the text between the flag actions.
pub fn switch_variant(old: Action, to: usize) -> Action {
    if variant_index(&old) == to {
        return old;
    }
    match (old, to) {
        (Action::GiveItem { item, count }, 4) => Action::TakeItem { item, count },
        (Action::TakeItem { item, count }, 3) => Action::GiveItem { item, count },
        (Action::SetFlag(flag), 9) => Action::ClearFlag(flag),
        (Action::ClearFlag(flag), 8) => Action::SetFlag(flag),
        (Action::AddTopic { person, topic }, 24) => Action::RemoveTopic { person, topic },
        (Action::RemoveTopic { person, topic }, 23) => Action::AddTopic { person, topic },
        _ => default_of(to),
    }
}

/// Edits `action`. `id_salt` keeps two editors on screen apart.
pub fn ui(
    ui: &mut egui::Ui,
    id_salt: impl Hash + std::fmt::Debug,
    action: &mut Action,
    factions: &[Faction],
) {
    ui.push_id(id_salt, |ui| {
        let mut chosen = variant_index(action);
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("variant")
                .selected_text(NAMES[chosen])
                .show_ui(ui, |ui| {
                    for (index, name) in NAMES.iter().enumerate() {
                        ui.selectable_value(&mut chosen, index, *name);
                    }
                });
            if chosen != variant_index(action) {
                *action = switch_variant(action.clone(), chosen);
            }
            fields(ui, action, factions);
        });
        // The item editor is tall, so it gets the rows below.
        if let Action::GrantItem(item) = action {
            ui.indent("grant", |ui| {
                item_editor(ui, item, ItemEditorOptions::default())
            });
        }
    });
}

fn name_field(ui: &mut egui::Ui, text: &mut String, hint: &str) {
    ui.add(egui::TextEdit::singleline(text).hint_text(hint));
}

/// Someone by key, or whoever is being talked to when blank.
fn speaker_field(ui: &mut egui::Ui, person: &mut Option<String>) {
    let mut key = person.take().unwrap_or_default();
    name_field(ui, &mut key, "who (blank: the speaker)");
    *person = Some(key).filter(|key| !key.is_empty());
}

fn fields(ui: &mut egui::Ui, action: &mut Action, factions: &[Faction]) {
    match action {
        Action::ChangeAttitude(by) => {
            ui.add(egui::DragValue::new(by).range(-100..=100));
        }
        Action::SetAttitude(to) => {
            ui.add(egui::DragValue::new(to).range(0..=100));
        }
        Action::ChangeHostility { from, toward, by } => {
            faction_combo(ui, "from", from, factions);
            ui.label("toward");
            faction_combo(ui, "toward", toward, factions);
            ui.label("by");
            ui.add(egui::DragValue::new(by).range(-100..=100));
        }
        Action::GiveItem { item, count } | Action::TakeItem { item, count } => {
            ui.add(egui::DragValue::new(count).range(0..=u32::MAX));
            ui.label("x");
            name_field(ui, item, "item name");
        }
        Action::Pay { copper } => {
            ui.add(egui::DragValue::new(copper).range(0..=u32::MAX));
            ui.label("copper");
        }
        Action::WaitUntil { hour } => {
            ui.add(egui::DragValue::new(hour).range(0..=23));
            ui.label("o'clock");
        }
        Action::WoundPlayer(severity) => {
            egui::ComboBox::from_id_salt("severity")
                .selected_text(severity.name())
                .show_ui(ui, |ui| {
                    for each in Severity::ALL {
                        ui.selectable_value(severity, each, each.name());
                    }
                });
        }
        Action::SetRecruitable(value) => {
            ui.checkbox(value, "recruitable");
        }
        Action::SetFlag(text) | Action::ClearFlag(text) => name_field(ui, text, "flag"),
        Action::WriteJournal(text) => name_field(ui, text, "journal text"),
        Action::Reveal(knowledge) => knowledge_editor(ui, knowledge),
        Action::Unmark(key) => name_field(ui, key, "key of the mark"),
        Action::AssignRole { faction, role } | Action::RemoveRole { faction, role } => {
            faction_combo(ui, "role_faction", faction, factions);
            role_combo(ui, "role", role, faction, factions);
        }
        Action::RecordCrime { kind } => name_field(ui, kind, "crime kind, such as murder"),
        Action::PardonCrimes(faction) => {
            ui.label("in");
            faction_combo(ui, "pardon_in", faction, factions);
            ui.label("and below");
        }
        Action::StartQuest(quest) | Action::RevealQuest(quest) | Action::FailQuest(quest) => {
            name_field(ui, quest, "quest key")
        }
        Action::SetQuestStage { quest, stage } => {
            name_field(ui, quest, "quest key");
            ui.label("to");
            name_field(ui, stage, "stage key");
        }
        Action::Signal { quest, name } => {
            name_field(ui, quest, "quest key");
            name_field(ui, name, "signal name");
        }
        Action::AddTopic { person, topic } | Action::RemoveTopic { person, topic } => {
            name_field(ui, topic, "quest/topic or own topic");
            let mut someone = person.is_some();
            ui.checkbox(&mut someone, "on another person");
            match (someone, person.is_some()) {
                (true, false) => *person = Some(String::new()),
                (false, true) => *person = None,
                _ => {}
            }
            if let Some(key) = person {
                name_field(ui, key, "person key");
            }
        }
        Action::GraveAct(key) => {
            name_field(ui, key, "grave act key, from beyonds.ron");
        }
        Action::FindTeaching(beyond) => {
            enum_combo(
                ui,
                "beyond",
                beyond,
                &varif_core::Beyond::ALL,
                varif_core::Beyond::name,
            );
        }
        Action::Show(act) => {
            enum_combo(ui, "act", act, &varif_core::Act::ALL, varif_core::Act::name);
        }
        Action::SetReason { person, reason } => {
            speaker_field(ui, person);
            let mut picked = Some(reason.clone());
            reason_combo(ui, &mut picked, String::new);
            if let Some(Reason::OwnRoad { to }) = &mut picked {
                name_field(ui, to, "place key");
            }
            *reason = picked.unwrap_or(Reason::Bond);
        }
        Action::GoOnAlone { person } | Action::GoHome { person } => speaker_field(ui, person),
        Action::FindText(key) => {
            name_field(ui, key, "text key, from texts.ron");
        }
        Action::ScholarTask(tongue) => {
            enum_combo(
                ui,
                "tongue",
                tongue,
                &varif_core::Tongue::ALL,
                varif_core::Tongue::name,
            );
        }
        Action::SendOut(task) => {
            enum_combo(
                ui,
                "to",
                task,
                &varif_core::Task::ALL,
                varif_core::Task::verb,
            );
        }
        Action::Insight(key) => {
            name_field(ui, key, "Insight key, from beyonds.ron");
        }
        Action::StartTale {
            key,
            text,
            at,
            tone,
            size,
        } => {
            name_field(ui, key, "tale key");
            ui.label("You");
            name_field(ui, text, "what the player did");
            enum_combo(ui, "tone", tone, &Tone::ALL, Tone::name);
            ui.label("size");
            ui.add(egui::DragValue::new(size).range(1..=MAX_TALE_SIZE));
            let mut elsewhere = at.is_some();
            if ui.checkbox(&mut elsewhere, "at another place").changed() {
                *at = elsewhere.then(String::new);
            }
            if let Some(place) = at {
                name_field(ui, place, "place key");
            }
        }
        Action::JoinFaction { faction, role } => {
            faction_combo(ui, "join", faction, factions);
            let mut with_role = role.is_some();
            ui.checkbox(&mut with_role, "with a role");
            match (with_role, role.is_some()) {
                (true, false) => *role = Some(RoleId::new(RoleId::HEAD)),
                (false, true) => *role = None,
                _ => {}
            }
            if let Some(role) = role {
                role_combo(ui, "join_role", role, faction, factions);
            }
        }
        Action::LeaveFaction(faction) => faction_combo(ui, "leave", faction, factions),
        Action::JoinCaravan { to, guard } => {
            ui.text_edit_singleline(to);
            ui.checkbox(guard, "as guards");
        }
        Action::GiveUpCaptive { captive, ransom } => {
            ui.text_edit_singleline(captive);
            ui.checkbox(ransom, "for a ransom");
        }
        Action::SellCaptive { captive: person } | Action::BuyBack { person } => {
            ui.text_edit_singleline(person);
        }
        Action::AnswerToLaw { pay } => {
            ui.checkbox(pay, "and pay the price");
        }
        Action::GrantItem(_)
        | Action::Recruit
        | Action::Dismiss
        | Action::TeachLitany
        | Action::ShowWares
        | Action::LiftHaunt
        | Action::RepayDebt
        | Action::StartCombat => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_variant_index_round_trips_through_its_default() {
        for index in 0..NAMES.len() {
            assert_eq!(variant_index(&default_of(index)), index);
        }
    }

    /// Switching keeps what the two variants share (the item, the flag)
    /// and otherwise takes the new variant's default.
    #[test]
    fn switching_a_variant_keeps_what_it_can() {
        let bread = |give: bool| {
            let item = "Bread".to_string();
            if give {
                Action::GiveItem { item, count: 2 }
            } else {
                Action::TakeItem { item, count: 2 }
            }
        };
        let met = || "met".to_string();
        for (name, from, index, expected) in [
            ("give to take", bread(true), 4, bread(false)),
            (
                "set to clear",
                Action::SetFlag(met()),
                9,
                Action::ClearFlag(met()),
            ),
            (
                "flag to recruit",
                Action::SetFlag(met()),
                6,
                Action::Recruit,
            ),
            (
                "recruit to attitude",
                Action::Recruit,
                0,
                Action::ChangeAttitude(5),
            ),
            (
                "the same variant is left alone",
                Action::Recruit,
                6,
                Action::Recruit,
            ),
        ] {
            assert_eq!(switch_variant(from, index), expected, "{name}");
        }
    }
}
