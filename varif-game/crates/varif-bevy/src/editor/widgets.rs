//! Widgets shared by the editor's tabs: a dropdown over a fixed list, a
//! dropdown over keyed choices, and the item editor used by the Inventory
//! tab (and by the Dialogue tab's actions).

use bevy_egui::egui;
use std::hash::Hash;
use varif_core::combat::{DamageKind, RangeBand, Weapon};
use varif_core::{
    Effect, EffectKind, EffectPayload, EquipSlot, Faction, FactionId, Item, ItemType, Knowledge,
    MapCell, MapMark, MarkedSpot, Rarity,
};

/// A dropdown over a fixed list of choices.
pub fn enum_combo<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: impl Hash + std::fmt::Debug,
    value: &mut T,
    all: &[T],
    name: fn(T) -> &'static str,
) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(name(*value))
        .show_ui(ui, |ui| {
            for &option in all {
                ui.selectable_value(value, option, name(option));
            }
        });
}

/// A dropdown over keyed choices, `(key, name)`, for an optional key.
/// "none" is always offered. A key not in `options` is shown as it is.
pub fn key_combo(
    ui: &mut egui::Ui,
    id: impl Hash + std::fmt::Debug,
    value: &mut Option<String>,
    options: &[(String, String)],
) {
    let shown = match value {
        None => "none".to_string(),
        Some(key) => options
            .iter()
            .find(|(option, _)| option == key)
            .map(|(_, name)| name.clone())
            .unwrap_or_else(|| key.clone()),
    };
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            ui.selectable_value(value, None, "none");
            for (key, name) in options {
                ui.selectable_value(value, Some(key.clone()), name);
            }
        });
}

/// A dropdown over the loaded factions, in file order. A faction that is
/// not in `factions` is shown by its key.
pub fn faction_combo(
    ui: &mut egui::Ui,
    id: impl Hash + std::fmt::Debug,
    value: &mut FactionId,
    factions: &[Faction],
) {
    let shown = factions
        .iter()
        .find(|faction| faction.id == *value)
        .map(|faction| faction.name.clone())
        .unwrap_or_else(|| value.key().to_string());
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for faction in factions {
                ui.selectable_value(value, faction.id.clone(), &faction.name);
            }
        });
}

/// A drop-down of the roles of `faction`, head role included. A role the
/// faction does not have shows by its key.
pub fn role_combo(
    ui: &mut egui::Ui,
    id: impl Hash + std::fmt::Debug,
    value: &mut varif_core::RoleId,
    faction: &FactionId,
    factions: &[Faction],
) {
    let Some(faction) = factions.iter().find(|f| f.id == *faction) else {
        ui.weak("pick a faction");
        return;
    };
    let mut roles = faction.roles.clone();
    if !roles.iter().any(|r| r.head) {
        roles.insert(0, varif_core::FactionRole::implicit_head());
    }
    let shown = roles
        .iter()
        .find(|role| role.key == *value)
        .map(|role| role.name.clone())
        .unwrap_or_else(|| value.key().to_string());
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for role in &roles {
                ui.selectable_value(value, role.key.clone(), &role.name);
            }
        });
}

pub const EFFECT_KINDS: [EffectKind; 4] = [
    EffectKind::Equipment,
    EffectKind::Inventory,
    EffectKind::Use,
    EffectKind::Consumed,
];

const PAYLOAD_NAMES: [&str; 7] = [
    "Restore health",
    "Raise max resilience",
    "Add vitality",
    "Reveal",
    "Weapon",
    "Armour",
    "Spirit bane",
];

const RANGE_BANDS: [RangeBand; 3] = [RangeBand::Engaged, RangeBand::Near, RangeBand::Far];
const DAMAGE_KINDS: [DamageKind; 3] = [DamageKind::Cut, DamageKind::Pierce, DamageKind::Blunt];

fn band_name(band: RangeBand) -> &'static str {
    match band {
        RangeBand::Engaged => "engaged",
        RangeBand::Near => "near",
        RangeBand::Far => "far",
        RangeBand::Out => "out",
    }
}

fn damage_kind_name(kind: DamageKind) -> &'static str {
    match kind {
        DamageKind::Cut => "cut",
        DamageKind::Pierce => "pierce",
        DamageKind::Blunt => "blunt",
    }
}

/// Which of the payload variants this is, as an index into [`PAYLOAD_NAMES`].
fn payload_index(payload: &EffectPayload) -> usize {
    match payload {
        EffectPayload::RestoreHealth { .. } => 0,
        EffectPayload::RaiseMaxResilience { .. } => 1,
        EffectPayload::AddVitality { .. } => 2,
        EffectPayload::Reveal(_) => 3,
        EffectPayload::Weapon(_) => 4,
        EffectPayload::Armour { .. } => 5,
        EffectPayload::SpiritBane => 6,
    }
}

/// The amount of a payload that carries one. A reveal and a weapon carry
/// none; armour's amount is what it takes off a hit.
pub fn payload_amount(payload: &EffectPayload) -> Option<u32> {
    match payload {
        EffectPayload::RestoreHealth { amount }
        | EffectPayload::RaiseMaxResilience { amount }
        | EffectPayload::AddVitality { amount }
        | EffectPayload::Armour { reduce: amount } => Some(*amount),
        EffectPayload::Reveal(_) | EffectPayload::Weapon(_) | EffectPayload::SpiritBane => None,
    }
}

/// Turns `old` into variant `to`, keeping the amount between the payloads
/// that carry one. Choosing the variant it already is changes nothing.
fn switch_payload(old: EffectPayload, to: usize) -> EffectPayload {
    if payload_index(&old) == to {
        return old;
    }
    let amount = payload_amount(&old).unwrap_or(1);
    match to {
        0 => EffectPayload::RestoreHealth { amount },
        1 => EffectPayload::RaiseMaxResilience { amount },
        2 => EffectPayload::AddVitality { amount },
        4 => EffectPayload::Weapon(Weapon::FISTS),
        5 => EffectPayload::Armour { reduce: amount },
        6 => EffectPayload::SpiritBane,
        _ => EffectPayload::Reveal(new_knowledge()),
    }
}

/// What a new reveal or knowledge condition starts as: a crossing with no
/// key yet.
pub fn new_knowledge() -> Knowledge {
    knowledge_of_kind(0)
}

/// What each kind of [`Knowledge`] is called in the picker.
const KNOWLEDGE_KINDS: [&str; 3] = ["crossing", "area", "mark"];

/// Which of [`KNOWLEDGE_KINDS`] this is.
fn knowledge_kind(knowledge: &Knowledge) -> usize {
    match knowledge {
        Knowledge::Crossing(_) => 0,
        Knowledge::Area { .. } => 1,
        Knowledge::Mark(_) => 2,
    }
}

fn knowledge_of_kind(kind: usize) -> Knowledge {
    match kind {
        1 => Knowledge::Area {
            from: MapCell::new(0, 0),
            to: MapCell::new(0, 0),
        },
        2 => Knowledge::Mark(MapMark {
            key: String::new(),
            name: String::new(),
            at: MarkedSpot::Map(MapCell::new(0, 0)),
        }),
        _ => Knowledge::Crossing(String::new()),
    }
}

/// Edits a spot of the world: a pixel of the strategic map, or one cell.
pub fn spot_editor(ui: &mut egui::Ui, at: &mut MarkedSpot) {
    let was_map = matches!(at, MarkedSpot::Map(_));
    let mut map = was_map;
    egui::ComboBox::from_id_salt("spot_kind")
        .selected_text(if map { "map cell" } else { "world cell" })
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut map, true, "map cell");
            ui.selectable_value(&mut map, false, "world cell");
        });
    if map != was_map {
        *at = if map {
            MarkedSpot::Map(at.cell().map_cell())
        } else {
            MarkedSpot::Cell(at.cell())
        };
    }
    let (x, y) = match at {
        MarkedSpot::Map(cell) => (&mut cell.x, &mut cell.y),
        MarkedSpot::Cell(cell) => (&mut cell.x, &mut cell.y),
    };
    ui.add(egui::DragValue::new(x));
    ui.add(egui::DragValue::new(y));
}

/// Edits what a reveal or a knowledge condition names: a crossing by its
/// key, an area of the map by two corners (map cells, column then row), or a
/// mark on the map by its key, name and spot.
pub fn knowledge_editor(ui: &mut egui::Ui, knowledge: &mut Knowledge) {
    let was = knowledge_kind(knowledge);
    let mut kind = was;
    egui::ComboBox::from_id_salt("knowledge_kind")
        .selected_text(KNOWLEDGE_KINDS[kind])
        .show_ui(ui, |ui| {
            for (index, name) in KNOWLEDGE_KINDS.into_iter().enumerate() {
                ui.selectable_value(&mut kind, index, name);
            }
        });
    if kind != was {
        *knowledge = knowledge_of_kind(kind);
    }
    match knowledge {
        Knowledge::Crossing(key) => {
            ui.add(egui::TextEdit::singleline(key).hint_text("crossing key"));
        }
        Knowledge::Area { from, to } => {
            ui.label("from");
            ui.add(egui::DragValue::new(&mut from.x));
            ui.add(egui::DragValue::new(&mut from.y));
            ui.label("to");
            ui.add(egui::DragValue::new(&mut to.x));
            ui.add(egui::DragValue::new(&mut to.y));
        }
        Knowledge::Mark(mark) => {
            ui.add(egui::TextEdit::singleline(&mut mark.key).hint_text("key of the mark"));
            ui.add(egui::TextEdit::singleline(&mut mark.name).hint_text("name on the map"));
            spot_editor(ui, &mut mark.at);
        }
    }
}

/// A new effect to start editing from.
pub fn new_effect() -> Effect {
    Effect {
        kind: EffectKind::Consumed,
        payload: EffectPayload::RestoreHealth { amount: 1 },
    }
}

/// A new goods stack to start editing from.
pub fn new_item() -> Item {
    let mut item = Item::supply(ItemType::Goods, 1);
    item.name = "New item".to_string();
    item
}

fn slot_name(slot: Option<EquipSlot>) -> &'static str {
    slot.map_or("none", EquipSlot::name)
}

/// Which optional fields [`item_editor`] shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemEditorOptions {
    pub show_slot: bool,
    pub show_count: bool,
}

impl Default for ItemEditorOptions {
    fn default() -> Self {
        ItemEditorOptions {
            show_slot: true,
            show_count: true,
        }
    }
}

impl ItemEditorOptions {
    /// A worn item: its slot and count are fixed by the slot it is in.
    pub const WORN: ItemEditorOptions = ItemEditorOptions {
        show_slot: false,
        show_count: false,
    };
}

/// Every field of an item, with its effects. The caller wraps this in
/// `ui.push_id` so two editors on screen do not share widget ids.
pub fn item_editor(ui: &mut egui::Ui, item: &mut Item, options: ItemEditorOptions) {
    egui::Grid::new("item_fields")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Name");
            ui.text_edit_singleline(&mut item.name);
            ui.end_row();

            ui.label("Type");
            enum_combo(
                ui,
                "item_type",
                &mut item.item_type,
                &ItemType::ALL,
                ItemType::label,
            );
            ui.end_row();

            ui.label("Weight");
            ui.add(egui::DragValue::new(&mut item.weight).range(0..=u32::MAX));
            ui.end_row();

            ui.label("Value (copper)");
            ui.add(egui::DragValue::new(&mut item.value).range(0..=u32::MAX));
            ui.end_row();

            if options.show_count {
                ui.label("Count");
                ui.add(egui::DragValue::new(&mut item.count).range(0..=u32::MAX));
                ui.end_row();
            }
            ui.label("Durability");
            ui.add(egui::DragValue::new(&mut item.durability).range(0..=u32::MAX));
            ui.end_row();

            ui.label("Rarity");
            enum_combo(
                ui,
                "item_rarity",
                &mut item.rarity,
                &Rarity::ALL,
                Rarity::name,
            );
            ui.end_row();

            ui.label("Story item");
            ui.checkbox(&mut item.story, "merchants refuse it");
            ui.end_row();

            if options.show_slot {
                ui.label("Slot");
                egui::ComboBox::from_id_salt("item_slot")
                    .selected_text(slot_name(item.slot))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut item.slot, None, "none");
                        for slot in EquipSlot::ALL {
                            ui.selectable_value(&mut item.slot, Some(slot), slot.name());
                        }
                    });
                ui.end_row();
            }
        });

    ui.label("Effects");
    let mut remove = None;
    for (index, effect) in item.effects.iter_mut().enumerate() {
        ui.push_id(index, |ui| {
            ui.horizontal(|ui| {
                enum_combo(
                    ui,
                    "effect_kind",
                    &mut effect.kind,
                    &EFFECT_KINDS,
                    EffectKind::name,
                );
                let mut variant = payload_index(&effect.payload);
                egui::ComboBox::from_id_salt("effect_payload")
                    .selected_text(PAYLOAD_NAMES[variant])
                    .show_ui(ui, |ui| {
                        for (which, name) in PAYLOAD_NAMES.iter().enumerate() {
                            ui.selectable_value(&mut variant, which, *name);
                        }
                    });
                if variant != payload_index(&effect.payload) {
                    effect.payload = switch_payload(effect.payload.clone(), variant);
                }
                match &mut effect.payload {
                    EffectPayload::RestoreHealth { amount }
                    | EffectPayload::RaiseMaxResilience { amount }
                    | EffectPayload::AddVitality { amount } => {
                        ui.add(egui::DragValue::new(amount).range(0..=u32::MAX));
                    }
                    EffectPayload::Reveal(knowledge) => knowledge_editor(ui, knowledge),
                    EffectPayload::Armour { reduce } => {
                        ui.add(egui::DragValue::new(reduce).range(0..=u32::MAX));
                    }
                    EffectPayload::Weapon(weapon) => {
                        ui.label("damage");
                        ui.add(egui::DragValue::new(&mut weapon.min).range(0..=u32::MAX));
                        ui.label("to");
                        ui.add(egui::DragValue::new(&mut weapon.max).range(weapon.min..=u32::MAX));
                        enum_combo(
                            ui,
                            "weapon_reach",
                            &mut weapon.reach,
                            &RANGE_BANDS,
                            band_name,
                        );
                        enum_combo(
                            ui,
                            "weapon_kind",
                            &mut weapon.kind,
                            &DAMAGE_KINDS,
                            damage_kind_name,
                        );
                    }
                    EffectPayload::SpiritBane => {}
                }
                if ui.button("Remove").clicked() {
                    remove = Some(index);
                }
            });
        });
    }
    if let Some(index) = remove {
        item.effects.remove(index);
    }
    if ui.button("Add effect").clicked() {
        item.effects.push(new_effect());
    }
}

/// A drop-down over (key, name) options for a key, shown by name. A key not
/// offered shows as it is; with none chosen it reads "pick {hint}".
pub fn key_pick(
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Every payload has its own place in the picker. Switching keeps the
    /// amount where both kinds have one; a reveal has no amount, and
    /// switching back from it starts from one.
    #[test]
    fn switching_payload_variant_keeps_the_amount() {
        for index in 0..PAYLOAD_NAMES.len() {
            let switched = switch_payload(EffectPayload::AddVitality { amount: 9 }, index);
            assert_eq!(payload_index(&switched), index);
        }

        let health = || EffectPayload::RestoreHealth { amount: 5 };
        for (name, from, index, expected) in [
            (
                "to max resilience",
                health(),
                1,
                EffectPayload::RaiseMaxResilience { amount: 5 },
            ),
            (
                "max resilience to vitality",
                EffectPayload::RaiseMaxResilience { amount: 5 },
                2,
                EffectPayload::AddVitality { amount: 5 },
            ),
            (
                "to a reveal",
                health(),
                3,
                EffectPayload::Reveal(new_knowledge()),
            ),
            (
                "to a weapon",
                health(),
                4,
                EffectPayload::Weapon(Weapon::FISTS),
            ),
            (
                "to armour",
                health(),
                5,
                EffectPayload::Armour { reduce: 5 },
            ),
            (
                "a reveal back to an amount",
                EffectPayload::Reveal(new_knowledge()),
                0,
                EffectPayload::RestoreHealth { amount: 1 },
            ),
        ] {
            assert_eq!(switch_payload(from, index), expected, "{name}");
        }
        assert_eq!(
            payload_amount(&EffectPayload::Reveal(new_knowledge())),
            None
        );

        // What the editor starts a new reveal, effect and item from.
        assert_eq!(new_knowledge(), Knowledge::Crossing(String::new()));
        for kind in 0..KNOWLEDGE_KINDS.len() {
            assert_eq!(knowledge_kind(&knowledge_of_kind(kind)), kind);
        }
        assert_eq!(new_effect().kind, EffectKind::Consumed);
        let item = new_item();
        assert_eq!((item.item_type, item.count), (ItemType::Goods, 1));
        assert!(!item.name.is_empty());
    }

    #[test]
    fn worn_options_hide_slot_and_count_and_default_shows_both() {
        let all = ItemEditorOptions::default();
        assert!(all.show_slot && all.show_count);
        const { assert!(!ItemEditorOptions::WORN.show_slot && !ItemEditorOptions::WORN.show_count) };
    }
}
