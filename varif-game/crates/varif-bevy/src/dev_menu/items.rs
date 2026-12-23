//! DEBUG: the dev menu's items tab.

use bevy::prelude::*;
use bevy_egui::egui;
use varif_core::combat::{DamageKind, RangeBand, Weapon, WeaponClass};
use varif_core::{
    Command, DebugCommand, Effect, EffectKind, EffectPayload, EquipSlot, Item, ItemType, World,
};

use super::people::pick_person;
use super::{debug, DevMenu};

/// A weapon to test a skill with. PLACEHOLDER numbers: the fight sim's sword.
fn test_weapon(class: WeaponClass) -> Item {
    let (reach, kind) = match class {
        WeaponClass::Bow => (RangeBand::Far, DamageKind::Pierce),
        WeaponClass::Spear => (RangeBand::Engaged, DamageKind::Pierce),
        WeaponClass::Blade => (RangeBand::Engaged, DamageKind::Cut),
        WeaponClass::Brawl => (RangeBand::Engaged, DamageKind::Blunt),
    };
    let mut item = Item::goods(format!("Test {}", class.skill().name()), 1);
    item.slot = Some(EquipSlot::MainHand);
    item.effects.push(Effect {
        kind: EffectKind::Equipment,
        payload: EffectPayload::Weapon(Weapon {
            min: 10,
            max: 20,
            reach,
            kind,
            class,
        }),
    });
    item
}

pub(super) fn items_tab(
    ui: &mut egui::Ui,
    menu: &mut DevMenu,
    world: &World,
    out: &mut Vec<Command>,
) {
    pick_person(ui, menu, world);
    let Some(id) = menu.person else {
        return;
    };
    let Some(sheet) = world.person(id).and_then(|p| p.sheet.as_ref()) else {
        return;
    };
    // Wear, use and take off act on the player's own gear only.
    let is_player = Some(id) == world.player_id();
    ui.separator();
    ui.strong("Pack");
    if sheet.inventory.is_empty() {
        ui.label("Empty.");
    }
    for item in &sheet.inventory {
        ui.horizontal(|ui| {
            ui.label(format!("{} × {}", item.name, item.count));
            let name = if item.item_type.is_supply() {
                item.item_type.label().to_string()
            } else {
                item.name.clone()
            };
            for (label, count) in [("-1", 1), ("-10", 10), ("all", item.count)] {
                if ui.small_button(label).clicked() {
                    debug(
                        out,
                        DebugCommand::TakeItem {
                            person: id,
                            name: name.clone(),
                            count,
                        },
                    );
                }
            }
            if item.slot.is_some() && is_player {
                if let Some(slot) = item.slot {
                    if ui.small_button("wear").clicked() {
                        out.push(Command::Equip {
                            item: item.name.clone(),
                            slot,
                        });
                    }
                }
            }
            if is_player && !item.effects.is_empty() && ui.small_button("use").clicked() {
                out.push(Command::Use {
                    item: item.name.clone(),
                });
            }
        });
    }
    if !sheet.equipped.is_empty() {
        ui.strong("Worn");
        for worn in &sheet.equipped {
            ui.horizontal(|ui| {
                ui.label(format!("{:?}: {}", worn.slot, worn.item.name));
                if is_player && ui.small_button("take off").clicked() {
                    out.push(Command::Unequip { slot: worn.slot });
                }
            });
        }
    }
    ui.separator();
    ui.strong("Give supplies");
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("dev_supply")
            .selected_text(menu.supply.label())
            .show_ui(ui, |ui| {
                for kind in ItemType::ALL.into_iter().filter(|kind| kind.is_supply()) {
                    ui.selectable_value(&mut menu.supply, kind, kind.label());
                }
            });
        ui.add(egui::DragValue::new(&mut menu.supply_count).range(1..=100_000));
        if ui.button("Give").clicked() {
            debug(
                out,
                DebugCommand::GiveItem {
                    person: id,
                    item: Item::supply(menu.supply, menu.supply_count),
                },
            );
        }
    });
    // No weapon is in the data yet, so these are for trying the skills out.
    ui.strong("Give a test weapon");
    ui.horizontal(|ui| {
        for class in [WeaponClass::Blade, WeaponClass::Spear, WeaponClass::Bow] {
            if ui.button(class.skill().name()).clicked() {
                debug(
                    out,
                    DebugCommand::GiveItem {
                        person: id,
                        item: test_weapon(class),
                    },
                );
            }
        }
    });
    ui.strong("Give goods");
    // Every item anyone in the world holds or wears, once by name, to copy.
    let mut known: Vec<&Item> = Vec::new();
    for item in world
        .people
        .iter()
        .filter_map(|p| p.sheet.as_ref())
        .flat_map(|s| s.inventory.iter().chain(s.equipped.iter().map(|w| &w.item)))
        .filter(|item| item.item_type == ItemType::Goods)
    {
        if !known.iter().any(|held| held.name == item.name) {
            known.push(item);
        }
    }
    known.sort_by(|a, b| a.name.cmp(&b.name));
    ui.horizontal(|ui| {
        ui.text_edit_singleline(&mut menu.goods_name);
        ui.add(egui::DragValue::new(&mut menu.goods_count).range(1..=1000));
    });
    let template = known
        .iter()
        .find(|item| item.name == menu.goods_name.trim());
    ui.horizontal(|ui| {
        let label = if template.is_some() {
            "Give (copy of the known item)"
        } else {
            "Give (plain goods)"
        };
        if ui.button(label).clicked() {
            let mut item = template
                .map(|item| (*item).clone())
                .unwrap_or_else(|| Item::goods(menu.goods_name.trim(), 1));
            item.count = menu.goods_count;
            debug(out, DebugCommand::GiveItem { person: id, item });
        }
    });
    if !known.is_empty() {
        egui::CollapsingHeader::new(format!("Known items ({})", known.len()))
            .id_salt("dev_known_items")
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for item in &known {
                        if ui.small_button(&item.name).clicked() {
                            menu.goods_name = item.name.clone();
                        }
                    }
                });
            });
    }
}
