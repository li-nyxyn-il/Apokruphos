//! The world view's tests, on a scratch copy of the game's own world.

use std::collections::BTreeMap;

use super::tiles::{build, choose, map_cells, TileKey, QUADS};
use super::*;
use crate::editor::logic::{world_copy, ScratchDir};
use crate::editor::world_mode::WorldMode;
use varif_core::{parse_world_file, read_world_dir};

struct Opened {
    view: WorldView,
    terrain: TerrainMode,
    world: WorldMode,
    _scratch: ScratchDir,
}

/// The view on a copy of the game's world.
fn opened() -> Opened {
    let scratch = world_copy();
    let dir = scratch.join("data").join("world");
    let file = parse_world_file(&read_world_dir(&dir).unwrap()).unwrap();
    let mut terrain = TerrainMode::default();
    terrain.open(Some(&dir), 0, None);
    Opened {
        view: WorldView::default(),
        terrain,
        world: WorldMode::new(file, Some(dir)),
        _scratch: scratch,
    }
}

fn session(opened: &Opened) -> &Session {
    match &opened.terrain.session {
        Some(Ok(session)) => session,
        _ => panic!("the session is open"),
    }
}

/// A view from 3 km over the middle of the map.
fn close_by() -> ViewCamera {
    ViewCamera {
        focus: world_size() / 2.0,
        distance: 3000.0,
        pitch: 0.8,
        ..ViewCamera::default()
    }
}

#[test]
fn the_view_is_covered_once_and_within_budget() {
    let all_made = |_: TileKey| Some((0.0, 500.0));
    for detail in Detail::ALL {
        for distance in [200.0, 3000.0, 400_000.0, 5_000_000.0] {
            let camera = ViewCamera {
                distance,
                ..close_by()
            };
            let choice = choose(&camera, 900.0, 1.0, detail, all_made);
            assert!(choice.make.is_empty());
            assert!(!choice.draw.is_empty() && choice.draw.len() <= detail.budget());
            // The cell looked at is in one tile, and one only.
            let at = cell_under(camera.focus);
            let over = choice.draw.iter().filter(|key| {
                let corner = key.origin();
                (corner.x..corner.x + key.side()).contains(&at.x)
                    && (corner.y..corner.y + key.side()).contains(&at.y)
            });
            assert_eq!(over.count(), 1, "{detail:?} from {distance} m");
        }
    }
}

#[test]
fn closing_in_draws_finer_ground() {
    let finest = |distance: f64| {
        let camera = ViewCamera {
            distance,
            ..close_by()
        };
        let choice = choose(&camera, 900.0, 1.0, Detail::Medium, |_| Some((0.0, 0.0)));
        choice.draw.iter().map(|key| key.level).min().unwrap()
    };
    assert_eq!(finest(200.0), 0);
    assert!(finest(4_000_000.0) >= 8);
}

/// While the finer tiles are being made the coarse one stays, so there is
/// never a hole, and making what is asked for always gets to the end.
#[test]
fn a_coarse_tile_stands_in_until_the_finer_ones_are_made() {
    let mut made: BTreeMap<TileKey, (f32, f32)> = BTreeMap::new();
    let choose = |made: &BTreeMap<TileKey, (f32, f32)>| {
        choose(&close_by(), 900.0, 1.0, Detail::Low, |key| {
            made.get(&key).copied()
        })
    };
    assert_eq!(choose(&made).make, [TileKey::TOP]);
    for _ in 0..40 {
        let choice = choose(&made);
        if choice.make.is_empty() {
            assert!(choice.draw.len() > 4);
            return;
        }
        assert!(made.is_empty() || !choice.draw.is_empty());
        made.extend(choice.make.iter().map(|key| (*key, (0.0, 100.0))));
    }
    panic!("the tiles were never all made");
}

#[test]
fn a_tile_stands_at_the_grounds_own_height_and_shows_an_edit() {
    let mut opened = opened();
    let ground = session(&opened).ground();
    let gate = parse_world_file(&read_world_dir(&session(&opened).world_dir).unwrap())
        .map(|file| varif_core::gate_cell(&file, "sthepenhall", "falls").unwrap())
        .unwrap();
    let at = gate.offset(-300, -300);
    let key = TileKey {
        level: 0,
        x: at.x.div_euclid(QUADS),
        y: at.y.div_euclid(QUADS),
    };
    let heights: Vec<f32> = (0..=QUADS)
        .flat_map(|y| (0..=QUADS).map(move |x| (x, y)))
        .map(|(x, y)| ground.metres(key.origin().offset(x, y), 0).max(0.0))
        .collect();
    let range = |heights: &[f32]| {
        heights
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), h| (lo.min(*h), hi.max(*h)))
    };
    assert_eq!(
        build(key, Look::Biomes, &ground).range,
        range(&heights),
        "no buildings stand here"
    );
    // Raised well over everything else in the tile.
    opened.terrain.radius = 0;
    opened.terrain.strength = 400;
    assert!(opened.terrain.brush_dab(at).contains(&at.chunk()));
    assert!(key.shows(at.chunk()));
    let ground = session(&opened).ground();
    let top = ground.metres(at, 0);
    assert_eq!(build(key, Look::Biomes, &ground).range.1, top);
}

#[test]
fn the_whole_map_is_one_tile() {
    let (width, depth) = map_cells();
    assert!(TileKey::TOP.side() >= width.max(depth));
    let opened = opened();
    let whole = build(TileKey::TOP, Look::Height, &session(&opened).ground());
    assert!(
        whole.range.1 > 3000.0,
        "the mountains show: {:?}",
        whole.range
    );
}

#[test]
fn go_to_finds_places_roads_chunks_and_cells() {
    let opened = opened();
    let session = session(&opened);
    let places = marks::place_marks(&opened.world, session);
    let found = |text: &str| -> Vec<String> {
        let goals = goals(text, session, &places);
        goals.into_iter().map(|goal| goal.name).collect()
    };
    assert_eq!(found("yhlg")[0], "Yhlgrym");
    assert!(found("sthepenhall")
        .iter()
        .any(|name| name.starts_with("Road: ")));
    assert_eq!(found("chunk 25973 30300"), ["Chunk 25973, 30300"]);
    assert_eq!(found("cell 831150, 969620"), ["Cell 831150, 969620"]);
    assert!(found("").is_empty());
    // A chunk's goal is in that chunk.
    let goal = &goals("25973 30300", session, &places)[0];
    assert_eq!(
        cell_under(goal.point).chunk(),
        ChunkCoord::new(25973, 30300)
    );
}

/// Holding the brush down raises the ground under the pointer, and all of it
/// is one step to undo.
#[test]
fn the_brush_works_on_the_ground_under_the_pointer() {
    let mut opened = opened();
    let at = WorldCell::new(831_150 - 400, 969_620 - 400);
    let ground = session(&opened).ground();
    opened.view.placed = true;
    opened.view.look_at(cell_point(at), 300.0);
    opened.view.camera.pitch = 1.2;
    opened.view.camera.ground = f64::from(ground.metres(at, 0));
    opened.view.tool = Tool::Brush;
    opened.terrain.radius = 2;
    opened.terrain.hardness = 256;
    let ctx = egui::Context::default();
    let mut time = 0.0;
    let mut frame = |opened: &mut Opened, events: Vec<egui::Event>| {
        time += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let status = &mut String::new();
                central(
                    ui,
                    &mut opened.view,
                    &mut opened.terrain,
                    &mut opened.world,
                    status,
                    &mut Vec::new(),
                );
            });
        });
        output.textures_delta.clear();
        // As the scene does once it has drawn.
        opened.view.drawn = opened.view.camera;
    };
    let middle = egui::pos2(400.0, 300.0);
    let button = |pressed| egui::Event::PointerButton {
        pos: middle,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    frame(&mut opened, vec![]);
    frame(&mut opened, vec![egui::Event::PointerMoved(middle)]);
    frame(&mut opened, vec![button(true)]);
    frame(&mut opened, vec![]);
    frame(&mut opened, vec![button(false)]);
    frame(&mut opened, vec![]);
    let raised = |opened: &Opened| -> i32 {
        let ground = session(opened).ground();
        (-4..=4)
            .flat_map(|y| (-4..=4).map(move |x| at.offset(x, y)))
            .map(|cell| i32::from(ground.maps.edits.height_delta(cell)))
            .sum()
    };
    assert!(raised(&opened) >= 13, "{}", raised(&opened));
    let Some(Ok(session)) = &mut opened.terrain.session else {
        panic!("the session is open");
    };
    session.undo();
    assert_eq!(raised(&opened), 0);
}

/// Lets the road tool find its ways and lay them.
fn settle_roads(opened: &mut Opened) {
    let mut status = String::new();
    for _ in 0..3000 {
        let Some(Ok(session)) = &mut opened.terrain.session else {
            panic!("the session is open");
        };
        opened
            .view
            .roads
            .keep_up(&mut opened.world, session, &mut status);
        session.follow(opened.world.doc.world());
        if opened.view.roads.state().1 {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the ways were never found: {status}");
}

fn click_road_tool(opened: &mut Opened, at: WorldCell) {
    let Some(Ok(session)) = &opened.terrain.session else {
        panic!("the session is open");
    };
    let mut status = String::new();
    let tool = &mut opened.view.roads;
    tool.click(cell_point(at), at, 1.0, &opened.world, session, &mut status);
}

/// Two places and a node between them make a road over the ground, laid in
/// the world and gone again with one undo.
#[test]
fn a_road_is_drawn_from_place_to_place_through_its_nodes() {
    let mut opened = opened();
    let marks = marks::place_marks(&opened.world, session(&opened));
    let spot = |key: &str| {
        let mark = marks.iter().find(|mark| mark.key == key).unwrap();
        cell_under(mark.point)
    };
    let (falls, yhlgrym) = (spot("falls"), spot("yhlgrym"));
    let node = WorldCell::new((falls.x + yhlgrym.x) / 2, (falls.y + yhlgrym.y) / 2 + 2000);
    let before = opened.world.doc.world().clone();

    click_road_tool(&mut opened, falls);
    click_road_tool(&mut opened, node);
    click_road_tool(&mut opened, yhlgrym);
    assert_eq!(opened.view.roads.state(), (vec![node], false));
    settle_roads(&mut opened);

    let road = |opened: &Opened| {
        let roads = &opened.world.doc.world().roads;
        let road = roads
            .iter()
            .find(|r| r.from == "falls" && r.to == "yhlgrym");
        road.unwrap().clone()
    };
    let laid = road(&opened);
    assert_eq!(laid.nodes, [(node.x, node.y)]);
    assert!(session(&opened).roads.is_road(node), "it is on the ground");
    let (scan, _) = opened.world.doc.check(None, &[]);
    assert_eq!(scan.errors, Vec::<String>::new());

    // Another node on the second stretch leaves the first as it was.
    let near = WorldCell::new(node.x + 1500, node.y - 1000);
    opened.view.roads.plant(1, near);
    settle_roads(&mut opened);
    let bent = road(&opened);
    let first = |road: &varif_core::RoadData| varif_core::stretches(road).unwrap()[0].clone();
    assert_eq!(first(&bent), first(&laid));
    assert_eq!(bent.nodes.len(), 2);

    assert!(opened.world.doc.undo().unwrap());
    assert_eq!(road(&opened), laid);
    assert!(opened.world.doc.undo().unwrap());
    assert_eq!(*opened.world.doc.world(), before);
    settle_roads(&mut opened);
    assert!(!session(&opened).roads.is_road(node));
}

/// Works the water tool until what is picked is laid, and says what it is.
fn settle_water(opened: &mut Opened) -> String {
    let mut status = String::new();
    for _ in 0..3000 {
        let Some(Ok(session)) = &mut opened.terrain.session else {
            panic!("the session is open");
        };
        let tool = &mut opened.view.water;
        tool.keep_up(&mut opened.world, session, &mut status);
        session.follow(opened.world.doc.world());
        if let Some(key) = opened.view.water.settled() {
            return key.to_string();
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the water was never laid: {status}");
}

fn click_water(opened: &mut Opened, at: WorldCell, lakes: bool) {
    let Some(Ok(session)) = &opened.terrain.session else {
        panic!("the session is open");
    };
    let (tool, world) = (&mut opened.view.water, &mut opened.world);
    let status = &mut String::new();
    tool.click(cell_point(at), 1.0, lakes, world, session, status);
}

/// A river is planted from its source to its mouth, a second one runs into
/// it, and a lake's shore is drawn: each lies on the ground, and is gone again with
/// one undo.
#[test]
fn rivers_and_lakes_are_drawn_on_the_ground() {
    let mut opened = opened();
    let ground = session(&opened).ground();
    let before = opened.world.doc.world().clone();
    // From high ground, down to the lowest of the ground two miles about.
    let source = cell_under(marks::place_marks(&opened.world, session(&opened))[0].point);
    let source = source.offset(3000, 3000);
    let round = (0..16).map(|n| {
        let turn = f64::from(n) / 16.0 * std::f64::consts::TAU;
        source.offset((turn.cos() * 1600.0) as i32, (turn.sin() * 1600.0) as i32)
    });
    let height = |cell: &WorldCell| ground.metres(*cell, 0) as i32;
    let mouth = round.clone().min_by_key(height).unwrap();
    let brook = round.max_by_key(height).unwrap();

    click_water(&mut opened, source, false);
    click_water(&mut opened, mouth, false);
    let finish = |opened: &mut Opened| {
        let Some(Ok(session)) = &opened.terrain.session else {
            panic!("the session is open");
        };
        let (tool, world) = (&mut opened.view.water, &mut opened.world);
        tool.finish(world, session, &mut String::new());
    };
    finish(&mut opened);
    let river = settle_water(&mut opened);
    let wet = |opened: &Opened, cell| varif_core::is_water(cell, &session(opened).ground().maps);
    assert!(wet(&opened, source) && wet(&opened, mouth));
    let middle = {
        // After the rivers the world already has.
        let course = &opened.world.doc.world().water.rivers.last().unwrap().course;
        course[course.len() / 2]
    };

    // A click on water ends the second by itself, no lower than the first.
    opened.view.water.put_down();
    click_water(&mut opened, brook, false);
    click_water(&mut opened, middle.cell, false);
    assert_ne!(settle_water(&mut opened), river);
    let rivers = opened.world.doc.world().water.rivers.clone();
    let end = rivers.last().unwrap().course.last().unwrap();
    assert!((middle.level - 1..=middle.level).contains(&end.level));

    // A shore of three corners, closed on the first.
    opened.view.water.put_down();
    opened.view.water.draw_shores();
    let within = source.offset(-60, -60);
    let corner = within.offset(-20, -20);
    for (x, y) in [(0, 0), (60, 0), (0, 60), (0, 0)] {
        click_water(&mut opened, corner.offset(x, y), true);
    }
    settle_water(&mut opened);
    assert!(wet(&opened, within));
    let (scan, _) = opened.world.doc.check(None, &[]);
    assert_eq!(scan.errors, Vec::<String>::new());

    for _ in 0..3 {
        assert!(opened.world.doc.undo().unwrap());
    }
    assert_eq!(*opened.world.doc.world(), before);
    let Some(Ok(session)) = &mut opened.terrain.session else {
        panic!("the session is open");
    };
    session.follow(&before);
    assert!(!wet(&opened, source) && !wet(&opened, within));
}

/// Runs the Towns tool with the session open.
fn with_towns<T>(
    opened: &mut Opened,
    run: impl FnOnce(&mut towns::TownTool, &mut WorldMode, &Session, &mut String) -> T,
) -> (T, String) {
    let mut status = String::new();
    let Some(Ok(session)) = &mut opened.terrain.session else {
        panic!("the session is open");
    };
    session.follow(opened.world.doc.world());
    let (tool, world) = (&mut opened.view.towns, &mut opened.world);
    (run(tool, world, session, &mut status), status)
}

fn click_town(opened: &mut Opened, cell: WorldCell) -> String {
    with_towns(opened, |tool, world, session, status| {
        tool.click(cell_point(cell), cell, 1.0, world, session, status)
    })
    .1
}

/// A town is founded in the open, a house, a street and a wall go up in it,
/// and it is saved on the world's own ground. Each is one step to undo.
#[test]
fn a_town_is_founded_and_built_where_it_stands() {
    let mut opened = opened();
    let before = opened.world.doc.world().clone();
    let falls = before.towns.iter().find(|t| t.place == "falls").unwrap();
    let here = falls.origin_cell().offset(-400, 0);
    assert!(varif_core::ground_height(0, here, &session(&opened).ground().maps) > 0);

    // Every place in the world can have a town, with a cell for each site.
    for place in &before.places {
        let grid = crate::editor::town_build::founded(place, here).unwrap();
        assert_eq!(grid.sites.len(), place.sites.len());
        let cells: std::collections::BTreeSet<_> = grid.sites.values().collect();
        assert_eq!(cells.len(), place.sites.len());
    }

    // Not on top of another town.
    opened.view.towns.found_new("Overlap");
    let words = click_town(&mut opened, falls.origin_cell());
    assert!(words.contains("runs into the town of falls"), "{words}");
    assert_eq!(*opened.world.doc.world(), before);

    opened.view.towns.found_new("Thornmere Ford");
    let words = click_town(&mut opened, here);
    assert!(words.starts_with("Founded Thornmere Ford."), "{words}");
    let town = |opened: &Opened| opened.world.doc.world().towns.last().unwrap().clone();
    assert_eq!(town(&opened).place, "thornmere-ford");
    assert_eq!(town(&opened).stamp, varif_core::StampMode::Ground);

    opened.view.towns.build("Ford Inn", (6, 8));
    let words = click_town(&mut opened, here);
    assert!(words.starts_with("Put up Ford Inn."), "{words}");
    let (cells, what) = crate::editor::town_build::building_on(&town(&opened), here).unwrap();
    assert_eq!((cells.len(), &*what.label), (48, "Ford Inn"));

    // A wall across the street stops at the house, and not at nothing.
    let along = here.offset(-20, 12);
    opened.view.towns.draw_wall();
    for cell in [along, along.offset(40, 0)] {
        click_town(&mut opened, cell);
    }
    with_towns(&mut opened, |tool, world, session, status| {
        tool.finish(world, session, status)
    });
    let grid = town(&opened);
    let mid = (here.x - grid.origin.0) as u32;
    assert!(!grid.walkable(mid, (along.y - grid.origin.1) as u32));

    // Saved, its copy of the ground is the ground.
    let dir = opened.world.dir.clone().unwrap();
    let ground = session(&opened).saved_ground(opened.world.doc.world());
    opened
        .world
        .doc
        .save(&dir, Some(&ground), None, &[])
        .unwrap();
    let read = parse_world_file(&read_world_dir(&dir).unwrap()).unwrap();
    let saved = read.towns.last().unwrap();
    let corner = saved.base + saved.height_at(5, 5).unwrap();
    assert_eq!(corner, ground(saved.world_cell((5, 5))).0);

    for _ in 0..3 {
        assert!(opened.world.doc.undo().unwrap());
    }
    assert_eq!(*opened.world.doc.world(), before);
}
