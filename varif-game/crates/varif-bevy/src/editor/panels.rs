//! The editor window: its people panel, central panel and tab bar.

use super::*;

/// What a click in the people panel asks for. Collected while drawing and
/// carried out afterwards, so the drawing code does not mutate the list it
/// is walking.
pub(super) enum Action {
    Select(usize),
    New,
    Generate,
    Duplicate,
    AskDelete,
    ConfirmDelete,
    CancelDelete,
    Save,
}

pub(super) fn editor_ui(
    mut contexts: EguiContexts,
    mut state: ResMut<EditorState>,
    mut context: ResMut<EditorContext>,
    mut previews: ResMut<SpritePreviews>,
    server: Res<AssetServer>,
    images: Res<Assets<Image>>,
) -> Result {
    let egui_ctx = contexts.ctx_mut()?.clone();
    sprites::update_previews(&mut previews, &server, &images, |handle| {
        contexts.add_image(bevy_egui::EguiTextureHandle::Strong(handle))
    });
    let state = &mut *state;
    state.refresh_problems();
    state.refresh_faction_problems();
    if state.mode == Mode::World {
        state.refresh_world_problems();
    }
    if state.mode == Mode::Quests {
        state.refresh_quest_problems();
    }
    let places = if matches!(state.mode, Mode::Terrain | Mode::View) {
        state.open_terrain()
    } else {
        Vec::new()
    };

    let mut actions: Vec<Action> = Vec::new();
    let mut faction_actions: Vec<factions_mode::FactionAction> = Vec::new();
    let mut world_actions: Vec<world_mode::WorldAction> = Vec::new();
    let mut quest_actions: Vec<quests_mode::QuestAction> = Vec::new();
    let mut root = egui::Ui::new(
        egui_ctx.clone(),
        "editor_root".into(),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(egui_ctx.viewport_rect()),
    );

    egui::Panel::left("people_panel")
        .default_size(280.0)
        .show(&mut root, |ui| {
            if let Some(mode) = factions_mode::mode_switch(ui, state.mode) {
                state.set_mode(mode);
            }
            ui.separator();
            match state.mode {
                Mode::People => people_panel(ui, state, &mut actions),
                Mode::Factions => factions_mode::panel(ui, state, &mut faction_actions),
                Mode::World => world_mode::panel(ui, state, &mut world_actions),
                Mode::Quests => quests_mode::panel(ui, state, &mut quest_actions),
                Mode::View => world_view::panel(
                    ui,
                    &mut state.view,
                    &mut state.terrain,
                    &mut state.world,
                    &mut state.status,
                    &mut world_actions,
                ),
                Mode::Terrain => {
                    terrain_mode::panel(ui, &mut state.terrain, &places, &mut state.status)
                }
            }
        });
    egui::Panel::bottom("status_panel").show(&mut root, |ui| {
        ui.label(if state.status.is_empty() {
            "Ready."
        } else {
            &state.status
        });
    });
    egui::CentralPanel::default().show(&mut root, |ui| match state.mode {
        Mode::People => central_panel(ui, state, &context, &mut previews),
        Mode::Factions => factions_mode::central(ui, state, &mut faction_actions),
        Mode::World => world_mode::central(ui, state, &mut world_actions),
        Mode::Quests => quests_mode::central(ui, state, &context, &mut quest_actions),
        Mode::View => {
            world_view::central(
                ui,
                &mut state.view,
                &mut state.terrain,
                &mut state.world,
                &mut state.status,
                &mut world_actions,
            );
        }
        Mode::Terrain => terrain_mode::central(ui, &mut state.terrain),
    });

    if state.mode == Mode::World {
        ground_preview::world_window(&egui_ctx, &mut state.world);
    }
    if state.mode == Mode::Terrain {
        terrain_mode::preview_window(&egui_ctx, &mut state.terrain);
    }

    let generate_action = if state.mode == Mode::People {
        generate::window(&egui_ctx, &mut state.generate, &context)
    } else {
        None
    };

    if state.mode == Mode::People && state.confirm_delete {
        if let Some(index) = state.selected {
            let key = state.people[index].key.clone();
            egui::Window::new("Delete person")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(&egui_ctx, |ui| {
                    ui.label(format!(
                        "Delete {key}.ron from data/people/? {} is not touched.",
                        state.data_file
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Delete").clicked() {
                            actions.push(Action::ConfirmDelete);
                        }
                        if ui.button("Cancel").clicked() {
                            actions.push(Action::CancelDelete);
                        }
                    });
                });
        }
    }

    // A place with sites needs one named, so a new person stands at the
    // first place's first site.
    let (first_place, first_site) = context
        .places
        .first()
        .map(|(key, _, sites)| (key.clone(), sites.first().map(|(site, _)| site.clone())))
        .unwrap_or_default();
    if let Some(action) = generate_action {
        state.run_generate_action(action);
    }
    for action in faction_actions {
        state.run_faction_action(action, &mut context);
    }
    for action in world_actions {
        state.run_world_action(action, &mut context);
    }
    state.save_town_ground(&mut context);
    for action in quest_actions {
        state.run_quest_action(action);
    }
    for action in actions {
        match action {
            Action::Select(index) => state.select(Some(index)),
            Action::New => state.new_person(&first_place, first_site.as_deref()),
            Action::Generate => state.generate.open = true,
            Action::Duplicate => state.duplicate(),
            Action::AskDelete => state.confirm_delete = true,
            Action::ConfirmDelete => state.delete(),
            Action::CancelDelete => state.confirm_delete = false,
            Action::Save => state.save(),
        }
    }
    Ok(())
}

impl EditorState {
    /// Opens Terrain mode's session the first time it is shown, on the
    /// world folder and the world's seed, looking at the first place. Returns
    /// the places to jump to.
    pub(super) fn open_terrain(&mut self) -> Vec<(String, varif_core::ChunkCoord)> {
        let names: Vec<String> = self
            .world
            .doc
            .world()
            .places
            .iter()
            .map(|place| place.name.clone())
            .collect();
        let places = terrain_mode::place_chunks(&names, &world_map::spots(&self.world));
        if self.terrain.session.is_none() {
            let seed = parse_world_file(&self.main_text).map_or(0, |file| file.start.seed);
            let start = places.first().map(|(_, chunk)| *chunk);
            self.terrain.open(self.world.dir.as_deref(), seed, start);
        }
        if let Some(Ok(session)) = &mut self.terrain.session {
            session.follow(self.world.doc.world());
        }
        places
    }
}

pub(super) fn people_panel(ui: &mut egui::Ui, state: &EditorState, actions: &mut Vec<Action>) {
    ui.heading("People");
    ui.horizontal_wrapped(|ui| {
        if ui.button("New").clicked() {
            actions.push(Action::New);
        }
        if ui.button("Generate\u{2026}").clicked() {
            actions.push(Action::Generate);
        }
        let selected = state.selected.is_some();
        if ui
            .add_enabled(selected, egui::Button::new("Duplicate"))
            .clicked()
        {
            actions.push(Action::Duplicate);
        }
        if ui
            .add_enabled(selected, egui::Button::new("Delete"))
            .clicked()
        {
            actions.push(Action::AskDelete);
        }
        let can_save = selected && !state.has_error;
        if ui
            .add_enabled(can_save, egui::Button::new("Save"))
            .clicked()
        {
            actions.push(Action::Save);
        }
    });
    ui.small(format!(
        "* from {}, not yet saved to data/people/",
        state.data_file
    ));
    ui.separator();

    let list_height = (ui.available_height() * 0.6).max(120.0);
    egui::ScrollArea::vertical()
        .id_salt("people_list")
        .max_height(list_height)
        .show(ui, |ui| {
            for (index, file) in state.people.iter().enumerate() {
                let mut label = format!("{} ({})", file.name, file.key);
                if state.is_unsaved_main_person(index) {
                    label.push_str(" *");
                }
                if state.edited[index] {
                    label.push_str(" \u{2022}");
                }
                let chosen = state.selected == Some(index);
                if ui.selectable_label(chosen, label).clicked() {
                    actions.push(Action::Select(index));
                }
            }
        });

    if !state.broken.is_empty() {
        ui.separator();
        ui.strong("People files that do not load");
        for (stem, error) in &state.broken {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("{stem}.ron: {error}"))
                        .color(egui::Color32::LIGHT_RED),
                )
                .wrap(),
            );
        }
    }

    ui.separator();
    ui.strong("Problems");
    egui::ScrollArea::vertical()
        .id_salt("problems")
        .show(ui, |ui| {
            if state.selected.is_none() {
                ui.weak("Nobody selected.");
            } else if state.problems.is_empty() {
                ui.label("None.");
            }
            for problem in &state.problems {
                let colour = if problem.starts_with("Error") {
                    egui::Color32::LIGHT_RED
                } else {
                    egui::Color32::YELLOW
                };
                ui.add(egui::Label::new(egui::RichText::new(problem).color(colour)).wrap());
            }
        });
}

pub(super) fn central_panel(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    context: &EditorContext,
    previews: &mut SpritePreviews,
) {
    let EditorState {
        people,
        selected,
        tab,
        dirty,
        edited,
        main_text,
        factions_text,
        disk,
        scrub,
        confirm_delete,
        quests,
        ..
    } = state;
    let Some(index) = *selected else {
        ui.label("Pick someone from the list, or start a New person.");
        return;
    };
    // The Location tab's timeline shows everyone else too.
    let others: Vec<PersonFile> = if *tab == Tab::Location {
        people
            .iter()
            .enumerate()
            .filter(|(at, _)| *at != index)
            .map(|(_, file)| file.clone())
            .collect()
    } else {
        Vec::new()
    };
    let file = &mut people[index];
    let before = file.clone();

    if *tab == Tab::Dialogue {
        egui::Panel::right("test_pane")
            .default_size(320.0)
            .show(ui, |ui| {
                test_pane::ui(ui, file, main_text, factions_text.as_deref(), disk)
            });
    }

    egui::Grid::new("person_header")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Key");
            ui.text_edit_singleline(&mut file.key);
            ui.end_row();
            ui.label("Name");
            ui.text_edit_singleline(&mut file.name);
            ui.end_row();
            ui.label("Title");
            ui.text_edit_singleline(&mut file.title);
            ui.end_row();
        });
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        for option in Tab::ALL {
            ui.selectable_value(tab, option, option.label());
        }
    });
    ui.separator();
    let mut open = None;
    egui::ScrollArea::vertical()
        .id_salt("tab_body")
        .show(ui, |ui| match *tab {
            Tab::Location => open = location::ui(ui, file, context, scrub, &others),
            Tab::Dialogue => {
                tab_ui(*tab, ui, file, context, previews);
                ui.separator();
                dialogue::topics_ui(ui, file, context, &quests.quests);
            }
            _ => tab_ui(*tab, ui, file, context, previews),
        });

    if *file != before {
        edited[index] = true;
        *dirty = true;
    }
    // A name clicked in the timeline's list opens that person.
    if let Some(at) = open.and_then(|key| people.iter().position(|p| p.key == key)) {
        *selected = Some(at);
        *confirm_delete = false;
        *dirty = true;
    }
}

/// Draws the body of one tab.
pub(super) fn tab_ui(
    tab: Tab,
    ui: &mut egui::Ui,
    file: &mut PersonFile,
    context: &EditorContext,
    previews: &mut SpritePreviews,
) {
    match tab {
        Tab::Sheet => sheet::ui(ui, file, context),
        Tab::Inventory => inventory::ui(ui, file, context),
        // Drawn by the caller, which has the others for its timeline.
        Tab::Location => {}
        Tab::Factions => factions::ui(ui, file, context),
        Tab::Sprites => sprites::ui(ui, file, previews),
        Tab::Dialogue => dialogue::ui(ui, file, context),
    }
}

/// A dropdown over a fixed list of choices, for the tabs to share.
pub fn combo<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut T,
    all: &[T],
    name: fn(T) -> &'static str,
) {
    widgets::enum_combo(ui, id, value, all, name);
}
