//! DEBUG: the dev menu's people tab.

use bevy::prelude::*;
use bevy_egui::egui;
use varif_core::combat::Severity;
use varif_core::{
    mobs, Character, Command, DebugCommand, Person, PersonId, Skill, Stat, Tongue, World, MAX_RANK,
    SCHOLAR,
};

use super::{debug, DevMenu};
use crate::reason_combo::reason_combo;

/// The most hands, and guards, the menu puts under one person.
const MOST_HIRED: u32 = 1000;

/// The person picker shared by the people and items tabs: party first,
/// then everyone with a sheet.
pub(super) fn pick_person(ui: &mut egui::Ui, menu: &mut DevMenu, world: &World) {
    if menu.person.is_none() {
        menu.person = world.player_id();
    }
    ui.horizontal(|ui| {
        ui.label("Find");
        ui.text_edit_singleline(&mut menu.person_filter);
    });
    let filter = menu.person_filter.to_lowercase();
    let mut order: Vec<usize> = (0..world.people.len())
        .filter(|&i| world.people[i].sheet.is_some())
        .collect();
    order.sort_by_key(|&i| (!world.people[i].in_party, i));
    egui::ScrollArea::vertical()
        .id_salt("dev_people")
        .max_height(130.0)
        .show(ui, |ui| {
            for i in order {
                let person = &world.people[i];
                if !filter.is_empty() && !person.name.to_lowercase().contains(&filter) {
                    continue;
                }
                let id = PersonId(i as u32);
                let mut tags = Vec::new();
                if person.is_player() {
                    tags.push("player");
                } else if person.in_party {
                    tags.push("party");
                } else if person.captive.is_some() {
                    tags.push("captive");
                }
                if person.dead {
                    tags.push("dead");
                }
                let tags = if tags.is_empty() {
                    format!(" - {}", world.place_name(person.at))
                } else {
                    format!(" [{}]", tags.join(", "))
                };
                if ui
                    .selectable_label(
                        menu.person == Some(id),
                        format!("{} ({}){tags}", person.name, person.title),
                    )
                    .clicked()
                {
                    menu.person = Some(id);
                }
            }
        });
}

pub(super) fn people_tab(
    ui: &mut egui::Ui,
    menu: &mut DevMenu,
    world: &World,
    out: &mut Vec<Command>,
) {
    if ui.button("Heal the whole party").clicked() {
        debug(out, DebugCommand::Heal { person: None });
    }
    ui.separator();
    pick_person(ui, menu, world);
    let Some(id) = menu.person else {
        return;
    };
    let Some(person) = world.person(id) else {
        return;
    };
    let Some(sheet) = &person.sheet else {
        return;
    };
    ui.separator();
    ui.strong(&person.name);
    ui.label(format!(
        "max health {}, vitality {}, willpower {}, fortitude {}",
        sheet.max_health(),
        sheet.vitality(),
        sheet.willpower(),
        sheet.fortitude()
    ));
    if let Some(idle) = world.idle_of(id) {
        ui.label(format!("now idling: {} ({})", idle.name, idle.key));
    }
    stat_rows(ui, menu, id, sheet, out);
    spirit_rows(ui, id, person, sheet, out);
    growth_rows(ui, id, sheet, out);
    if !person.is_player() {
        npc_rows(ui, world, id, person, sheet, out);
    }
}

/// The stats, typed in and set, and the row that heals or wounds them.
fn stat_rows(
    ui: &mut egui::Ui,
    menu: &mut DevMenu,
    id: PersonId,
    sheet: &Character,
    out: &mut Vec<Command>,
) {
    // The typed values follow the sheet until the person changes.
    let live: Vec<u32> = Stat::ALL.iter().map(|s| s.get(sheet)).collect();
    if menu.stats_of != Some(id) || menu.stats.len() != live.len() {
        menu.stats = live.clone();
        menu.stats_of = Some(id);
    }
    egui::Grid::new("dev_stats").num_columns(3).show(ui, |ui| {
        for (i, stat) in Stat::ALL.iter().enumerate() {
            ui.label(stat.name());
            ui.add(egui::DragValue::new(&mut menu.stats[i]));
            if menu.stats[i] != live[i] {
                if ui.small_button("Set").clicked() {
                    debug(
                        out,
                        DebugCommand::SetStat {
                            person: id,
                            stat: *stat,
                            value: menu.stats[i],
                        },
                    );
                }
            } else {
                ui.label("");
            }
            ui.end_row();
        }
    });
    if ui.small_button("Reset typed values").clicked() {
        menu.stats = live;
    }
    ui.horizontal_wrapped(|ui| {
        if ui.button("Heal").clicked() {
            debug(out, DebugCommand::Heal { person: Some(id) });
        }
        for severity in [Severity::Light, Severity::Serious, Severity::Grave] {
            if ui.button(format!("+{severity:?} wound")).clicked() {
                debug(
                    out,
                    DebugCommand::AddWound {
                        person: id,
                        severity,
                    },
                );
            }
        }
    });
}

/// Wounds, the litany and spirit names, and reviving or killing the player.
fn spirit_rows(
    ui: &mut egui::Ui,
    id: PersonId,
    person: &Person,
    sheet: &Character,
    out: &mut Vec<Command>,
) {
    if !sheet.wounds.is_empty() {
        ui.label(format!(
            "Wounds: {}",
            sheet
                .wounds
                .iter()
                .map(|w| format!("{:?} ({} days)", w.severity, w.days_left))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    ui.horizontal_wrapped(|ui| {
        let mut on = sheet.litany;
        if ui.checkbox(&mut on, "Knows the litany").changed() {
            debug(out, DebugCommand::SetLitany { person: id, on });
        }
        for (mob, def) in mobs().iter().filter(|(_, def)| def.spirit.is_some()) {
            let mut on = sheet.spirit_names.contains(mob);
            let label = format!("Name of {}", def.name);
            if ui.checkbox(&mut on, label).changed() {
                debug(
                    out,
                    DebugCommand::SetSpiritName {
                        person: id,
                        mob: mob.clone(),
                        on,
                    },
                );
            }
        }
    });
    if person.is_player() && person.dead && ui.button("Revive").clicked() {
        debug(out, DebugCommand::Revive { person: id });
    }
    if person.is_player() && !person.dead && ui.button("Kill (shows the closing page)").clicked() {
        debug(out, DebugCommand::SlayPylgrym);
    }
}

/// Skills and tongues.
fn growth_rows(ui: &mut egui::Ui, id: PersonId, sheet: &Character, out: &mut Vec<Command>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("Skills ({} to spend)", sheet.skill_points()));
        for skill in Skill::ALL {
            let rank = sheet.skill(skill);
            let mut wanted = rank;
            ui.label(skill.name());
            ui.add(egui::DragValue::new(&mut wanted).range(0..=MAX_RANK));
            if wanted != rank {
                debug(
                    out,
                    DebugCommand::SetSkill {
                        person: id,
                        skill,
                        rank: wanted,
                    },
                );
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Tongues");
        for tongue in Tongue::ALL {
            let level = sheet.studied_level(tongue);
            let mut wanted = level;
            ui.label(tongue.name());
            ui.add(egui::DragValue::new(&mut wanted).range(0..=SCHOLAR));
            if wanted != level {
                debug(
                    out,
                    DebugCommand::SetTongue {
                        person: id,
                        tongue,
                        level: wanted,
                    },
                );
            }
        }
    });
}

/// What only an NPC has: attitude, spirits, bands, why they follow, and
/// the party, captive and kill buttons.
fn npc_rows(
    ui: &mut egui::Ui,
    world: &World,
    id: PersonId,
    person: &Person,
    sheet: &Character,
    out: &mut Vec<Command>,
) {
    ui.separator();
    if let Some(attitude) = sheet.role.attitude() {
        let mut value = attitude;
        ui.horizontal(|ui| {
            ui.label("Attitude to the player");
            if ui
                .add(egui::Slider::new(
                    &mut value,
                    varif_core::MIN_ATTITUDE..=varif_core::MAX_ATTITUDE,
                ))
                .drag_stopped()
            {
                out.push(Command::SetAttitude {
                    person: id,
                    index: value,
                });
            }
        });
    }
    if let Some(spirits) = world.spirits(id) {
        let mut value = spirits;
        ui.horizontal(|ui| {
            ui.label("Spirits");
            let slider = egui::Slider::new(&mut value, 0..=varif_core::MAX_SPIRITS);
            if ui.add(slider).drag_stopped() {
                let command = DebugCommand::SetSpirits {
                    person: id,
                    spirits: value,
                };
                debug(out, command);
            }
        });
    }
    if person.is_of_company() {
        let theirs = world.hired_bands.iter().find(|band| band.captain == id);
        let (mut hands, mut fighters) = theirs.map_or((0, 0), |b| (b.hands, b.fighters));
        ui.horizontal(|ui| {
            ui.label("Hired under them");
            let mut number = |value: &mut u32, name: &str| {
                let field = egui::DragValue::new(value).range(0..=MOST_HIRED);
                ui.add(field.update_while_editing(false).suffix(name))
                    .changed()
            };
            if number(&mut hands, " hands") | number(&mut fighters, " guards") {
                let command = DebugCommand::SetBand {
                    captain: id,
                    hands,
                    fighters,
                };
                debug(out, command);
            }
        });
    }
    // Their own road is offered to the place the party is in, or stays
    // as their file has it.
    let mut reason = person.follows_for.clone();
    ui.horizontal(|ui| {
        ui.label("Follows for");
        reason_combo(ui, &mut reason, || {
            let here = world.place(world.party_at);
            here.map_or_else(String::new, |place| place.key.clone())
        });
    });
    if reason != person.follows_for {
        debug(out, DebugCommand::SetReason { person: id, reason });
    }
    if world.spirits(id).is_some() {
        ui.menu_button("Do before them", |ui| {
            for act in varif_core::Act::ALL {
                if ui.button(act.name()).clicked() {
                    debug(out, DebugCommand::ShowAct { act, to: id });
                    ui.close();
                }
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        let fights = !person.noncombatant;
        let label = if fights { "Never fights" } else { "Fights" };
        if !person.is_player() && ui.button(label).clicked() {
            debug(
                out,
                DebugCommand::SetFights {
                    person: id,
                    fights: !fights,
                },
            );
        }
        if person.in_party {
            if ui.button("Leave the party").clicked() {
                debug(out, DebugCommand::LeaveParty { person: id });
            }
        } else if !person.dead && ui.button("Join the party").clicked() {
            debug(out, DebugCommand::JoinParty { person: id });
        }
        if !person.in_party && ui.button("Take captive").clicked() {
            debug(out, DebugCommand::TakeCaptive { person: id });
        }
        let sellable = !person.in_party && !person.dead && person.sold.is_none();
        if sellable && ui.button("Sell to a slaver").clicked() {
            debug(out, DebugCommand::Sell { person: id });
        }
        if person.dead {
            if ui.button("Revive").clicked() {
                debug(out, DebugCommand::Revive { person: id });
            }
            if ui.button("Leave their body here").clicked() {
                debug(out, DebugCommand::LeaveBody { person: id });
            }
        } else if ui
            .add_enabled(!world.is_essential(id), egui::Button::new("Kill"))
            .on_disabled_hover_text(varif_core::NOT_BY_YOU)
            .clicked()
        {
            out.push(Command::Kill {
                person: id,
                by: None,
            });
        }
        let mut essential = world.is_essential(id);
        if ui
            .checkbox(&mut essential, "Nobody may kill them")
            .changed()
        {
            let on = essential;
            debug(out, DebugCommand::SetEssential { person: id, on });
        }
        if ui.button("Talk").clicked() {
            out.push(Command::Interact { person: id });
        }
        if ui.button("Attack").clicked() {
            out.push(Command::BeginFight { person: id });
        }
    });
    ui.label(
        egui::RichText::new("Talk and Attack need them nearby: Join or Teleport first.").small(),
    );
}
