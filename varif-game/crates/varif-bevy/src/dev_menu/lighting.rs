//! DEBUG: the dev menu's switches for the 3D view's lighting. They change
//! only what is drawn, never the world, so they send no command.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_egui::egui;

use crate::render::view3d::lighting::{LightingDebug, ToneCurve};

/// The 3D view's lighting switches; `None` in the 2D view.
#[derive(SystemParam)]
pub(super) struct LightingSwitches<'w> {
    curve: Option<ResMut<'w, ToneCurve>>,
    debug: Option<ResMut<'w, LightingDebug>>,
}

pub(super) fn lighting_switches(ui: &mut egui::Ui, switches: &mut LightingSwitches) {
    let (Some(curve), Some(debug)) = (&mut switches.curve, &mut switches.debug) else {
        return;
    };
    ui.strong("Lighting");
    ui.horizontal_wrapped(|ui| {
        for shown in LightingDebug::ALL {
            let chosen = **debug == shown;
            if ui.selectable_label(chosen, format!("{shown:?}")).clicked() {
                debug.set_if_neq(shown);
            }
        }
        ui.separator();
        for wanted in ToneCurve::ALL {
            let chosen = **curve == wanted;
            if ui.selectable_label(chosen, format!("{wanted:?}")).clicked() {
                curve.set_if_neq(wanted);
            }
        }
    });
    ui.separator();
}
