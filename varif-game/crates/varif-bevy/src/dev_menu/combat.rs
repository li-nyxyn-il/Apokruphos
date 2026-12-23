//! DEBUG: the dev menu's combat tab.

use bevy::prelude::*;
use bevy_egui::egui;
use varif_core::mob::mobs;
use varif_core::{CaptorKind, Command, DebugCommand, World};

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
    let road = world.journey.is_some();
    let robbers = egui::Button::new("Robbers stop the party (on a road)");
    if ui.add_enabled(road, robbers).clicked() {
        debug(out, DebugCommand::MeetRobbers);
    }
    let mut on = world.perilous_roads;
    if ui
        .checkbox(&mut on, "Perilous roads (robbers and guards may kill)")
        .changed()
    {
        debug(out, DebugCommand::SetPerilousRoads { on });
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
    ui.separator();
    ui.strong("Captivity");
    if world.is_held() {
        ui.horizontal_wrapped(|ui| {
            for option in world.captive_page().into_iter().flat_map(|p| p.choices) {
                let open = option.why_not.is_none();
                let button = egui::Button::new(&option.label);
                if ui.add_enabled(open, button).clicked() {
                    out.push(option.command);
                }
            }
            if ui.button("Let the party go").clicked() {
                debug(out, DebugCommand::LetGo);
            }
        });
    } else {
        ui.checkbox(&mut menu.one_gets_away, "One companion gets away");
        ui.horizontal_wrapped(|ui| {
            ui.label("Take the party captive:");
            for kind in CaptorKind::ALL {
                if ui.button(kind.name()).clicked() {
                    let party = world.followers().filter(|p| p.in_party && !p.dead);
                    let first = party.map(|p| &p.key).next();
                    let away = first.and_then(|key| world.person_by_key(key));
                    let captor = world
                        .nearby_npcs()
                        .into_iter()
                        .find(|id| world.person(*id).is_some_and(|p| !p.in_party));
                    let capture = DebugCommand::Capture {
                        kind,
                        by: captor,
                        away: away.filter(|_| menu.one_gets_away).into_iter().collect(),
                    };
                    debug(out, capture);
                }
            }
        });
        ui.label("Whoever stands nearby holds them; with nobody near, nameless robbers.");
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
