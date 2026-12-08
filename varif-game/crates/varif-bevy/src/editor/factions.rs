//! The Factions tab: the primary faction, the secondaries, and how each
//! faction currently stands toward the player.

use super::widgets::faction_combo;
use super::EditorContext;
use bevy_egui::egui;
use varif_core::{Faction, FactionId, PersonFile};

/// The factions a person can hold as secondaries: every loaded faction
/// except their primary, in file order.
pub fn secondary_choices<'a>(factions: &'a [Faction], primary: &FactionId) -> Vec<&'a Faction> {
    factions
        .iter()
        .filter(|faction| faction.id != *primary)
        .collect()
}

pub fn ui(ui: &mut egui::Ui, file: &mut PersonFile, context: &EditorContext) {
    let Some(sheet) = file.sheet.as_mut() else {
        ui.label("A cast-only person has no sheet, so no factions.");
        return;
    };

    ui.horizontal(|ui| {
        ui.label("Primary");
        faction_combo(ui, "primary_faction", &mut sheet.primary, &context.factions);
    });
    let primary = sheet.primary.clone();
    sheet.secondary.retain(|faction| *faction != primary);

    ui.separator();
    ui.label("Secondary factions");
    for faction in secondary_choices(&context.factions, &primary) {
        let mut member = sheet.secondary.contains(&faction.id);
        if ui.checkbox(&mut member, &faction.name).changed() {
            if member {
                sheet.secondary.push(faction.id.clone());
            } else {
                sheet.secondary.retain(|other| *other != faction.id);
            }
        }
    }

    ui.separator();
    ui.label("Hostility toward the player (100 is least hostile, 0 most)");
    egui::Grid::new("faction_hostility")
        .num_columns(2)
        .show(ui, |ui| {
            for faction in &context.factions {
                let role = if faction.id == primary {
                    " (primary)"
                } else if sheet.secondary.contains(&faction.id) {
                    " (secondary)"
                } else {
                    ""
                };
                ui.label(format!("{}{role}", faction.name));
                ui.label(
                    context
                        .hostility
                        .get(&faction.id, &FactionId::PLAYER)
                        .to_string(),
                );
                ui.end_row();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::logic::TEST_MAIN;
    use crate::editor::EditorState;

    const FACTIONS: &str = include_str!("../../../../data/factions.ron");

    #[test]
    fn the_factions_tab_lists_the_loaded_factions() {
        // The real data folder, whose people files hold the factions' heads.
        let dir = crate::editor::logic::data_copy();
        let (_, context) = EditorState::from_parts(
            TEST_MAIN.to_string(),
            Some(FACTIONS.to_string()),
            dir.to_path_buf(),
        )
        .unwrap();
        assert_eq!(context.factions.len(), 148);
        assert!(context
            .factions
            .iter()
            .any(|faction| faction.id.key() == "reilgyn"));

        let choices = secondary_choices(&context.factions, &FactionId::ECUMENCI);
        let keys: Vec<&str> = choices.iter().map(|faction| faction.id.key()).collect();
        let expected: Vec<&str> = context
            .factions
            .iter()
            .map(|faction| faction.id.key())
            .filter(|key| *key != "ecumenci")
            .collect();
        assert_eq!(keys.len(), 147);
        assert_eq!(keys, expected);
    }
}
