//! The choice of why someone follows the player ([`varif_core::staying`]),
//! which the editor and the dev menu both offer.

use bevy_egui::egui;
use varif_core::Reason;

/// A dropdown over the reasons to follow. Their own road starts out to
/// `first_place`.
pub(crate) fn reason_combo(
    ui: &mut egui::Ui,
    reason: &mut Option<Reason>,
    first_place: impl Fn() -> String,
) {
    let shown = match reason {
        None => "Nothing of their own",
        Some(Reason::Bond) => "A bond",
        Some(Reason::Renown) => "Your renown",
        Some(Reason::Wage) => "A wage",
        Some(Reason::OwnRoad { .. }) => "Their own road",
        Some(Reason::FarRoad { .. }) => "A road off the map",
    };
    egui::ComboBox::from_id_salt("follows_for")
        .selected_text(shown)
        .show_ui(ui, |ui| {
            ui.selectable_value(reason, None, "Nothing of their own");
            ui.selectable_value(reason, Some(Reason::Bond), "A bond");
            ui.selectable_value(reason, Some(Reason::Renown), "Your renown");
            ui.selectable_value(reason, Some(Reason::Wage), "A wage");
            let own = matches!(reason, Some(Reason::OwnRoad { .. }));
            if ui.selectable_label(own, "Their own road").clicked() && !own {
                *reason = Some(Reason::OwnRoad { to: first_place() });
            }
            let far = matches!(reason, Some(Reason::FarRoad { .. }));
            if ui.selectable_label(far, "A road off the map").clicked() && !far {
                *reason = Some(Reason::FarRoad { to: None });
            }
        });
}
