//! The forms for editing a place, a site, a road and a region.

use super::*;

/// A text field for a list of words between commas. Gives the new list
/// when it changed.
pub(super) fn list_field(
    ui: &mut egui::Ui,
    drafts: &mut HashMap<egui::Id, String>,
    id: egui::Id,
    items: &[String],
    typing: &mut Typing,
) -> Option<Vec<String>> {
    let mut text = drafts.get(&id).cloned().unwrap_or_else(|| items.join(", "));
    let response = ui.add(
        egui::TextEdit::singleline(&mut text)
            .id(id)
            .hint_text("between commas"),
    );
    typing.track(&response);
    let changed = response.changed().then(|| {
        text.split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(str::to_string)
            .collect()
    });
    if response.has_focus() {
        drafts.insert(id, text);
    } else {
        drafts.remove(&id);
    }
    changed
}

/// A key field, or the key as plain text with what names it when something
/// does, since such a key cannot change.
pub(super) fn key_field(
    ui: &mut egui::Ui,
    key: &mut String,
    users: &[String],
    typing: &mut Typing,
) {
    ui.horizontal(|ui| {
        ui.label("Key");
        if users.is_empty() {
            typing.track(&ui.text_edit_singleline(key));
        } else {
            ui.monospace(key.as_str());
            ui.weak(format!("named by {}", users.len()))
                .on_hover_text(users.join("\n"));
        }
    });
}

pub(super) fn notes_field(ui: &mut egui::Ui, notes: &mut String, typing: &mut Typing) {
    ui.label("Notes");
    typing.track(
        &ui.add(
            egui::TextEdit::multiline(notes)
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        ),
    );
}

pub(super) fn place_form(
    ui: &mut egui::Ui,
    world: &mut WorldMode,
    people: &[PersonFile],
    status: &mut String,
    typing: &mut Typing,
    actions: &mut Vec<WorldAction>,
) {
    let Some(at) = world.place else {
        ui.label("Pick a place from the list, or add a New one.");
        return;
    };
    let before = world.doc.world().places[at].clone();
    let mut after = before.clone();
    let users = world.doc.place_users(&before.key, people);
    let regions: Vec<(String, String)> = world
        .doc
        .world()
        .regions
        .iter()
        .map(|region| (region.key.key().to_string(), region.name.clone()))
        .collect();

    key_field(ui, &mut after.key, &users, typing);
    ui.horizontal(|ui| {
        ui.label("Name");
        typing.track(&ui.text_edit_singleline(&mut after.name));
    });
    ui.horizontal(|ui| {
        ui.label("Kind");
        enum_combo(
            ui,
            "place_kind",
            &mut after.kind,
            &PLACE_KINDS,
            place_kind_name,
        );
    });
    ui.horizontal(|ui| {
        ui.label("Region");
        let shown = before.region.as_ref().map(|r| r.key().to_string());
        let mut region = shown.clone();
        key_combo(ui, "place_region", &mut region, &regions);
        if region != shown {
            after.region = region.map(RegionId::new);
        }
    });
    ui.horizontal(|ui| {
        ui.label("On the map");
        match world.doc.layout().get(&before.key) {
            Some((x, y)) => ui.monospace(format!("({x}, {y})")),
            None => ui.weak("not placed: drawn beside a neighbour"),
        };
        if ui.button("Show on map").clicked() {
            if let Some(spot) = world_map::spots(world)[at] {
                world.map.look_at(spot);
            }
            world.view = WorldView::Map;
        }
    });
    ui.horizontal(|ui| {
        ui.label("Town grid");
        match world.doc.town_of(&before.key) {
            Some(town) => {
                let grid = &world.doc.world().towns[town];
                ui.monospace(format!("{} × {}", grid.width(), grid.depth()));
                if ui.button("Paint the town grid").clicked() {
                    world.view = WorldView::Town;
                }
            }
            None if before.sites.is_empty() => {
                ui.weak("none: it has no sites to walk to");
            }
            None => {
                if ui.button("Make a town grid").clicked() {
                    match world.doc.new_town(at) {
                        Ok(_) => {
                            *status = format!(
                                "Made a town grid for {}. It is not saved yet.",
                                before.key
                            );
                            world.view = WorldView::Town;
                        }
                        Err(message) => *status = message,
                    }
                }
            }
        }
    });
    ui.checkbox(
        &mut after.unconnected,
        "Unconnected: no road is meant to reach it",
    );

    let mut has_temple = after.temple.is_some();
    if ui.checkbox(&mut has_temple, "Temple").changed() {
        after.temple = has_temple.then(|| Temple {
            krypt_of: String::new(),
            rite: None,
            nedia: Vec::new(),
            tongues: Vec::new(),
            ruined: false,
        });
    }
    if let Some(temple) = &mut after.temple {
        ui.indent("temple", |ui| {
            ui.horizontal(|ui| {
                ui.label("Krypt of");
                typing.track(&ui.text_edit_singleline(&mut temple.krypt_of));
            });
            ui.horizontal(|ui| {
                ui.label("Rite");
                let mut rite = temple.rite.clone().unwrap_or_default();
                typing.track(&ui.text_edit_singleline(&mut rite));
                temple.rite = (!rite.is_empty()).then_some(rite);
            });
            ui.horizontal(|ui| {
                ui.label("Nedia");
                let id = egui::Id::new(("temple_nedia", at));
                if let Some(nedia) = list_field(ui, &mut world.drafts, id, &temple.nedia, typing) {
                    temple.nedia = nedia;
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Teaches");
                for tongue in Tongue::ALL {
                    let mut taught = temple.tongues.contains(&tongue);
                    if ui.checkbox(&mut taught, tongue.name()).changed() {
                        if taught {
                            temple.tongues.push(tongue);
                        } else {
                            temple.tongues.retain(|other| *other != tongue);
                        }
                    }
                }
            });
            ui.checkbox(&mut temple.ruined, "Ruined");
        });
    }
    notes_field(ui, &mut after.notes, typing);

    if after != before {
        commit(typing, &mut world.doc, status, |doc| {
            doc.set_place(at, after, people)
        });
    }

    ui.separator();
    ui.horizontal(|ui| {
        ui.strong("Sites");
        if ui.button("Add site").clicked() {
            actions.push(WorldAction::NewSite(at));
        }
    });
    if before.sites.is_empty() {
        ui.weak("None: the party cannot walk about in it. A first site is its gate.");
    }
    for (index, site) in before.sites.iter().enumerate() {
        ui.push_id(("site", at, index), |ui| {
            site_row(ui, world, people, status, typing, actions, at, index, site);
        });
    }

    ui.separator();
    ui.horizontal(|ui| {
        ui.strong("Roads");
        if ui.button("New road from here").clicked() {
            actions.push(WorldAction::NewRoadFrom(at));
        }
    });
    let roads: Vec<(usize, String)> = world
        .doc
        .world()
        .roads
        .iter()
        .enumerate()
        .filter(|(_, road)| road.from == before.key || road.to == before.key)
        .map(|(index, road)| {
            let other = if road.from == before.key {
                &road.to
            } else {
                &road.from
            };
            (
                index,
                format!("to {other}, {} leagues", road.leagues.leagues()),
            )
        })
        .collect();
    if roads.is_empty() {
        ui.weak("No road reaches it.");
    }
    for (index, label) in roads {
        if ui.link(label).clicked() {
            actions.push(WorldAction::SelectRoad(index));
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn site_row(
    ui: &mut egui::Ui,
    world: &mut WorldMode,
    people: &[PersonFile],
    status: &mut String,
    typing: &mut Typing,
    actions: &mut Vec<WorldAction>,
    place: usize,
    index: usize,
    before: &Site,
) {
    let mut after = before.clone();
    let users = world.doc.site_users(place, &before.key, people);
    ui.horizontal_wrapped(|ui| {
        if users.is_empty() {
            ui.label("Key");
            typing.track(&ui.add(egui::TextEdit::singleline(&mut after.key).desired_width(90.0)));
        } else {
            ui.monospace(before.key.as_str())
                .on_hover_text(format!("Named by:\n{}", users.join("\n")));
        }
        ui.label("Name");
        typing.track(&ui.add(egui::TextEdit::singleline(&mut after.name).desired_width(160.0)));
        enum_combo(
            ui,
            ("site_kind", place, index),
            &mut after.kind,
            &SITE_KINDS,
            site_kind_name,
        );
        let delete = ui.add_enabled(users.is_empty(), egui::Button::new("Delete"));
        if delete
            .on_disabled_hover_text("Something names this site.")
            .clicked()
        {
            actions.push(WorldAction::DeleteSite(place, index));
        }
    });
    if after.kind == SiteKind::Gate {
        ui.horizontal(|ui| {
            ui.label("Faces the roads from");
            let id = egui::Id::new(("site_faces", place, index));
            if let Some(faces) = list_field(ui, &mut world.drafts, id, &after.faces, typing) {
                after.faces = faces;
            }
        });
    }
    if after != *before {
        commit(typing, &mut world.doc, status, |doc| {
            doc.set_site(place, index, after, people)
        });
    }
}

pub(super) fn road_form(
    ui: &mut egui::Ui,
    world: &mut WorldMode,
    status: &mut String,
    typing: &mut Typing,
) {
    let Some(at) = world.road else {
        ui.label("Pick a road from the list, or add a New one.");
        return;
    };
    let before = world.doc.world().roads[at].clone();
    let mut after = before.clone();
    let places: Vec<(String, String)> = world
        .doc
        .world()
        .places
        .iter()
        .map(|place| (place.key.clone(), place.name.clone()))
        .collect();

    for (label, end) in [("From", &mut after.from), ("To", &mut after.to)] {
        ui.horizontal(|ui| {
            ui.label(label);
            let mut chosen = Some(end.clone());
            key_combo(ui, ("road_end", label), &mut chosen, &places);
            if let Some(key) = chosen {
                *end = key;
            }
        });
    }
    ui.horizontal(|ui| {
        ui.label("Leagues");
        let mut leagues = before.leagues.leagues();
        let response = ui.add(
            egui::DragValue::new(&mut leagues)
                .speed(0.1)
                .range(0.0..=10_000.0)
                .max_decimals(2),
        );
        typing.track(&response);
        if response.changed() {
            if let Some(length) = Distance::from_leagues_f64(leagues) {
                after.leagues = length;
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label("Encounter chance");
        let response = ui.add(
            egui::DragValue::new(&mut after.encounter_chance)
                .range(0..=100)
                .suffix("%"),
        );
        typing.track(&response);
    });
    if !before.crossings.is_empty() {
        ui.weak(format!(
            "{} crossing(s) on it, kept as they are; edit them in roads.ron.",
            before.crossings.len()
        ));
    }
    notes_field(ui, &mut after.notes, typing);

    if after != before {
        commit(typing, &mut world.doc, status, |doc| {
            doc.set_road(at, after)
        });
    }
}

pub(super) fn region_form(
    ui: &mut egui::Ui,
    world: &mut WorldMode,
    status: &mut String,
    typing: &mut Typing,
) {
    let Some(at) = world.region else {
        ui.label("Pick a region from the list, or add a New one.");
        return;
    };
    let before: Region = world.doc.world().regions[at].clone();
    let users = world.doc.region_users(before.key.key());
    let mut key = before.key.key().to_string();
    let mut after = before.clone();
    key_field(ui, &mut key, &users, typing);
    if key != before.key.key() {
        after.key = RegionId::new(key);
    }
    ui.horizontal(|ui| {
        ui.label("Name");
        typing.track(&ui.text_edit_singleline(&mut after.name));
    });
    notes_field(ui, &mut after.notes, typing);
    if after != before {
        commit(typing, &mut world.doc, status, |doc| {
            doc.set_region(at, after)
        });
    }
    ui.separator();
    ui.strong("Places in it");
    if users.is_empty() {
        ui.weak("None.");
    }
    for user in users {
        ui.label(user);
    }
}
