//! DEBUG: the dev menu's model viewer. It puts a model made in Blender beside
//! the party, to judge it in the game's own light. It changes only what is
//! drawn, never the world, so it sends no command.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_egui::egui;

use crate::render::view3d::models::{ModelList, ModelShown};

/// The models there are and the one shown; `None` in the 2D view.
#[derive(SystemParam)]
pub(super) struct ModelViewer<'w> {
    list: Option<Res<'w, ModelList>>,
    shown: Option<ResMut<'w, ModelShown>>,
}

pub(super) fn model_viewer(ui: &mut egui::Ui, viewer: &mut ModelViewer) {
    // The web build cannot read models yet.
    if cfg!(target_arch = "wasm32") {
        return;
    }
    let (Some(list), Some(shown)) = (&viewer.list, &mut viewer.shown) else {
        return;
    };
    let mut next = ModelShown::clone(shown);
    ui.strong("Models");
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut next.key, None, "None");
        for (key, _) in list.0.iter() {
            ui.selectable_value(&mut next.key, Some(key.to_string()), key);
        }
    });
    if next.key.is_some() {
        ui.horizontal(|ui| {
            ui.checkbox(&mut next.turning, "Turning");
            ui.add(egui::Slider::new(&mut next.turn, 0.0..=360.0).suffix("°"));
        });
        ui.small("Beside the party, in third person. The Time tab sets the hour.");
    }
    shown.set_if_neq(next);
    ui.separator();
}
