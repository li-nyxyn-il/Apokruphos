//! DEBUG: the dev menu's combat tab.

use bevy::prelude::*;
use bevy_egui::egui;
use varif_core::mob::mobs;
use varif_core::{Command, DebugCommand, World};

use super::{debug, DevMenu};

pub(super) fn combat_tab(
    ui: &mut egui::Ui,
    menu: &mut DevMenu,
    world: &World,
    out: &mut Vec<Command>,
) {
    if let Some(active) = &world.fight {
        ui.label(format!(
            "In fight #{} ({:?}), round {}",
            active.fight.id, active.cause, active.fight.round
        ));
        ui.horizontal(|ui| {
            if ui.button("Auto-resolve").clicked() {
                out.push(Command::AutoResolve);
            }
            if ui.button("End the fight now").clicked() {
                debug(out, DebugCommand::AbortFight);
            }
        });
        ui.separator();
    }
    ui.strong("Encounters");
    if ui
        .button("Force a road encounter (what the road would draw)")
        .clicked()
    {
        debug(out, DebugCommand::ForceEncounter { mob: None });
    }
    let chosen = menu
        .mob
        .as_ref()
        .and_then(|id| mobs().get(id))
        .map_or("pick a beast".to_string(), |def| def.name.clone());
    egui::ComboBox::from_id_salt("dev_mob")
        .selected_text(chosen)
        .show_ui(ui, |ui| {
            for (id, def) in mobs() {
                ui.selectable_value(
                    &mut menu.mob,
                    Some(id.clone()),
                    format!(
                        "{} ({}{})",
                        def.name,
                        if def.hostile { "hostile" } else { "wary" },
                        if def.huntable() { ", huntable" } else { "" }
                    ),
                );
            }
        });
    if let Some(def) = menu.mob.as_ref().and_then(|id| mobs().get(id)) {
        let (fewest, most) = def.group;
        ui.horizontal(|ui| {
            ui.label("How many");
            ui.add(egui::DragValue::new(&mut menu.mob_count).range(fewest.max(1)..=most.max(1)));
        });
        ui.horizontal_wrapped(|ui| {
            if def.meetable() && ui.button("Meet them").clicked() {
                out.push(Command::MeetMobs {
                    mob: def.id.clone(),
                    count: menu.mob_count,
                });
            }
            if ui.button("Encounter").clicked() {
                debug(
                    out,
                    DebugCommand::ForceEncounter {
                        mob: Some(def.id.clone()),
                    },
                );
            }
            if def.huntable() && ui.button("Hunt").clicked() {
                out.push(Command::Hunt {
                    mob: def.id.clone(),
                    count: None,
                });
            }
        });
    }
    ui.separator();
    ui.strong("People nearby");
    let nearby = world.nearby_npcs();
    if nearby.is_empty() {
        ui.label("Nobody. Teleport someone in from the People tab.");
    }
    for id in nearby {
        let Some(person) = world.person(id) else {
            continue;
        };
        ui.horizontal(|ui| {
            ui.label(&person.name);
            if ui.small_button("Talk").clicked() {
                out.push(Command::Interact { person: id });
            }
            if ui.small_button("Attack").clicked() {
                out.push(Command::BeginFight { person: id });
            }
        });
    }
    if !world.haunts.is_empty() {
        ui.separator();
        ui.strong("Haunts");
        for haunt in &world.haunts {
            ui.horizontal(|ui| {
                ui.label(format!("{haunt:?}"));
                if ui.small_button("Lift").clicked() {
                    out.push(Command::LiftHaunt {
                        spirit: haunt.spirit,
                    });
                }
            });
        }
    }
}
