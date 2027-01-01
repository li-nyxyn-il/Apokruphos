use super::*;
use crate::editor::logic::{scratch_dir, TEST_MAIN};
use crate::editor::EditorState;

fn rect() -> egui::Rect {
    egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(800.0, 600.0))
}

/// Screen and map points turn into each other, the centre of the map
/// is the centre of the view, and zooming keeps the point under the
/// pointer, up to the most zoom.
#[test]
fn screen_and_map_points_turn_into_each_other_and_zoom_about_the_pointer() {
    let canvas = MapCanvas {
        zoom: 2.5,
        ..MapCanvas::default()
    };
    let map = (1386.0, 1054.0);
    let screen = canvas.to_screen(rect(), map);
    let back = canvas.to_map(rect(), screen);
    assert!((back.0 - map.0).abs() < 1e-3 && (back.1 - map.1).abs() < 1e-3);
    assert_eq!(canvas.to_screen(rect(), (1300.0, 1100.0)), rect().center());

    let mut canvas = MapCanvas::default();
    let pointer = egui::pos2(300.0, 200.0);
    let before = canvas.to_map(rect(), pointer);
    canvas.zoom_about(rect(), pointer, 2.0);
    assert_eq!(canvas.zoom, 2.0);
    let after = canvas.to_map(rect(), pointer);
    assert!((after.0 - before.0).abs() < 1e-3 && (after.1 - before.1).abs() < 1e-3);
    canvas.zoom_about(rect(), pointer, 1000.0);
    assert_eq!(canvas.zoom, MAX_ZOOM);
}

#[test]
fn a_drawn_road_is_as_long_as_the_map_says() {
    // 32 pixels at 3.2 to the league.
    assert_eq!(
        leagues_between((0.0, 0.0), (32.0, 0.0)),
        Distance::from_leagues(10)
    );
    assert_eq!(
        leagues_between((5.0, 5.0), (5.0, 5.0)),
        Distance::from_leagues(1)
    );
}

#[test]
fn a_click_finds_the_nearest_dot_or_line_within_reach() {
    let spots = [egui::pos2(0.0, 0.0), egui::pos2(10.0, 0.0)];
    assert_eq!(nearest(&spots, egui::pos2(7.0, 1.0), 9.0), Some(1));
    assert_eq!(nearest(&spots, egui::pos2(50.0, 50.0), 9.0), None);
    let (a, b) = (egui::pos2(0.0, 0.0), egui::pos2(100.0, 0.0));
    assert_eq!(distance_to_segment(egui::pos2(50.0, 4.0), a, b), 4.0);
    assert_eq!(distance_to_segment(egui::pos2(-3.0, 4.0), a, b), 5.0);
}

// ---- The view, headless, with a pointer ----

const LAYOUT: &str = include_str!("../../../../../data/map_layout.ron");

struct Screen {
    ctx: egui::Context,
    time: f64,
}

impl Screen {
    fn new() -> Screen {
        Screen {
            ctx: egui::Context::default(),
            time: 0.0,
        }
    }

    /// One frame with these pointer events.
    fn frame(&mut self, state: &mut EditorState, events: Vec<egui::Event>) {
        self.time += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 800.0),
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let EditorState { world, status, .. } = state;
        let mut output = self.ctx.run_ui(input, |ui| {
            map_view(ui, world, status);
        });
        output.textures_delta.clear();
    }

    fn press(&mut self, state: &mut EditorState, at: egui::Pos2, pressed: bool) {
        self.frame(
            state,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }

    fn move_to(&mut self, state: &mut EditorState, at: egui::Pos2) {
        self.frame(state, vec![egui::Event::PointerMoved(at)]);
    }

    fn click(&mut self, state: &mut EditorState, at: egui::Pos2) {
        self.move_to(state, at);
        self.press(state, at, true);
        self.press(state, at, false);
    }
}

fn state() -> (EditorState, crate::editor::logic::ScratchDir) {
    let dir = scratch_dir();
    let mut state = EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf())
        .unwrap()
        .0;
    let world = state.world.doc.world().clone();
    state.world.doc = super::super::world_doc::WorldDoc::with_layout(world, LAYOUT).unwrap();
    state.refresh_world_problems();
    (state, dir)
}

/// Where a place's dot is on the screen, as last drawn.
fn dot(state: &EditorState, key: &str) -> egui::Pos2 {
    let &(x, y) = state.world.doc.layout().get(key).unwrap();
    state
        .world
        .map
        .to_screen(state.world.map.rect.unwrap(), (x as f32, y as f32))
}

fn place_index(state: &EditorState, key: &str) -> usize {
    state
        .world
        .doc
        .world()
        .places
        .iter()
        .position(|p| p.key == key)
        .unwrap()
}

#[test]
fn shape_points_move_add_and_go_but_the_ends_stay() {
    let shape = [(0, 0), (5, 0), (10, 0)];
    assert_eq!(
        moved_point(&shape, 1, (5, 3)),
        Some(vec![(0, 0), (5, 3), (10, 0)])
    );
    assert_eq!(moved_point(&shape, 0, (1, 1)), None);
    assert_eq!(moved_point(&shape, 2, (1, 1)), None);
    assert_eq!(
        with_point(&shape, ((0, 0), (10, 0)), 1, (8, 2)),
        vec![(0, 0), (5, 0), (8, 2), (10, 0)]
    );
    assert_eq!(
        with_point(&[], ((0, 0), (10, 0)), 0, (4, 4)),
        vec![(0, 0), (4, 4), (10, 0)]
    );
    assert_eq!(without_point(&shape, 1), Ok(vec![(0, 0), (10, 0)]));
    assert!(without_point(&shape, 2).is_err());
}

#[test]
fn dragging_a_shape_point_bends_the_road_in_one_undo_step() {
    let (mut state, _dir) = state();
    let roads = &state.world.doc.world().roads;
    // Ground lines are edited by their nodes, not by dragging the map shape.
    let road = roads
        .iter()
        .position(|r| r.line.is_empty() && r.shape.len() > 2)
        .expect("a traced road with an inner point");
    let p = roads[road].shape[1];
    state.world.table = WorldTable::Roads;
    state.world.road = Some(road);
    state.world.map.zoom = 6.0;
    state.world.map.look_at((p.0 as f32, p.1 as f32));
    let mut screen = Screen::new();
    screen.frame(&mut state, Vec::new());
    let start = state
        .world
        .map
        .to_screen(state.world.map.rect.unwrap(), (p.0 as f32, p.1 as f32));
    screen.move_to(&mut state, start);
    screen.press(&mut state, start, true);
    for step in 1..=5 {
        screen.move_to(&mut state, start + egui::vec2(6.0 * step as f32, 0.0));
    }
    screen.press(&mut state, start + egui::vec2(30.0, 0.0), false);

    // At zoom 6, 30 screen points are 5 map pixels.
    assert_eq!(state.world.doc.world().roads[road].shape[1], (p.0 + 5, p.1));
    assert!(state.status.contains("Moved point 1"), "{}", state.status);
    assert_eq!(state.world.doc.undo(), Ok(true));
    assert_eq!(state.world.doc.world().roads[road].shape[1], p);
}

#[test]
fn dragging_a_place_moves_its_dot_in_one_undo_step() {
    let (mut state, _dir) = state();
    let mut screen = Screen::new();
    screen.frame(&mut state, Vec::new());
    let start = dot(&state, "atzhaim");
    screen.move_to(&mut state, start);
    screen.press(&mut state, start, true);
    for step in 1..=4 {
        screen.move_to(
            &mut state,
            start + egui::vec2(10.0 * step as f32, 5.0 * step as f32),
        );
    }
    screen.press(&mut state, start + egui::vec2(40.0, 20.0), false);

    // At zoom 1 a screen point is a map pixel.
    assert_eq!(state.world.doc.layout().get("atzhaim"), Some(&(1426, 1074)));
    assert_eq!(state.world.place, Some(place_index(&state, "atzhaim")));
    assert_eq!(dot(&state, "atzhaim"), start + egui::vec2(40.0, 20.0));
    assert!(state.world.doc.is_dirty());
    assert!(state.status.contains("Moved atzhaim"), "{}", state.status);

    assert_eq!(state.world.doc.undo(), Ok(true));
    assert_eq!(state.world.doc.layout().get("atzhaim"), Some(&(1386, 1054)));
    assert!(!state.world.doc.is_dirty());
}

#[test]
fn dragging_the_empty_map_pans_it() {
    let (mut state, _dir) = state();
    let mut screen = Screen::new();
    screen.frame(&mut state, Vec::new());
    let empty = egui::pos2(60.0, 700.0);
    let before = state.world.map.centre;
    screen.move_to(&mut state, empty);
    screen.press(&mut state, empty, true);
    screen.move_to(&mut state, empty + egui::vec2(20.0, 0.0));
    screen.move_to(&mut state, empty + egui::vec2(40.0, 0.0));
    screen.press(&mut state, empty + egui::vec2(40.0, 0.0), false);
    assert!(state.world.map.centre.x < before.x - 30.0);
    assert!(!state.world.doc.is_dirty());
}

#[test]
fn the_road_tool_joins_the_two_places_clicked() {
    let (mut state, _dir) = state();
    let mut screen = Screen::new();
    screen.frame(&mut state, Vec::new());
    state.world.map.tool = MapTool::Road;
    // Both places in view.
    state.world.map.look_at((1580.0, 760.0));
    screen.frame(&mut state, Vec::new());
    let roads = state.world.doc.world().roads.len();
    let coplahaim = dot(&state, "coplahaim");
    let khoratzh = dot(&state, "khoratzh");
    screen.click(&mut state, coplahaim);
    assert_eq!(
        state.world.map.road_from,
        Some(place_index(&state, "coplahaim"))
    );
    screen.click(&mut state, khoratzh);

    let world = state.world.doc.world();
    assert_eq!(world.roads.len(), roads + 1, "{}", state.status);
    let road = &world.roads[roads];
    assert_eq!(
        (road.from.as_str(), road.to.as_str()),
        ("coplahaim", "khoratzh")
    );
    // (1594, 794) to (1578, 662) is about 133 pixels: 42 leagues.
    assert_eq!(road.leagues, Distance::from_leagues(42));
    assert_eq!(state.world.road, Some(roads));

    // A click on the empty map stops the tool.
    screen.click(&mut state, egui::pos2(60.0, 700.0));
    assert_eq!(state.world.map.road_from, None);
}

#[test]
fn a_click_picks_a_place_or_a_road() {
    let (mut state, _dir) = state();
    let mut screen = Screen::new();
    screen.frame(&mut state, Vec::new());
    let heedhaim = dot(&state, "heedhaim");
    screen.click(&mut state, heedhaim);
    assert_eq!(state.world.table, WorldTable::Places);
    assert_eq!(state.world.place, Some(place_index(&state, "heedhaim")));

    // Half way along the road from Sthepenhall to Ayin-lil, which has no
    // shape, so it is drawn straight.
    let middle = dot(&state, "sthepenhall").lerp(dot(&state, "ayin-lil"), 0.5);
    screen.click(&mut state, middle);
    assert_eq!(state.world.table, WorldTable::Roads);
    let road = &state.world.doc.world().roads[state.world.road.unwrap()];
    assert_eq!(
        (road.from.as_str(), road.to.as_str()),
        ("sthepenhall", "ayin-lil")
    );
    assert!(!state.world.doc.is_dirty());
}
