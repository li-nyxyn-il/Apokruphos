//! DEBUG: the dev menu's world tab.

use bevy::prelude::*;
use bevy_egui::egui;
use varif_core::{
    text_book, Beyond, Command, CrossingState, DebugCommand, FactionId, SkyState, Tone, Tongue,
    World, CHOSEN, FORSAKEN, MAX_TALE_SIZE,
};

use super::{debug, DevMenu};

pub(super) fn world_tab(
    ui: &mut egui::Ui,
    menu: &mut DevMenu,
    world: &World,
    out: &mut Vec<Command>,
) {
    ui.strong("Tales of the player");
    ui.horizontal_wrapped(|ui| {
        let here = world.mythos_at(world.party_at);
        ui.label(format!(
            "level {} here, {} in all",
            here.level,
            world.mythos().level
        ));
        for tone in Tone::ALL {
            for size in 1..=MAX_TALE_SIZE {
                if ui.button(format!("{} {size}", tone.name())).clicked() {
                    debug(out, DebugCommand::StartTale { tone, size });
                }
            }
        }
        if ui.button("Forget all").clicked() {
            debug(out, DebugCommand::ForgetTales);
        }
    });
    ui.strong("Standing with the Beyonds");
    ui.horizontal_wrapped(|ui| {
        for beyond in Beyond::ALL {
            let mut standing = world.favor.standing(beyond);
            ui.label(beyond.name());
            let value = egui::DragValue::new(&mut standing).range(FORSAKEN..=CHOSEN);
            if ui.add(value).changed() {
                debug(out, DebugCommand::SetFavor { beyond, standing });
            }
        }
    });
    ui.strong("Find an Apokruphal teaching");
    ui.horizontal_wrapped(|ui| {
        for beyond in Beyond::ALL {
            let found = world.favor.paths.contains_key(&beyond);
            if ui
                .add_enabled(!found, egui::Button::new(beyond.name()))
                .clicked()
            {
                debug(out, DebugCommand::FindTeaching { beyond });
            }
        }
    });
    ui.strong("Find a text");
    ui.horizontal_wrapped(|ui| {
        for text in &text_book().texts {
            let found = world.library.held.contains(&text.key);
            let button = egui::Button::new(&text.key);
            if ui.add_enabled(!found, button).clicked() {
                let text = text.key.clone();
                debug(out, DebugCommand::FindText { text });
            }
        }
    });
    ui.strong("Do the Scholar's task of a tongue");
    ui.horizontal_wrapped(|ui| {
        for tongue in Tongue::ALL {
            let done = world.library.tasks.contains(&tongue);
            let button = egui::Button::new(tongue.name());
            if ui.add_enabled(!done, button).clicked() {
                debug(out, DebugCommand::ScholarTask { tongue });
            }
        }
    });
    ui.strong("Weather");
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(world.weather_override.is_none(), "as drawn")
            .clicked()
        {
            debug(out, DebugCommand::SetWeather { sky: None });
        }
        for sky in SkyState::ALL {
            if ui
                .selectable_label(world.weather_override == Some(sky), format!("{sky:?}"))
                .clicked()
            {
                debug(out, DebugCommand::SetWeather { sky: Some(sky) });
            }
        }
    });
    ui.separator();
    ui.strong(format!("Flags ({})", world.flags.len()));
    ui.horizontal(|ui| {
        ui.text_edit_singleline(&mut menu.new_flag);
        if ui.button("Set").clicked() && !menu.new_flag.trim().is_empty() {
            debug(
                out,
                DebugCommand::SetFlag {
                    flag: menu.new_flag.trim().to_string(),
                    on: true,
                },
            );
            menu.new_flag.clear();
        }
    });
    ui.horizontal_wrapped(|ui| {
        for flag in &world.flags {
            if ui.small_button(format!("{flag} x")).clicked() {
                debug(
                    out,
                    DebugCommand::SetFlag {
                        flag: flag.clone(),
                        on: false,
                    },
                );
            }
        }
    });
    ui.separator();
    ui.strong("Factions toward the player (100 is friendliest)");
    for faction in world.factions.iter().filter(|f| f.id != FactionId::PLAYER) {
        let mut value = world.hostility.get(&faction.id, &FactionId::PLAYER);
        ui.horizontal(|ui| {
            if ui
                .add(
                    egui::Slider::new(
                        &mut value,
                        varif_core::MIN_HOSTILITY..=varif_core::MAX_HOSTILITY,
                    )
                    .text(&faction.name),
                )
                .drag_stopped()
            {
                out.push(Command::SetHostility {
                    from: faction.id.clone(),
                    toward: FactionId::PLAYER,
                    index: value,
                });
            }
        });
    }
    ui.separator();
    let open = world
        .crimes
        .iter()
        .filter(|c| c.status == varif_core::CrimeStatus::Open)
        .count();
    ui.horizontal(|ui| {
        ui.strong(format!(
            "Crimes: {} recorded, {open} open",
            world.crimes.len()
        ));
        if open > 0 && ui.button("Pardon all").clicked() {
            debug(out, DebugCommand::PardonAllCrimes);
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Commit here:");
        let mut nearby = world.nearby_npcs().into_iter();
        let victim = nearby.find(|id| world.person(*id).is_some_and(|p| !p.in_party));
        for kind in ["trespass", "theft", "assault", "murder"] {
            if let (true, Some(offender)) = (ui.button(kind).clicked(), world.player_id()) {
                out.push(Command::RecordCrime(varif_core::CrimeReport {
                    kind: kind.to_string(),
                    offender,
                    victim,
                    place: Some(world.party_at),
                }));
            }
        }
        let wanted = world.is_wanted_at(world.party_at);
        let stop = egui::Button::new("Meet the guards at the gate");
        if ui.add_enabled(wanted, stop).clicked() {
            debug(out, DebugCommand::MeetGuards);
        }
    });
    if !world.crossings.is_empty() {
        ui.separator();
        egui::CollapsingHeader::new(format!("Crossings ({})", world.crossings.len()))
            .id_salt("dev_crossings")
            .show(ui, |ui| {
                for crossing in &world.crossings {
                    ui.horizontal(|ui| {
                        ui.label(format!("{} ({:?})", crossing.name, crossing.state));
                        for state in [
                            CrossingState::Intact,
                            CrossingState::Damaged,
                            CrossingState::Destroyed,
                            CrossingState::Closed,
                        ] {
                            if crossing.state != state
                                && ui.small_button(format!("{state:?}")).clicked()
                            {
                                out.push(Command::SetCrossingState {
                                    crossing: crossing.key.clone(),
                                    state,
                                });
                            }
                        }
                    });
                }
            });
    }
}
