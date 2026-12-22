use super::*;
use crate::editor::logic::{scratch_dir, TEST_MAIN};

/// Draws World mode once, headless, with no input.
fn draw(ctx: &egui::Context, state: &mut EditorState) -> Vec<WorldAction> {
    let mut actions = Vec::new();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        panel(ui, state, &mut actions);
        central(ui, state, &mut actions);
    });
    // There is no renderer to hand the font textures to.
    output.textures_delta.clear();
    actions
}

/// Every form draws, and drawing alone changes nothing: no edit is made
/// unless a field is changed.
#[test]
fn every_row_draws_without_changing_the_world() {
    let dir = scratch_dir();
    let (mut state, _) =
        EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf()).unwrap();
    state.refresh_world_problems();
    let ctx = egui::Context::default();
    let world = state.world.doc.world().clone();
    let tables = [
        (WorldTable::Places, world.places.len()),
        (WorldTable::Roads, world.roads.len()),
        (WorldTable::Regions, world.regions.len()),
    ];
    for (table, rows) in tables {
        state.world.table = table;
        for at in 0..rows {
            state.world.place = (table == WorldTable::Places).then_some(at);
            state.world.road = (table == WorldTable::Roads).then_some(at);
            state.world.region = (table == WorldTable::Regions).then_some(at);
            let actions = draw(&ctx, &mut state);
            assert!(actions.is_empty(), "{table:?} {at}");
            assert!(
                !state.world.doc.is_dirty(),
                "{table:?} {at}: {}",
                state.status
            );
            assert!(!state.world.doc.history.can_undo(), "{table:?} {at}");
        }
    }
}
