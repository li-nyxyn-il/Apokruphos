//! DEBUG: the dev menu's travel tab.

use bevy::prelude::*;
use bevy_egui::egui;
use varif_core::knowledge::{Knowledge, MapCell};
use varif_core::space::{MAP_HEIGHT, MAP_WIDTH};
use varif_core::{Command, DebugCommand, PlaceId, SiteId, TravelMode, World};

use super::{debug, DevMenu};

pub(super) fn travel_tab(
    ui: &mut egui::Ui,
    menu: &mut DevMenu,
    world: &World,
    out: &mut Vec<Command>,
) {
    ui.strong("Go to a place");
    ui.horizontal(|ui| {
        ui.label("Find");
        ui.text_edit_singleline(&mut menu.place_filter);
    });
    let filter = menu.place_filter.to_lowercase();
    egui::ScrollArea::vertical()
        .id_salt("dev_places")
        .max_height(160.0)
        .show(ui, |ui| {
            for (i, place) in world.places.iter().enumerate() {
                if !filter.is_empty()
                    && !place.name.to_lowercase().contains(&filter)
                    && !place.key.contains(&filter)
                {
                    continue;
                }
                let id = PlaceId(i as u32);
                let here = if id == world.party_at { " (here)" } else { "" };
                if ui
                    .selectable_label(menu.place == Some(id), format!("{}{here}", place.name))
                    .clicked()
                {
                    menu.place = Some(id);
                    menu.site = None;
                }
            }
        });
    if let Some(place) = menu.place.and_then(|id| world.place(id)) {
        if !place.sites.is_empty() {
            egui::ComboBox::from_label("Site")
                .selected_text(
                    menu.site
                        .and_then(|s| place.site(s))
                        .map_or("its gate".to_string(), |s| s.name.clone()),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut menu.site, None, "its gate");
                    for (i, site) in place.sites.iter().enumerate() {
                        ui.selectable_value(
                            &mut menu.site,
                            Some(SiteId(i as u32)),
                            format!("{} ({:?})", site.name, site.kind),
                        );
                    }
                });
        }
        if ui.button(format!("Teleport to {}", place.name)).clicked() {
            debug(
                out,
                DebugCommand::Teleport {
                    place: menu.place.unwrap_or(world.party_at),
                    site: menu.site,
                },
            );
        }
    }
    if let Some(grid) = world.place(world.party_at).and_then(|p| p.grid.as_ref()) {
        ui.separator();
        ui.strong("Stand on a town cell");
        ui.horizontal(|ui| {
            ui.label("x");
            ui.add(
                egui::DragValue::new(&mut menu.cell.0).range(0..=grid.width().saturating_sub(1)),
            );
            ui.label("y");
            ui.add(
                egui::DragValue::new(&mut menu.cell.1).range(0..=grid.depth().saturating_sub(1)),
            );
            if ui.button("Go").clicked() {
                debug(out, DebugCommand::TeleportCell { cell: menu.cell });
            }
        });
    }
    ui.separator();
    ui.strong("Travel mode");
    ui.horizontal(|ui| {
        for mode in [TravelMode::OnFoot, TravelMode::Horse, TravelMode::Caravan] {
            if ui
                .selectable_label(world.travel_mode == mode, format!("{mode:?}"))
                .clicked()
            {
                debug(out, DebugCommand::SetTravelMode { mode });
            }
        }
    });
    ui.horizontal(|ui| {
        if ui.button("Make camp").clicked() {
            out.push(Command::MakeCamp);
        }
        if ui.button("Pack up").clicked() {
            out.push(Command::PackUp);
        }
        if ui.button("Rest").clicked() {
            out.push(Command::Rest);
        }
        if ui.button("Sleep (inn)").clicked() {
            out.push(Command::Sleep);
        }
    });
    ui.separator();
    ui.strong("The map");
    if ui.button("Reveal the whole map").clicked() {
        out.push(Command::Reveal {
            knowledge: Knowledge::Area {
                from: MapCell::new(0, 0),
                to: MapCell::new(MAP_WIDTH as i32 - 1, MAP_HEIGHT as i32 - 1),
            },
        });
    }
    if ui.button("Reveal every crossing").clicked() {
        for crossing in &world.crossings {
            if !world.known.knows_crossing(&crossing.key) {
                out.push(Command::Reveal {
                    knowledge: Knowledge::Crossing(crossing.key.clone()),
                });
            }
        }
    }
}
