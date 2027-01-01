//! The town tool's part of the left panel: the towns, the building and what is picked.

use super::*;

impl TownTool {
    /// The tool's part of the left panel. Returns where to look, and how wide.
    pub fn panel(
        &mut self,
        ui: &mut egui::Ui,
        world: &mut WorldMode,
        session: &Session,
        status: &mut String,
        actions: &mut Vec<WorldAction>,
    ) -> Option<(DVec2, f64)> {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Undo").clicked() {
                self.held = None;
                actions.push(WorldAction::Undo);
            }
            if ui.button("Redo").clicked() {
                actions.push(WorldAction::Redo);
            }
            let save = egui::Button::new("Save towns");
            if ui.add_enabled(world.doc.is_dirty(), save).clicked() {
                actions.push(WorldAction::Save);
            }
        });
        let name = self.grid(world).map(|(_, place)| place.name.clone());
        let Some(name) = name else {
            return self.towns(ui, world, session);
        };
        ui.horizontal(|ui| {
            ui.strong(name);
            if ui.small_button("Other towns").clicked() {
                self.work_on(None);
            }
        });
        self.town.as_ref()?;
        ui.horizontal_wrapped(|ui| {
            for (job, label) in JOBS {
                if ui.selectable_label(self.job == job, label).clicked() {
                    self.put_down();
                    self.job = job;
                }
            }
        });
        match self.job {
            Job::Pick => self.about_picked(ui, world, session, status, actions),
            Job::Build => self.about_building(ui, world),
            Job::Street => {
                metres_slider(ui, &mut self.street, 1..=20, "Width");
                ui.weak(
                    "Click along the street, and double-click or press Enter to lay it. \
                     Backspace takes back a point.",
                );
            }
            Job::Wall => {
                metres_slider(ui, &mut self.wall, 1..=8, "Thickness");
                ui.weak(
                    "Click along the wall, and double-click or press Enter to build it. \
                     It leaves a way through at each gate.",
                );
            }
            Job::Ground => {
                ui.horizontal_wrapped(|ui| {
                    for (label, lay) in GROUNDS {
                        ui.selectable_value(&mut self.lay, lay, label);
                    }
                });
                metres_slider(ui, &mut self.brush, 1..=40, "Brush");
                ui.weak(match self.lay {
                    Lay::Stairs => "Stairs join the ground above a step to the ground below it.",
                    Lay::Mark(LOT) => "Lots fill themselves with small streets and houses.",
                    _ => "Drag to lay it. Buildings stay as they are.",
                });
            }
            Job::Site => {
                site_kinds(ui, &mut self.site);
                ui.weak(
                    "Click where it stands: a gate in the town's edge or wall, \
                     and others at the door people go in by.",
                );
            }
        }
        None
    }

    /// The towns there are, and those that could be.
    pub(super) fn towns(
        &mut self,
        ui: &mut egui::Ui,
        world: &WorldMode,
        session: &Session,
    ) -> Option<(DVec2, f64)> {
        let marks = place_marks(world, session);
        let mut go = None;
        if self.founding.is_some() {
            ui.label("Click the ground where the middle of the town is to be.");
            if ui.button("Never mind").clicked() {
                self.founding = None;
            }
            return None;
        }
        ui.label("Click a town to build in it, or pick one:");
        ui.horizontal_wrapped(|ui| {
            for mark in marks.iter().filter(|mark| mark.built) {
                if ui.button(&mark.name).clicked() {
                    self.work_on(Some(mark.key.clone()));
                    go = Some((mark.point, mark.across));
                }
            }
        });
        ui.label("Or found one:");
        ui.horizontal(|ui| {
            let name = egui::TextEdit::singleline(&mut self.new_name).hint_text("a new place");
            ui.add(name.desired_width(120.0));
            let named = !self.new_name.trim().is_empty();
            if ui
                .add_enabled(named, egui::Button::new("Found it"))
                .clicked()
            {
                self.founding = Some(Founding::New);
            }
        });
        egui::CollapsingHeader::new("Places with no town yet").show(ui, |ui| {
            for mark in marks.iter().filter(|mark| !mark.built) {
                if ui.button(&mark.name).clicked() {
                    self.founding = Some(Founding::At(mark.key.clone()));
                    go = Some((mark.point, mark.across));
                }
            }
        });
        go
    }

    pub(super) fn about_building(&mut self, ui: &mut egui::Ui, world: &WorldMode) {
        let Some((grid, place)) = self.grid(world) else {
            return;
        };
        let mut known: Vec<Building> = Vec::new();
        for building in grid.buildings.values() {
            if known.iter().all(|other| other.label != building.label) {
                known.push(building.clone());
            }
        }
        let started: Vec<_> = KINDS
            .iter()
            .map(|(kind, size, storeys)| (format!("{} {kind}", place.name), *size, *storeys))
            .collect();
        if self.what.label.is_empty() {
            (self.what.label, self.size) = (started[0].0.clone(), started[0].1);
        }
        egui::ComboBox::from_label("Kind")
            .selected_text(&self.what.label)
            .show_ui(ui, |ui| {
                for (label, size, storeys) in &started {
                    let on = self.what.label == *label;
                    if ui.selectable_label(on, label).clicked() {
                        self.what = Building {
                            label: label.clone(),
                            storeys: Some(*storeys),
                        };
                        (self.size, self.copied) = (*size, None);
                    }
                }
                for building in known {
                    if started.iter().any(|(label, ..)| *label == building.label) {
                        continue;
                    }
                    let on = self.what.label == building.label;
                    if ui.selectable_label(on, &building.label).clicked() {
                        (self.what, self.copied) = (building, None);
                    }
                }
            });
        ui.horizontal(|ui| {
            ui.label("Called");
            ui.text_edit_singleline(&mut self.what.label);
        });
        if self.copied.is_some() {
            ui.horizontal(|ui| {
                ui.label("The shape of the one copied.");
                if ui.small_button("Plain").clicked() {
                    self.copied = None;
                }
            });
        } else {
            metres_slider(ui, &mut self.size.0, 2..=60, "Wide");
            metres_slider(ui, &mut self.size.1, 2..=60, "Deep");
            ui.add(
                egui::Slider::new(&mut self.turn, 0..=345)
                    .step_by(f64::from(TURN))
                    .suffix("\u{b0}")
                    .text("Turned"),
            );
        }
        storeys_slider(ui, &mut self.what.storeys);
        ui.weak("Click to put it up. R turns it. The town grows to hold it.");
    }

    pub(super) fn about_picked(
        &mut self,
        ui: &mut egui::Ui,
        world: &mut WorldMode,
        session: &Session,
        status: &mut String,
        actions: &mut Vec<WorldAction>,
    ) {
        match self.picked.clone() {
            None => {
                ui.weak(
                    "Drag a building, a gate or a site to move it, or an edge of the town \
                     to make it bigger or smaller. Click one to change it.",
                );
            }
            Some(Picked::Building(cell)) => {
                let found = self
                    .grid(world)
                    .and_then(|(grid, _)| building_on(grid, cell));
                let Some((cells, what)) = found else {
                    // Gone with an undo.
                    self.picked = None;
                    return;
                };
                ui.label(format!("{}, {} m\u{b2}", what.label, cells.len() * 4));
                let mut after = what.clone();
                // Kept while it is typed, and put up again once it is done.
                let id = ui.id().with(("label", cell.x, cell.y));
                let mut label = ui
                    .data(|data| data.get_temp::<String>(id))
                    .unwrap_or(what.label.clone());
                let field = ui
                    .horizontal(|ui| {
                        ui.label("Called");
                        ui.text_edit_singleline(&mut label)
                    })
                    .inner;
                if field.lost_focus() {
                    ui.data_mut(|data| data.remove::<String>(id));
                    after.label = label;
                } else if field.has_focus() {
                    ui.data_mut(|data| data.insert_temp(id, label));
                }
                storeys_slider(ui, &mut after.storeys);
                if after != what {
                    self.change_building(world, session, status, |cells, _| (cells.clone(), after));
                }
                ui.horizontal(|ui| {
                    if ui.button("Turn (R)").clicked() {
                        self.turn_it(world, session, status);
                    }
                    if ui.button("Copy").clicked() {
                        let middle = middle_of(&cells).unwrap_or(cell);
                        self.put_down();
                        self.copied = Some(moved(&cells, (-middle.x, -middle.y)));
                        (self.what, self.job) = (what, Job::Build);
                    }
                    if ui.button("Take down").clicked() {
                        self.take_down(world, session, status, actions);
                    }
                });
            }
            Some(Picked::Site(key)) => {
                let index = self.town.as_ref().and_then(|town| town_at(world, town));
                let Some((_, index)) = index else { return };
                let sites = &world.doc.world().places[index].sites;
                let Some(at) = sites.iter().position(|site| site.key == key) else {
                    self.picked = None;
                    return;
                };
                let mut site = sites[at].clone();
                ui.horizontal(|ui| {
                    ui.label("Name");
                    let field = ui.text_edit_singleline(&mut site.name);
                    if field.gained_focus() {
                        world.doc.begin_typing();
                    }
                    if field.lost_focus() {
                        world.doc.end_typing();
                    }
                });
                site_kinds(ui, &mut site.kind);
                if let Err(message) = world.doc.set_site(index, at, site, &[]) {
                    *status = message;
                }
                if ui.button("Take away").clicked() {
                    self.take_down(world, session, status, actions);
                }
            }
        }
    }
}

/// A slider for a length in cells, shown in metres.
pub(super) fn metres_slider(
    ui: &mut egui::Ui,
    cells: &mut i32,
    range: std::ops::RangeInclusive<i32>,
    label: &str,
) {
    let metre = CELL as i32;
    let mut metres = *cells * metre;
    let range = range.start() * metre..=range.end() * metre;
    ui.add(
        egui::Slider::new(&mut metres, range)
            .step_by(CELL)
            .suffix(" m")
            .text(label),
    );
    *cells = metres / metre;
}

pub(super) fn storeys_slider(ui: &mut egui::Ui, storeys: &mut Option<u32>) {
    // With none given a building has one or two, as the game's houses do.
    let mut count = storeys.unwrap_or(2);
    let slider = ui.add(egui::Slider::new(&mut count, 1..=20).text("Storeys"));
    if slider.changed() {
        *storeys = Some(count);
    }
}

pub(super) fn site_kinds(ui: &mut egui::Ui, kind: &mut SiteKind) {
    egui::ComboBox::from_label("Kind")
        .selected_text(site_kind_name(*kind))
        .show_ui(ui, |ui| {
            for one in SITE_KINDS {
                ui.selectable_value(kind, one, site_kind_name(one));
            }
        });
}
