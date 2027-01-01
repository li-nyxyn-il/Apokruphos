use super::*;
use crate::editor::logic::ScratchDir;

/// A copy of the game's world folder in a scratch folder, and a
/// session on it.
fn session() -> (Session, ScratchDir) {
    let scratch = crate::editor::logic::world_copy();
    let world = scratch.join("data").join("world");
    (Session::open(&world, 0).unwrap(), scratch)
}

fn sthepenhall() -> ChunkCoord {
    map_cell_centre(MapCell::new(1117, 1303)).chunk()
}

#[test]
fn a_stroke_saves_to_files_and_undoing_it_removes_them() {
    let (mut s, _scratch) = session();
    let centre = sthepenhall().cell(4, 4).offset(-200, -200);
    s.sculptor.begin_stroke();
    s.dab(
        Dab {
            brush: Brush::Raise,
            centre,
            radius: 2,
            hardness: 256,
        },
        true,
    );
    s.sculptor.end_stroke();
    assert!(s.unsaved());
    assert!(s.save().unwrap().contains("1 chunk file(s) written"));
    let file = s
        .world_dir
        .join(EDITS_DIR)
        .join(format!("{}.ron", edits_file_stem(centre.chunk())));
    let reread = Session::open(&s.world_dir, 0).unwrap();
    assert_eq!(reread.saved, *s.sculptor.edits());
    assert!(file.exists());
    s.undo();
    assert!(s.save().unwrap().contains("1 removed"));
    assert!(!file.exists());
}

#[test]
fn the_guard_keeps_road_and_stamp_cells() {
    let (mut s, _scratch) = session();
    // The chunk of Sthepenhall's gate holds town and road cells.
    let text = read_world_dir(&s.world_dir).unwrap();
    let file = parse_world_file(&text).unwrap();
    let coord = varif_core::gate_cell(&file, "sthepenhall", "falls")
        .unwrap()
        .chunk();
    let guarded: Vec<WorldCell> = (0..CHUNK_SIZE as u32)
        .flat_map(|y| (0..CHUNK_SIZE as u32).map(move |x| coord.cell(x, y)))
        .filter(|c| s.guarded(*c))
        .collect();
    let cell = *guarded
        .first()
        .expect("the gate's chunk has road and stamp cells");
    let raise = Dab {
        brush: Brush::Raise,
        centre: cell,
        radius: 0,
        hardness: 256,
    };
    s.dab(raise, true);
    assert_eq!(s.sculptor.edits().height_delta(cell), 0);
    s.dab(raise, false);
    assert_eq!(s.sculptor.edits().height_delta(cell), 1);
}

#[test]
fn bake_writes_beside_the_data_folder_and_clear_reads_the_maps_again() {
    let (mut s, scratch) = session();
    let centre = sthepenhall().cell(0, 5).offset(-300, 0);
    let c = centre.chunk();
    // The towns' own ground is edits too.
    let others = |s: &Session| {
        s.sculptor
            .edits()
            .chunks()
            .filter(|(at, _)| *at != c)
            .count()
    };
    let before = others(&s);
    s.dab(
        Dab {
            brush: Brush::Lower,
            centre,
            radius: 1,
            hardness: 256,
        },
        true,
    );
    let path = s.bake().unwrap();
    assert_eq!(path, scratch.join("exports").join("height_combined.png"));
    assert!(path.exists());
    // Nothing was re-exported, so each leftover is the edit itself.
    let offer = s.clear_offer(c, c).unwrap();
    assert_eq!(offer.counts(), (offer.leftovers.len(), 0));
    s.apply_clear(offer, ClearMode::WithinOneStep);
    assert!(s.sculptor.edits().chunk(c).is_none());
    assert_eq!(others(&s), before);
}

#[test]
fn a_drag_on_the_view_is_one_stroke() {
    let (session, _scratch) = session();
    let before = session.sculptor.edits().clone();
    let mut mode = TerrainMode {
        session: Some(Ok(session)),
        edit_protected: true,
        ..Default::default()
    };
    mode.look_at(sthepenhall());
    let ctx = egui::Context::default();
    let mut time = 0.0;
    let mut frame = |mode: &mut TerrainMode, events: Vec<egui::Event>| {
        time += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(600.0, 900.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut status = String::new();
        let mut output = ctx.run_ui(input, |ui| {
            panel(ui, mode, &[], &mut status);
            central(ui, mode);
        });
        output.textures_delta.clear();
    };
    let press = |at, pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&mut mode, Vec::new());
    let (a, b) = (egui::pos2(300.0, 600.0), egui::pos2(340.0, 620.0));
    frame(
        &mut mode,
        vec![egui::Event::PointerMoved(a), press(a, true)],
    );
    frame(&mut mode, vec![egui::Event::PointerMoved(b)]);
    frame(&mut mode, vec![press(b, false)]);
    frame(&mut mode, Vec::new());
    let Some(Ok(session)) = &mut mode.session else {
        panic!("the session is open");
    };
    assert!(session.unsaved());
    assert!(!session.undo().is_empty());
    assert!(*session.sculptor.edits() == before);
}

#[test]
fn the_view_maps_points_to_cells() {
    let view = ChunkCoord::new(10, -3);
    assert_eq!(cell_at(view, 0.0, 0.0), view.origin());
    assert_eq!(cell_at(view, 1.0, 1.0), view.origin().offset(255, 255));
    assert_eq!(cell_at(view, 0.5, 0.25), view.origin().offset(128, 64));
}
