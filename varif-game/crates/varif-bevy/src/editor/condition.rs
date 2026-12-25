//! The condition builder: a recursive editor for a dialogue
//! [`Condition`], used by the Dialogue tab for entries and choices.

use super::widgets::{enum_combo, faction_combo, knowledge_editor, new_knowledge, role_combo};
use bevy_egui::egui;
use std::hash::Hash;
use varif_core::{
    Akstada, Band, Beyond, Bucket, Compare, Condition, Faction, FactionId, RoleId, Tone, CHOSEN,
    FORSAKEN,
};
use varif_core::{Happening, Land, Setting, SkyState};

/// What the condition editor needs to know beyond the condition itself.
pub struct ConditionContext {
    /// The sites of the person's place, as (key, name).
    pub sites: Vec<(String, String)>,
    /// The loaded factions, in file order.
    pub factions: Vec<Faction>,
}

const NAMES: [&str; 45] = [
    "Always",
    "All of",
    "Any of",
    "Not",
    "Attitude",
    "Hostility index",
    "Friendliness",
    "Bucket is open",
    "Faction hostility",
    "Is a follower",
    "Is in the party",
    "Is recruitable",
    "Player carries",
    "NPC carries",
    "Flag is set",
    "Hour between",
    "Party is at site",
    "Is the head of a faction",
    "Was dismissed",
    "Player knows",
    "Holds a faction role",
    "Belongs within a faction",
    "Faction is active",
    "Player's open crimes in a faction",
    "Quest is at stage",
    "Quest is running",
    "Quest has ended",
    "Quest has been at stage",
    "Quest objective is done",
    "NPC has a topic",
    "Player belongs within a faction",
    "Person is dead",
    "About another person",
    "Party can pay",
    "Akstada is up tonight",
    "Level of their shared tongue",
    "Someone interprets",
    "Mythos level here",
    "Known here for tales",
    "A tale has reached here",
    "Standing with a Beyond",
    "Adheres to a teaching",
    "Holds a text",
    "The camp and the night",
    "A fireside talk was told",
];

/// Which variant this is, as an index into [`NAMES`].
fn variant_index(condition: &Condition) -> usize {
    match condition {
        Condition::Always => 0,
        Condition::All(_) => 1,
        Condition::Any(_) => 2,
        Condition::Not(_) => 3,
        Condition::Attitude(_) => 4,
        Condition::Hostility(_) => 5,
        Condition::Friendliness(_) => 6,
        Condition::Bucket(_) => 7,
        Condition::FactionHostility { .. } => 8,
        Condition::IsFollower => 9,
        Condition::InParty => 10,
        Condition::Recruitable => 11,
        Condition::PlayerHas { .. } => 12,
        Condition::NpcHas { .. } => 13,
        Condition::Flag(_) => 14,
        Condition::HourBetween { .. } => 15,
        Condition::PartyAtSite(_) => 16,
        Condition::IsFactionHead(_) => 17,
        Condition::Dismissed => 18,
        Condition::Knows(_) => 19,
        Condition::HasRole { .. } => 20,
        Condition::IsWithin(_) => 21,
        Condition::FactionActive(_) => 22,
        Condition::OpenCrimes { .. } => 23,
        Condition::QuestAt { .. } => 24,
        Condition::QuestRunning(_) => 25,
        Condition::QuestEnded { .. } => 26,
        Condition::QuestVisited { .. } => 27,
        Condition::ObjectiveDone { .. } => 28,
        Condition::HasTopic(_) => 29,
        Condition::PlayerInFaction(_) => 30,
        Condition::PersonDead(_) => 31,
        Condition::About { .. } => 32,
        Condition::CanPay { .. } => 33,
        Condition::AkstadaUp(_) => 34,
        Condition::Tongue(_) => 35,
        Condition::Interpreted { .. } => 36,
        Condition::Mythos(_) => 37,
        Condition::KnownFor(_) => 38,
        Condition::HeardTale(_) => 39,
        Condition::Favor { .. } => 40,
        Condition::Adheres(_) => 41,
        Condition::HoldsText(_) => 42,
        Condition::Camp(_) => 43,
        Condition::TalkTold(_) => 44,
    }
}

/// A fresh condition of variant `index`.
fn default_of(index: usize) -> Condition {
    match index {
        0 => Condition::Always,
        1 => Condition::All(Vec::new()),
        2 => Condition::Any(Vec::new()),
        3 => Condition::Not(Box::new(Condition::Always)),
        4 => Condition::Attitude(Compare::AtLeast(50)),
        5 => Condition::Hostility(Compare::AtLeast(50)),
        6 => Condition::Friendliness(Compare::AtLeast(50)),
        7 => Condition::Bucket(Bucket::Follower),
        8 => Condition::FactionHostility {
            from: FactionId::ECUMENCI,
            toward: FactionId::PLAYER,
            cmp: Compare::AtLeast(50),
        },
        9 => Condition::IsFollower,
        10 => Condition::InParty,
        11 => Condition::Recruitable,
        12 => Condition::PlayerHas {
            item: String::new(),
            count: 1,
        },
        13 => Condition::NpcHas {
            item: String::new(),
            count: 1,
        },
        14 => Condition::Flag(String::new()),
        15 => Condition::HourBetween { from: 8, to: 18 },
        16 => Condition::PartyAtSite(String::new()),
        18 => Condition::Dismissed,
        19 => Condition::Knows(new_knowledge()),
        20 => Condition::HasRole {
            faction: FactionId::ECUMENCI,
            role: RoleId::new(RoleId::HEAD),
        },
        21 => Condition::IsWithin(FactionId::ECUMENCI),
        22 => Condition::FactionActive(FactionId::ECUMENCI),
        23 => Condition::OpenCrimes {
            faction: FactionId::ECUMENCI,
            cmp: Compare::AtLeast(1),
        },
        24 => Condition::QuestAt {
            quest: String::new(),
            stage: String::new(),
        },
        25 => Condition::QuestRunning(String::new()),
        26 => Condition::QuestEnded {
            quest: String::new(),
            outcome: None,
        },
        27 => Condition::QuestVisited {
            quest: String::new(),
            stage: String::new(),
        },
        28 => Condition::ObjectiveDone {
            quest: String::new(),
            objective: String::new(),
        },
        29 => Condition::HasTopic(String::new()),
        30 => Condition::PlayerInFaction(FactionId::ECUMENCI),
        31 => Condition::PersonDead(String::new()),
        32 => Condition::About {
            person: String::new(),
            cond: Box::new(Condition::Always),
        },
        33 => Condition::CanPay { copper: 1 },
        34 => Condition::AkstadaUp(Akstada::ALL[0]),
        35 => Condition::Tongue(Compare::AtLeast(5)),
        36 => Condition::Interpreted { by: None },
        37 => Condition::Mythos(Compare::AtLeast(1)),
        38 => Condition::KnownFor(Tone::Honoured),
        39 => Condition::HeardTale(String::new()),
        40 => Condition::Favor {
            beyond: Beyond::Grymsiere,
            at_least: 0,
        },
        41 => Condition::Adheres(Beyond::Grymsiere),
        42 => Condition::HoldsText(String::new()),
        43 => Condition::Camp(default_setting(0)),
        44 => Condition::TalkTold(String::new()),
        _ => Condition::IsFactionHead(FactionId::ECUMENCI),
    }
}

/// The comparison of a Compare-carrying leaf.
fn compare_of(condition: &Condition) -> Option<Compare> {
    match condition {
        Condition::Attitude(cmp) | Condition::Hostility(cmp) | Condition::Friendliness(cmp) => {
            Some(*cmp)
        }
        _ => None,
    }
}

/// The item and count of a pack-holding leaf.
fn pack_of(condition: &Condition) -> Option<(String, u32)> {
    match condition {
        Condition::PlayerHas { item, count } | Condition::NpcHas { item, count } => {
            Some((item.clone(), *count))
        }
        _ => None,
    }
}

/// Turns `old` into variant `to`, keeping what carries over: the children
/// of a compound, the comparison between Attitude, Hostility and
/// Friendliness, and the item between the two pack tests. Choosing the
/// variant it already is changes nothing.
pub fn switch_variant(old: Condition, to: usize) -> Condition {
    if variant_index(&old) == to {
        return old;
    }
    let children = match &old {
        Condition::All(children) | Condition::Any(children) => children.clone(),
        Condition::Not(inner) => vec![(**inner).clone()],
        _ => Vec::new(),
    };
    let cmp = compare_of(&old);
    let pack = pack_of(&old);
    match to {
        1 => Condition::All(children),
        2 => Condition::Any(children),
        3 => Condition::Not(Box::new(children.into_iter().next().unwrap_or_default())),
        4..=6 => {
            let cmp = cmp.unwrap_or(Compare::AtLeast(50));
            match to {
                4 => Condition::Attitude(cmp),
                5 => Condition::Hostility(cmp),
                _ => Condition::Friendliness(cmp),
            }
        }
        12 | 13 if pack.is_some() => {
            let (item, count) = pack.unwrap_or_default();
            if to == 12 {
                Condition::PlayerHas { item, count }
            } else {
                Condition::NpcHas { item, count }
            }
        }
        _ => default_of(to),
    }
}

const COMPARE_NAMES: [&str; 3] = ["At least", "At most", "Between"];

fn compare_index(cmp: Compare) -> usize {
    match cmp {
        Compare::AtLeast(_) => 0,
        Compare::AtMost(_) => 1,
        Compare::Between(..) => 2,
    }
}

/// Turns `cmp` into kind `to`, keeping the number or numbers that fit.
pub fn switch_compare(cmp: Compare, to: usize) -> Compare {
    if compare_index(cmp) == to {
        return cmp;
    }
    match (cmp, to) {
        (Compare::AtLeast(x), 1) | (Compare::AtMost(x), 0) => {
            if to == 0 {
                Compare::AtLeast(x)
            } else {
                Compare::AtMost(x)
            }
        }
        (Compare::AtLeast(x), _) => Compare::Between(x, 100.max(x)),
        (Compare::AtMost(x), _) => Compare::Between(0, x),
        (Compare::Between(low, _), 0) => Compare::AtLeast(low),
        (Compare::Between(_, high), _) => Compare::AtMost(high),
    }
}

fn compare_editor(ui: &mut egui::Ui, id: &str, cmp: &mut Compare) {
    let mut kind = compare_index(*cmp);
    egui::ComboBox::from_id_salt(id)
        .selected_text(COMPARE_NAMES[kind])
        .show_ui(ui, |ui| {
            for (index, name) in COMPARE_NAMES.iter().enumerate() {
                ui.selectable_value(&mut kind, index, *name);
            }
        });
    *cmp = switch_compare(*cmp, kind);
    match cmp {
        Compare::AtLeast(x) | Compare::AtMost(x) => {
            ui.add(egui::DragValue::new(x).range(0..=100));
        }
        Compare::Between(low, high) => {
            ui.add(egui::DragValue::new(low).range(0..=100));
            ui.label("and");
            ui.add(egui::DragValue::new(high).range(0..=100));
        }
    }
}

const BUCKET_KINDS: [&str; 4] = [
    "Friendliness band",
    "Hostility band",
    "Attitude band",
    "Follower",
];
const BANDS: [Band; 3] = [Band::Low, Band::Average, Band::High];

fn bucket_editor(ui: &mut egui::Ui, bucket: &mut Bucket) {
    let (mut kind, mut band) = match *bucket {
        Bucket::Friendliness(band) => (0, band),
        Bucket::Hostility(band) => (1, band),
        Bucket::Attitude(band) => (2, band),
        Bucket::Follower => (3, Band::Average),
        // Never open, so not on offer below; one in a file is left alone.
        Bucket::Farewell => (4, Band::Average),
    };
    egui::ComboBox::from_id_salt("bucket_kind")
        .selected_text(*BUCKET_KINDS.get(kind).unwrap_or(&"Farewell (never open)"))
        .show_ui(ui, |ui| {
            for (index, name) in BUCKET_KINDS.iter().enumerate() {
                ui.selectable_value(&mut kind, index, *name);
            }
        });
    if kind < 3 {
        enum_combo(ui, "bucket_band", &mut band, &BANDS, Band::name);
    }
    *bucket = match kind {
        0 => Bucket::Friendliness(band),
        1 => Bucket::Hostility(band),
        2 => Bucket::Attitude(band),
        3 => Bucket::Follower,
        _ => Bucket::Farewell,
    };
}

const OUTCOMES: [&str; 5] = [
    "any outcome",
    "succeeded",
    "failed",
    "abandoned",
    "named ending",
];

/// Picks a quest outcome, or none for any.
pub fn outcome_editor(ui: &mut egui::Ui, outcome: &mut Option<varif_core::Outcome>) {
    use varif_core::Outcome;
    let mut index = match outcome {
        None => 0,
        Some(Outcome::Succeeded) => 1,
        Some(Outcome::Failed) => 2,
        Some(Outcome::Abandoned) => 3,
        Some(Outcome::Other(_)) => 4,
    };
    let before = index;
    egui::ComboBox::from_id_salt("outcome")
        .selected_text(OUTCOMES[index])
        .show_ui(ui, |ui| {
            for (i, name) in OUTCOMES.iter().enumerate() {
                ui.selectable_value(&mut index, i, *name);
            }
        });
    if index != before {
        *outcome = match index {
            1 => Some(Outcome::Succeeded),
            2 => Some(Outcome::Failed),
            3 => Some(Outcome::Abandoned),
            4 => Some(Outcome::Other(String::new())),
            _ => None,
        };
    }
    if let Some(Outcome::Other(name)) = outcome {
        name_field(ui, name, "ending's name");
    }
}

/// A text box for a name, with a hint when it is empty.
fn name_field(ui: &mut egui::Ui, text: &mut String, hint: &str) {
    ui.add(egui::TextEdit::singleline(text).hint_text(hint));
}

/// Edits `condition`. `id_salt` keeps two editors on screen apart.
pub fn ui(
    ui: &mut egui::Ui,
    id_salt: impl Hash + std::fmt::Debug,
    condition: &mut Condition,
    context: &ConditionContext,
) {
    ui.push_id(id_salt, |ui| show(ui, condition, context));
}

fn show(ui: &mut egui::Ui, condition: &mut Condition, context: &ConditionContext) {
    ui.horizontal_wrapped(|ui| {
        let mut chosen = variant_index(condition);
        egui::ComboBox::from_id_salt("variant")
            .selected_text(NAMES[chosen])
            .show_ui(ui, |ui| {
                for (index, name) in NAMES.iter().enumerate() {
                    ui.selectable_value(&mut chosen, index, *name);
                }
            });
        if chosen != variant_index(condition) {
            *condition = switch_variant(std::mem::take(condition), chosen);
        }
        leaf_fields(ui, condition, context);
    });
    match condition {
        Condition::All(children) | Condition::Any(children) => {
            children_editor(ui, children, context)
        }
        Condition::Not(inner) => {
            ui.indent("not_child", |ui| ui_child(ui, 0, inner, context));
        }
        Condition::About { cond, .. } => {
            ui.indent("about_child", |ui| ui_child(ui, 0, cond, context));
        }
        _ => {}
    }
}

fn ui_child(ui: &mut egui::Ui, index: usize, child: &mut Condition, context: &ConditionContext) {
    ui.push_id(index, |ui| show(ui, child, context));
}

fn children_editor(ui: &mut egui::Ui, children: &mut Vec<Condition>, context: &ConditionContext) {
    ui.indent("children", |ui| {
        let mut remove = None;
        for (index, child) in children.iter_mut().enumerate() {
            ui.horizontal_top(|ui| {
                if ui.small_button("Remove").clicked() {
                    remove = Some(index);
                }
                ui.vertical(|ui| ui_child(ui, index, child, context));
            });
        }
        if let Some(index) = remove {
            children.remove(index);
        }
        if ui.small_button("Add condition").clicked() {
            children.push(Condition::Always);
        }
    });
}

/// The fields of a variant with no children.
fn leaf_fields(ui: &mut egui::Ui, condition: &mut Condition, context: &ConditionContext) {
    match condition {
        Condition::Attitude(cmp) | Condition::Hostility(cmp) | Condition::Friendliness(cmp) => {
            compare_editor(ui, "compare", cmp)
        }
        Condition::Bucket(bucket) => bucket_editor(ui, bucket),
        Condition::FactionHostility { from, toward, cmp } => {
            faction_combo(ui, "from", from, &context.factions);
            ui.label("toward");
            faction_combo(ui, "toward", toward, &context.factions);
            compare_editor(ui, "compare", cmp);
        }
        Condition::IsFactionHead(faction) => {
            faction_combo(ui, "head_of", faction, &context.factions)
        }
        Condition::HasRole { faction, role } => {
            faction_combo(ui, "role_faction", faction, &context.factions);
            role_combo(ui, "role", role, faction, &context.factions);
        }
        Condition::IsWithin(faction) | Condition::FactionActive(faction) => {
            faction_combo(ui, "faction", faction, &context.factions)
        }
        Condition::OpenCrimes { faction, cmp } => {
            faction_combo(ui, "crimes_in", faction, &context.factions);
            compare_editor(ui, "compare", cmp);
        }
        Condition::PlayerHas { item, count } | Condition::NpcHas { item, count } => {
            ui.label("at least");
            ui.add(egui::DragValue::new(count).range(0..=u32::MAX));
            ui.label("of");
            name_field(ui, item, "item name");
        }
        Condition::CanPay { copper } => {
            ui.add(egui::DragValue::new(copper).range(0..=u32::MAX));
            ui.label("copper");
        }
        Condition::AkstadaUp(akstada) => {
            enum_combo(ui, "akstada", akstada, &Akstada::ALL, Akstada::name)
        }
        Condition::Flag(flag) => name_field(ui, flag, "flag"),
        Condition::Knows(knowledge) => knowledge_editor(ui, knowledge),
        Condition::HourBetween { from, to } => {
            ui.add(egui::DragValue::new(from).range(0..=23));
            ui.label("to");
            ui.add(egui::DragValue::new(to).range(0..=23));
            ui.label("(wraps past midnight)");
        }
        Condition::PartyAtSite(key) => {
            let shown = context
                .sites
                .iter()
                .find(|(site, _)| site == key)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| {
                    if key.is_empty() {
                        "pick a site".to_string()
                    } else {
                        key.clone()
                    }
                });
            egui::ComboBox::from_id_salt("site")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for (site, name) in &context.sites {
                        ui.selectable_value(key, site.clone(), name);
                    }
                });
            if context.sites.is_empty() {
                ui.weak("This place has no sites.");
            }
        }
        Condition::QuestAt { quest, stage } | Condition::QuestVisited { quest, stage } => {
            name_field(ui, quest, "quest key");
            name_field(ui, stage, "stage key");
        }
        Condition::QuestRunning(quest) => name_field(ui, quest, "quest key"),
        Condition::QuestEnded { quest, outcome } => {
            name_field(ui, quest, "quest key");
            outcome_editor(ui, outcome);
        }
        Condition::ObjectiveDone { quest, objective } => {
            name_field(ui, quest, "quest key");
            name_field(ui, objective, "objective key");
        }
        Condition::HasTopic(topic) => name_field(ui, topic, "quest/topic or own topic"),
        Condition::PlayerInFaction(faction) => {
            faction_combo(ui, "player_in", faction, &context.factions)
        }
        Condition::Tongue(cmp) | Condition::Mythos(cmp) => compare_editor(ui, "compare", cmp),
        Condition::KnownFor(tone) => enum_combo(ui, "tone", tone, &Tone::ALL, Tone::name),
        Condition::HeardTale(key) => name_field(ui, key, "tale key"),
        Condition::HoldsText(key) => name_field(ui, key, "text key, from texts.ron"),
        Condition::TalkTold(key) => name_field(ui, key, "talk key, from the camp folder"),
        Condition::Adheres(beyond) => enum_combo(ui, "beyond", beyond, &Beyond::ALL, Beyond::name),
        Condition::Favor { beyond, at_least } => {
            enum_combo(ui, "beyond", beyond, &Beyond::ALL, Beyond::name);
            ui.label("at least");
            let value = egui::DragValue::new(at_least).range(FORSAKEN..=CHOSEN);
            ui.add(value);
        }
        Condition::Interpreted { by } => {
            let mut named = by.is_some();
            if ui.checkbox(&mut named, "by one person").changed() {
                *by = named.then(String::new);
            }
            if let Some(person) = by {
                name_field(ui, person, "person key");
            }
        }
        Condition::PersonDead(person) => name_field(ui, person, "person key"),
        Condition::Camp(setting) => setting_editor(ui, setting),
        Condition::About { person, .. } => name_field(ui, person, "person key"),
        Condition::Always
        | Condition::All(_)
        | Condition::Any(_)
        | Condition::Not(_)
        | Condition::IsFollower
        | Condition::InParty
        | Condition::Recruitable
        | Condition::Dismissed => {}
    }
}

const SETTING_NAMES: [&str; 12] = [
    "Lies in",
    "At a leaguestone",
    "Near the town",
    "On the road to",
    "Under a roof",
    "The sky is",
    "Full moon",
    "No fire",
    "Days of food",
    "With a captive",
    "Lately",
    "In a pitched camp",
];

fn setting_index(setting: &Setting) -> usize {
    match setting {
        Setting::Land(_) => 0,
        Setting::Leaguestone => 1,
        Setting::Near(_) => 2,
        Setting::RoadTo(_) => 3,
        Setting::UnderRoof => 4,
        Setting::Sky(_) => 5,
        Setting::FullMoon => 6,
        Setting::NoFire => 7,
        Setting::FoodDays(_) => 8,
        Setting::Captive => 9,
        Setting::Lately(_) => 10,
        Setting::Pitched => 11,
    }
}

/// A fresh setting of kind `index`.
fn default_setting(index: usize) -> Setting {
    match index {
        0 => Setting::Land(Land::Forest),
        1 => Setting::Leaguestone,
        2 => Setting::Near(String::new()),
        3 => Setting::RoadTo(String::new()),
        4 => Setting::UnderRoof,
        5 => Setting::Sky(SkyState::Fog),
        6 => Setting::FullMoon,
        7 => Setting::NoFire,
        8 => Setting::FoodDays(Compare::AtMost(1)),
        9 => Setting::Captive,
        11 => Setting::Pitched,
        _ => Setting::Lately(Happening::Death),
    }
}

fn setting_editor(ui: &mut egui::Ui, setting: &mut Setting) {
    let was = setting_index(setting);
    let mut kind = was;
    egui::ComboBox::from_id_salt("setting")
        .selected_text(SETTING_NAMES[kind])
        .show_ui(ui, |ui| {
            for (index, name) in SETTING_NAMES.iter().enumerate() {
                ui.selectable_value(&mut kind, index, *name);
            }
        });
    if kind != was {
        *setting = default_setting(kind);
    }
    match setting {
        Setting::Land(land) => enum_combo(ui, "land", land, &Land::ALL, Land::name),
        Setting::Near(place) | Setting::RoadTo(place) => name_field(ui, place, "place key"),
        Setting::Sky(sky) => {
            egui::ComboBox::from_id_salt("sky")
                .selected_text(format!("{sky:?}"))
                .show_ui(ui, |ui| {
                    for option in SkyState::ALL {
                        ui.selectable_value(sky, option, format!("{option:?}"));
                    }
                });
        }
        Setting::FoodDays(cmp) => compare_editor(ui, "food_days", cmp),
        Setting::Lately(what) => enum_combo(ui, "lately", what, &Happening::ALL, Happening::name),
        Setting::Leaguestone
        | Setting::Pitched
        | Setting::UnderRoof
        | Setting::FullMoon
        | Setting::NoFire
        | Setting::Captive => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flag(name: &str) -> Condition {
        Condition::Flag(name.to_string())
    }

    #[test]
    fn every_variant_index_round_trips_through_its_default() {
        for index in 0..NAMES.len() {
            assert_eq!(variant_index(&default_of(index)), index);
        }
        for index in 0..SETTING_NAMES.len() {
            assert_eq!(setting_index(&default_setting(index)), index);
        }
    }

    /// Switching keeps what the two variants share: a compound's children
    /// (a Not keeps the first, a compound wraps a Not's child), a compare,
    /// an item. Anything else takes the new variant's default.
    #[test]
    fn switching_a_variant_keeps_what_it_can() {
        let ab = || vec![flag("a"), flag("b")];
        let salt = || ("Salt".to_string(), 3);
        for (name, from, index, expected) in [
            ("all to any", Condition::All(ab()), 2, Condition::Any(ab())),
            ("any to all", Condition::Any(ab()), 1, Condition::All(ab())),
            (
                "not to all wraps its child",
                Condition::Not(Box::new(flag("a"))),
                1,
                Condition::All(vec![flag("a")]),
            ),
            (
                "any to not takes the first child",
                Condition::Any(vec![flag("x"), flag("y")]),
                3,
                Condition::Not(Box::new(flag("x"))),
            ),
            (
                "an empty compound to not",
                Condition::All(Vec::new()),
                3,
                Condition::Not(Box::new(Condition::Always)),
            ),
            (
                "a leaf to a compound has no children",
                Condition::InParty,
                1,
                Condition::All(Vec::new()),
            ),
            (
                "the compare carries over",
                Condition::Attitude(Compare::Between(10, 20)),
                5,
                Condition::Hostility(Compare::Between(10, 20)),
            ),
            (
                "the item carries over",
                Condition::PlayerHas {
                    item: salt().0,
                    count: salt().1,
                },
                13,
                Condition::NpcHas {
                    item: salt().0,
                    count: salt().1,
                },
            ),
            ("the same variant is left alone", flag("x"), 14, flag("x")),
            (
                "a leaf takes the default",
                flag("x"),
                9,
                Condition::IsFollower,
            ),
            (
                "a compound to a leaf takes the default",
                Condition::All(vec![flag("a")]),
                4,
                Condition::Attitude(Compare::AtLeast(50)),
            ),
        ] {
            assert_eq!(switch_variant(from, index), expected, "{name}");
        }
    }

    #[test]
    fn compare_kinds_keep_the_numbers_that_fit() {
        assert_eq!(
            switch_compare(Compare::AtLeast(70), 2),
            Compare::Between(70, 100)
        );
        assert_eq!(
            switch_compare(Compare::AtMost(30), 2),
            Compare::Between(0, 30)
        );
        assert_eq!(
            switch_compare(Compare::Between(10, 20), 0),
            Compare::AtLeast(10)
        );
        assert_eq!(
            switch_compare(Compare::Between(10, 20), 1),
            Compare::AtMost(20)
        );
        assert_eq!(switch_compare(Compare::AtLeast(5), 1), Compare::AtMost(5));
        assert_eq!(switch_compare(Compare::AtLeast(5), 0), Compare::AtLeast(5));
    }
}
