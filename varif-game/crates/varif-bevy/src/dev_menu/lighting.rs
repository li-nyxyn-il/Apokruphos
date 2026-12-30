//! DEBUG: the dev menu's switches for the 3D view's lighting. They change
//! only what is drawn, never the world, so they send no command.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_egui::egui;

use varif_core::{Finish, Material, MoonMode, SurfaceKind, MIN_ROUGHNESS};

use crate::render::view3d::lighting::{LightingDebug, MoonShown, ToneCurve};
use crate::render::view3d::surface::SurfaceFinishes;

/// The 3D view's lighting switches; `None` in the 2D view.
#[derive(SystemParam)]
pub(super) struct LightingSwitches<'w> {
    curve: Option<ResMut<'w, ToneCurve>>,
    debug: Option<ResMut<'w, LightingDebug>>,
    moon: Option<ResMut<'w, MoonShown>>,
    finishes: Option<ResMut<'w, SurfaceFinishes>>,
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
    if let Some(moon) = &mut switches.moon {
        ui.horizontal_wrapped(|ui| {
            for wanted in MoonMode::ALL {
                let label = match wanted {
                    MoonMode::Ordinary => "Ilys",
                    MoonMode::Blood => "Blood Moon",
                    MoonMode::Dead => "Dead Moon",
                };
                if ui.selectable_label(moon.0 == wanted, label).clicked() {
                    moon.set_if_neq(MoonShown(wanted));
                }
            }
        });
    }
    if let Some(finishes) = &mut switches.finishes {
        finish_sliders(ui, finishes);
    }
    ui.separator();
}

/// Tries out other finishes for the surfaces. Nothing is saved: the numbers
/// to keep go in `data/render/materials.ron`.
fn finish_sliders(ui: &mut egui::Ui, finishes: &mut ResMut<SurfaceFinishes>) {
    ui.collapsing("Surfaces (not saved)", |ui| {
        if ui.button("As in the file").clicked() {
            finishes.set_if_neq(SurfaceFinishes::default());
        }
        egui::Grid::new("surface_finishes").show(ui, |ui| {
            for title in ["", "roughness", "metallic", "reflectance"] {
                ui.label(title);
            }
            ui.end_row();
            for kind in SurfaceKind::ALL {
                if let Some(finish) = finish_row(ui, kind.name(), finishes.0.finish(kind)) {
                    finishes.0.set(kind, finish);
                }
            }
            for material in Material::ALL {
                let was = finishes.0.material(material);
                if let Some(finish) = finish_row(ui, material.name(), was) {
                    finishes.0.set_material(material, finish);
                }
            }
        });
    });
}

/// One finish's row of numbers. Gives the new finish when one is changed.
fn finish_row(ui: &mut egui::Ui, name: &str, was: Finish) -> Option<Finish> {
    let mut finish = was;
    ui.label(name);
    for (value, least) in [
        (&mut finish.roughness, MIN_ROUGHNESS),
        (&mut finish.metallic, 0.0),
        (&mut finish.reflectance, 0.0),
    ] {
        ui.add(egui::DragValue::new(value).range(least..=1.0).speed(0.01));
    }
    ui.end_row();
    (finish != was).then_some(finish)
}
