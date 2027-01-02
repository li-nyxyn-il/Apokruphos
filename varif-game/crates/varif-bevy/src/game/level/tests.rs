use super::*;
use crate::game::testing::{but_for_idling, first_leg};
use crate::game::travel::{stop_before_dark, DuskHalt, SelectedPlace};
use crate::game::InsertWorld;
use crate::render::camera::WorldCamera;
use crate::render::hud::{ButtonLabel, HudButton};
use crate::render::view3d::ground::ViewFocus;
use crate::render::view3d::strategy::{StrategyHud, StrategySpots, StrategyView};
use crate::VarifGamePlugins;
use bevy::camera::Projection;
use bevy::time::TimeUpdateStrategy;
use bevy::window::{PrimaryWindow, WindowResolution};
use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;
use varif_core::chunk::cells_join;
use varif_core::{
    Chunk, ChunkCoord, Command, CommandError, Event, GameMinutes, RoadNet, World as CoreWorld,
};

/// Records every `CoreEvent` emitted in order.
#[derive(Resource, Default)]
struct SeenEvents(Vec<Event>);

fn record_events(mut incoming: MessageReader<CoreEvent>, mut seen: ResMut<SeenEvents>) {
    seen.0.extend(incoming.read().map(|e| e.0.clone()));
}

fn three_d_app() -> App {
    three_d_app_with(first_leg())
}

pub(crate) fn three_d_app_with(world: VarifWorld) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        VarifGamePlugins { view: View::ThreeD },
    ))
    .init_resource::<SeenEvents>()
    .init_resource::<ButtonInput<MouseButton>>()
    .init_resource::<ButtonInput<KeyCode>>()
    .add_message::<bevy::input::mouse::MouseWheel>()
    .init_asset::<Image>()
    .init_asset::<Mesh>()
    .init_asset::<StandardMaterial>()
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        100,
    )))
    .add_systems(Update, record_events.after(GameSet::Command))
    .insert_world(world);
    app.world_mut().spawn((
        Window {
            resolution: WindowResolution::new(1920, 1080).with_scale_factor_override(1.0),
            ..default()
        },
        PrimaryWindow,
    ));
    app.update();
    app.world_mut()
        .resource_mut::<NextState<Mode>>()
        .set(Mode::Strategic);
    for _ in 0..4 {
        app.update();
    }
    app
}

pub(crate) fn press_hud(app: &mut App, action: HudAction) {
    app.world_mut().write_message(action);
    app.update();
}

fn send_level(app: &mut App, action: LevelAction) {
    app.world_mut().write_message(action);
    app.update();
}

fn refused(app: &App) -> Vec<CommandError> {
    let messages = app.world().resource::<Messages<CommandRefused>>();
    let mut cursor = messages.get_cursor();
    cursor.read(messages).map(|r| r.0.clone()).collect()
}

fn hud_string(app: &mut App) -> String {
    let world = app.world_mut();
    world
        .query_filtered::<&Text, With<StrategyHud>>()
        .single(world)
        .expect("one strategy hud")
        .0
        .clone()
}

fn toggle_map_button(app: &mut App) -> (bool, String) {
    let world = app.world_mut();
    let (node, children) = world
        .query::<(&HudButton, &Node, &Children)>()
        .iter(world)
        .find(|(btn, _, _)| btn.0 == HudAction::ToggleMap)
        .map(|(_, node, children)| (node.display != Display::None, children.to_vec()))
        .expect("ToggleMap button exists");
    let label = children
        .into_iter()
        .find_map(|c| {
            world
                .query_filtered::<&Text, With<ButtonLabel>>()
                .get(world, c)
                .ok()
                .map(|t| t.0.clone())
        })
        .unwrap_or_default();
    (node, label)
}

/// The first-person view's width buttons show on the ground in first person
/// only, and say how wide the view is.
#[test]
fn the_view_width_buttons_show_in_first_person_on_the_ground() {
    use crate::render::view3d::rig::RigMode;
    let path = std::env::temp_dir().join(format!("varif-width-{}.ron", std::process::id()));
    let mut app = three_d_app();
    app.insert_resource(crate::settings::SettingsPath(path.clone()));
    let words = |app: &mut App| -> Vec<String> {
        let world = app.world_mut();
        let shown: Vec<Entity> = world
            .query::<(&HudButton, &Node, &Children)>()
            .iter(world)
            .filter(|(button, node, _)| {
                matches!(button.0, HudAction::NarrowView | HudAction::WidenView)
                    && node.display != Display::None
            })
            .flat_map(|(_, _, children)| children.to_vec())
            .collect();
        let mut labels = world.query_filtered::<&Text, With<ButtonLabel>>();
        shown
            .into_iter()
            .filter_map(|child| labels.get(world, child).ok())
            .map(|text| text.0.clone())
            .collect()
    };
    let look = |app: &mut App, mode| {
        app.world_mut().resource_mut::<CameraRig>().set_mode(mode);
        app.update();
    };
    assert!(app.world().resource::<ActiveBubble>().is_dropped_in());
    assert!(words(&mut app).is_empty(), "not in third person");
    look(&mut app, RigMode::FirstPerson);
    assert_eq!(words(&mut app), ["Narrower view", "Wider view (75 deg)"]);
    press_hud(&mut app, HudAction::WidenView);
    assert_eq!(words(&mut app), ["Narrower view", "Wider view (80 deg)"]);
    look(&mut app, RigMode::ThirdPerson);
    assert!(words(&mut app).is_empty());
    look(&mut app, RigMode::FirstPerson);
    press_hud(&mut app, HudAction::ToggleMap);
    app.update();
    assert!(words(&mut app).is_empty(), "not on the map");
    let _ = std::fs::remove_file(path);
}

/// Shortest walkable cell-by-cell path along the shaped road from `from`
/// toward `to`, starting at `start`, up to `max_steps` steps forward
/// (stopping early if `to`'s gate is reached).
fn road_path_from(
    gen: &WorldGen,
    from: &str,
    to: &str,
    start: WorldCell,
    max_steps: usize,
) -> Vec<WorldCell> {
    let line = gen.roads.line(from, to).unwrap().clone();
    let reversed = line.from != from;
    let end = if reversed { line.start() } else { line.end() };
    let track = varif_core::RoadTrack::of(&line);
    let len = track.length();
    let along_of = |c: WorldCell| {
        let s = track.nearest(c);
        if reversed {
            len - s
        } else {
            s
        }
    };
    let min_along = along_of(start) - 12;
    let only = RoadNet { lines: vec![line] };
    let mut chunks: BTreeMap<ChunkCoord, Chunk> = BTreeMap::new();
    let mut cell_of = |c: WorldCell| {
        let (x, y) = c.in_chunk();
        let chunk = chunks
            .entry(c.chunk())
            .or_insert_with(|| gen.chunk(c.chunk()));
        (chunk.height(x, y), chunk.flags(x, y))
    };
    let mut parent: BTreeMap<WorldCell, WorldCell> = BTreeMap::new();
    let mut depth: BTreeMap<WorldCell, usize> = BTreeMap::new();
    let mut queue = VecDeque::from([start]);
    parent.insert(start, start);
    depth.insert(start, 0);
    let mut target = start;
    let mut best_along = along_of(start);
    while let Some(c) = queue.pop_front() {
        let d = depth[&c];
        let a = along_of(c);
        if a > best_along {
            best_along = a;
            target = c;
        }
        if c == end {
            target = end;
            break;
        }
        if d >= max_steps {
            continue;
        }
        for n in [
            c.offset(1, 0),
            c.offset(-1, 0),
            c.offset(0, 1),
            c.offset(0, -1),
        ] {
            if parent.contains_key(&n) || !(only.is_road(n) || n == end) {
                continue;
            }
            if along_of(n) < min_along {
                continue;
            }
            if cells_join(cell_of(c), cell_of(n)) {
                parent.insert(n, c);
                depth.insert(n, d + 1);
                queue.push_back(n);
            }
        }
    }
    let mut path = vec![target];
    while *path.last().unwrap() != start {
        path.push(parent[path.last().unwrap()]);
    }
    path.reverse();
    assert!(
        path.len() > 1,
        "road advances from {start:?} toward {end:?}"
    );
    path
}

/// A party dropped in at Yhlgrym's market, in a fight with someone near it, in
/// real time or by rounds.
fn fight_at_the_market(live: bool) -> App {
    let mut world = first_leg();
    let at = world.find_place("yhlgrym").unwrap();
    world.party_site = world.place(at).unwrap().find_site("market");
    world.party_at = at;
    world.party_pos = None;
    for member in world.people.iter_mut().filter(|p| p.in_party) {
        member.at = at;
    }
    let mut app = three_d_app_with(world);
    assert!(app.world().resource::<ActiveBubble>().is_dropped_in());
    let world = &app.world().resource::<GameWorld>().0;
    let foe = world
        .nearby_npcs()
        .into_iter()
        .find(|&id| !world.person(id).unwrap().in_party)
        .expect("someone nearby");
    app.world_mut()
        .resource_mut::<Settings>()
        .set_fights_live(live);
    app.world_mut()
        .write_message(crate::game::GameCommand(Command::BeginFight {
            person: foe,
        }));
    app.update();
    app
}

/// The fight in real time that `app` is in.
fn live(app: &App) -> varif_core::combat::live::Live {
    let world = &app.world().resource::<GameWorld>().0;
    world.fight.as_ref().unwrap().live.clone().expect("live")
}

/// Holds `key` down for `frames`, pressed only in the first.
fn press_for(app: &mut App, key: KeyCode, frames: u32) {
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(key);
    for _ in 0..frames {
        app.update();
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.clear();
    }
    let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
    keys.release(key);
    keys.clear();
}

/// In real time the player walks and strikes with the world's own keys, and
/// Space stops it all and lets the camera loose.
#[test]
fn a_fight_in_real_time_goes_on_round_the_player_until_it_is_paused() {
    use crate::game::skirmish::{bearing, cells_of};
    use crate::render::view3d::skirmish::FreeCamera;
    use varif_core::combat::live::Doing;
    let mut app = fight_at_the_market(true);
    let me = |app: &App| {
        let live = live(app);
        live.bodies[&live.player.unwrap()]
    };
    app.update();
    let began = me(&app).at;
    press_for(&mut app, KeyCode::KeyS, 10);
    assert!(
        me(&app).at.distance(began) > 1024,
        "over a cell in a second"
    );
    app.world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .press(MouseButton::Left);
    app.update();
    assert!(matches!(me(&app).doing, Doing::Winding { .. }));
    // One hand at a time: the arms go out once the blow is done.
    app.world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .reset_all();
    for (key, words) in [(KeyCode::KeyQ, "a ward"), (KeyCode::KeyX, "a name")] {
        for _ in 0..60 {
            app.update();
        }
        press_for(&mut app, key, 1);
        let says = matches!(me(&app).doing, Doing::Speaking { .. });
        assert!(says, "{words}: {:?}", me(&app).doing);
    }
    for _ in 0..60 {
        app.update();
    }
    press_for(&mut app, KeyCode::KeyE, 1);
    assert!(matches!(me(&app).doing, Doing::Grabbing { .. }));

    press_for(&mut app, KeyCode::Space, 1);
    let stopped = live(&app);
    for _ in 0..10 {
        app.update();
    }
    assert_eq!(live(&app), stopped);
    assert_eq!(app.world().resource::<FreeCamera>().share, 1.0);
    press_for(&mut app, KeyCode::Space, 5);
    assert!(live(&app).tick > stopped.tick);
    assert_eq!(app.world().resource::<FreeCamera>().share, 0.0);

    // The view is held on a foe while the player walks past them.
    press_for(&mut app, KeyCode::Tab, 5);
    let locked = |app: &App| app.world().resource::<Skirmish>().lock;
    let foe = locked(&app).expect("someone to lock onto");
    press_for(&mut app, KeyCode::KeyD, 10);
    let cells = |key| cells_of(live(&app).bodies[&key].at);
    let (mine, theirs) = (cells(live(&app).player.unwrap()), cells(foe));
    let yaw = app.world().resource::<CameraRig>().yaw;
    let off = (bearing(mine, theirs) - yaw + 180.0).rem_euclid(360.0) - 180.0;
    assert!(off.abs() < 35.0, "{off} degrees off");
    press_for(&mut app, KeyCode::Tab, 1);
    assert_eq!(locked(&app), None);
}

/// Locking onto a foe and letting them go again, over and over, never stops
/// the player who walks meanwhile, nor the fight, nor mouse look.
#[test]
fn the_player_walks_on_as_they_lock_onto_a_foe() {
    use crate::render::view3d::look::PointerMode;
    let mut app = fight_at_the_market(true);
    app.update();
    let at = |app: &App| {
        let live = live(app);
        live.bodies[&live.player.unwrap()].at
    };
    let mut locks = 0;
    for n in 0..40 {
        // To and fro, so as not to run into a stall.
        let way = [KeyCode::KeyS, KeyCode::KeyW][n / 2 % 2];
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.press(way);
        keys.press(KeyCode::Tab);
        let began = at(&app);
        for _ in 0..3 {
            app.update();
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .clear();
        }
        assert!(at(&app).distance(began) > 0, "stands still, press {n}");
        let skirmish = app.world().resource::<Skirmish>();
        assert!(!skirmish.paused);
        locks += usize::from(skirmish.lock.is_some());
        assert_eq!(*app.world().resource::<PointerMode>(), PointerMode::Look);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset_all();
    }
    assert_eq!(locks, 20);
}

/// Shift gets the player over the ground twice as fast in a fight, and a
/// little faster than walking once they are spent.
#[test]
fn shift_sprints_in_a_fight() {
    let mut app = fight_at_the_market(true);
    app.update();
    let at = |app: &App| {
        let live = live(app);
        live.bodies[&live.player.unwrap()].at
    };
    let shift = |app: &mut App, down: bool| {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        if down {
            keys.press(KeyCode::ShiftLeft);
        } else {
            keys.release(KeyCode::ShiftLeft);
        }
    };
    let mut far = |sprint: bool, spent: bool| {
        shift(&mut app, sprint);
        let player = live(&app).player.unwrap();
        let mut game = app.world_mut().resource_mut::<GameWorld>();
        let fight = &mut game.0.fight.as_mut().unwrap().fight;
        fight.fighters.get_mut(&player).unwrap().fatigue = if spent { 0 } else { 100 };
        let began = at(&app);
        // Not so far as to run into a stall.
        press_for(&mut app, KeyCode::KeyS, 3);
        let far = at(&app).distance(began);
        press_for(&mut app, KeyCode::KeyW, 3);
        far
    };
    let walked = far(false, false);
    let (sprinted, spent) = (far(true, false), far(true, true));
    assert!(sprinted * 10 >= walked * 18, "{sprinted} for {walked}");
    assert!(
        spent * 10 > walked * 11 && spent * 10 < walked * 15,
        "{spent} for {walked}"
    );
}

/// The pages open in the middle of a fight, which waits for them, and the
/// player changes weapons by the key and on the packs page.
#[test]
fn the_player_changes_weapons_and_reads_pages_in_a_fight() {
    use crate::game::travel::{JournalOpen, PackOpen, PylgrymOpen, SettingsOpen};
    use crate::render::view3d::arms::Held;
    use crate::render::view3d::look::PointerMode;
    use crate::render::view3d::skirmish::HeldShape;
    use varif_core::combat::live::Doing;
    use varif_core::{trade_book, EquipSlot};
    let mut app = fight_at_the_market(true);
    app.update();
    let held = |app: &App| {
        let world = &app.world().resource::<GameWorld>().0;
        let sheet = world.player().unwrap().sheet.as_ref().unwrap();
        sheet.held_weapon().map(|item| item.name.clone())
    };
    let mut game = app.world_mut().resource_mut::<GameWorld>();
    let player = game.0.player_id().unwrap();
    for sheet in game.0.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.inventory.retain(|item| item.weapon().is_none());
    }
    let sheet = game.0.people[player.index()].sheet.as_mut().unwrap();
    sheet
        .equipped
        .retain(|worn| worn.slot != EquipSlot::MainHand && worn.slot != EquipSlot::OffHand);
    for key in ["sword", "long-bow"] {
        let good = trade_book().good(key).unwrap();
        sheet.inventory.push(good.item.clone());
    }

    press_for(&mut app, KeyCode::KeyZ, 1);
    assert_eq!(held(&app).as_deref(), Some("Long Bow"));
    let me = |app: &App| {
        let live = live(app);
        live.bodies[&live.player.unwrap()]
    };
    app.update();
    assert!(me(&app).handling.shot.is_some());
    app.update();
    let player = live(&app).player.unwrap();
    let mut shapes = app.world_mut().query::<&HeldShape>();
    let seen = shapes.iter(app.world()).find(|shape| shape.0 == player);
    assert_eq!(seen.map(|shape| shape.1), Some(Held::Bow));
    assert!(matches!(me(&app).doing, Doing::Changing { .. }));
    press_for(&mut app, KeyCode::KeyZ, 1);
    assert_eq!(held(&app).as_deref(), Some("Sword"));

    // Each page opens, everything waits, and closing it goes straight back.
    let open = |app: &App| {
        let world = app.world();
        [
            world.resource::<PackOpen>().0.is_some(),
            world.resource::<JournalOpen>().0,
            world.resource::<SettingsOpen>().0,
            world.resource::<PylgrymOpen>().0,
        ]
    };
    for (n, key) in [KeyCode::KeyI, KeyCode::KeyJ, KeyCode::KeyO]
        .into_iter()
        .enumerate()
    {
        press_for(&mut app, key, 1);
        let stopped = live(&app).tick;
        for _ in 0..5 {
            app.update();
        }
        let mut only = [false; 4];
        only[n] = true;
        assert_eq!(open(&app), only);
        assert_eq!(live(&app).tick, stopped, "{key:?}");
        assert_eq!(*app.world().resource::<PointerMode>(), PointerMode::Cursor);
        press_for(&mut app, KeyCode::Escape, 1);
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(open(&app), [false; 4]);
        assert!(live(&app).tick > stopped);
        assert_eq!(*app.world().resource::<PointerMode>(), PointerMode::Look);
    }
    // L lets go whoever runs, so the Pylgrym's page has its button.
    press_for(&mut app, KeyCode::KeyL, 1);
    app.update();
    assert_eq!(open(&app), [false; 4]);
    app.world_mut().write_message(HudAction::Pylgrym);
    app.update();
    app.update();
    assert_eq!(open(&app), [false, false, false, true]);
}

/// The keys and the mouse tell the player's people what to do, and one who is
/// chosen is told alone.
#[test]
fn the_player_tells_their_people_what_to_do_in_a_fight() {
    use crate::input::PointerGesture;
    use crate::render::camera::{CanvasFit, CanvasSize, CanvasSubPixel, PERSPECTIVE_FOV_DEGREES};
    use crate::render::view3d::look::PointerMode;
    use crate::render::view3d::skirmish::LOOKS_AT;
    use crate::render::view3d::tactical::{canvas_point, FighterShape};
    use varif_core::combat::live::Style;
    let mut app = fight_at_the_market(true);
    app.update();
    let friend = {
        let live = live(&app);
        let world = &app.world().resource::<GameWorld>().0;
        let fight = &world.fight.as_ref().unwrap().fight;
        let mut all = live.bodies.keys().copied();
        all.find(|key| live.takes_orders(fight, *key)).unwrap()
    };
    let orders = |app: &App| live(app).bodies[&friend].orders;
    assert_eq!(orders(&app).style, Style::Press);
    press_for(&mut app, KeyCode::Digit3, 1);
    app.update();
    assert_eq!(orders(&app).style, Style::Hold);
    press_for(&mut app, KeyCode::KeyF, 1);
    app.update();
    let foe = orders(&app).strike.expect("sent at the foe in view");
    press_for(&mut app, KeyCode::Digit2, 1);
    app.update();
    assert_eq!(
        (orders(&app).style, orders(&app).strike),
        (Style::Close, None)
    );

    press_for(&mut app, KeyCode::Space, 40);
    assert_eq!(*app.world().resource::<PointerMode>(), PointerMode::Cursor);
    let mut shapes = app.world_mut().query::<(&FighterShape, &Transform)>();
    let mut shapes = shapes.iter(app.world());
    let there = shapes.find(|(shape, _)| shape.0 == foe).unwrap().1;
    let middle = there.translation + Vec3::Y * LOOKS_AT;
    let mut cameras = app
        .world_mut()
        .query_filtered::<&Transform, With<WorldCamera>>();
    let camera = *cameras.single(app.world()).unwrap();
    let size = app.world().resource::<CanvasSize>().0;
    let slide = app.world().resource::<CanvasSubPixel>().0;
    let at = canvas_point(middle, size, slide, PERSPECTIVE_FOV_DEGREES, &camera);
    let fit = *app.world().resource::<CanvasFit>();
    let at = at * fit.scale as f32 + fit.offset.as_vec2();
    app.world_mut()
        .write_message(PointerGesture::RightTap { at });
    app.update();
    app.update();
    assert_eq!(orders(&app).strike, Some(foe));

    // What they were told lasts past the fight, though not whom to go for.
    press_for(&mut app, KeyCode::KeyG, 1);
    assert_eq!(app.world().resource::<Skirmish>().chosen, Some(friend));
    let world = &app.world().resource::<GameWorld>().0;
    assert_eq!(world.fight_styles.values().next(), Some(&Style::Close));
}

#[test]
fn a_fight_by_rounds_begun_dropped_in_is_fought_on_the_ground() {
    let mut app = fight_at_the_market(false);
    let fight = &app.world().resource::<GameWorld>().0.fight;
    assert!(fight.as_ref().unwrap().fight.grid.origin.is_some());

    // The camera eases to the fight view; a click on a free cell of
    // the ground plans a move there.
    use crate::render::view3d::tactical::{canvas_point, TacticalView};
    let world = app.world().resource::<GameWorld>().0.clone();
    let fight = &world.fight.as_ref().unwrap().fight;
    let corner = fight.grid.origin.unwrap();
    let taken: Vec<_> = fight.fighters.values().map(|f| f.cell).collect();
    let lead = fight
        .fighters
        .values()
        .find(|f| f.side == varif_core::combat::Side::PARTY)
        .unwrap()
        .cell;
    let target = [(1, 0), (0, 1), (-1, 0), (0, -1)]
        .map(|(dx, dy)| varif_core::combat::Cell::new(lead.x + dx, lead.y + dy))
        .into_iter()
        .find(|c| fight.grid.walkable(*c) && !taken.contains(c))
        .expect("a free cell next to the party");
    let cell = WorldCell::new(corner.x + target.x, corner.y + target.y);
    // The ground streams in on background tasks: wait for the field's
    // cell, for the camera to finish easing, and for the streaming to
    // finish. The camera stands on the ground (`rig::ground_height`), so
    // a chunk arriving between the aim and the tap would move it and the
    // tap would miss. A deadline, not a count of updates, so a busy test
    // machine gets the same wall-clock time.
    let mut height = None;
    let mut last_camera = None;
    let deadline = std::time::Instant::now() + Duration::from_secs(120);
    while std::time::Instant::now() < deadline {
        app.update();
        let stream = app
            .world()
            .resource::<crate::render::view3d::ground::TerrainStream>();
        height = stream.streamer.chunk(cell.chunk()).map(|chunk| {
            let (x, y) = cell.in_chunk();
            chunk.height(x, y)
        });
        let streaming = stream.streamer.in_flight() > 0;
        let camera = app
            .world_mut()
            .query_filtered::<&Transform, With<crate::render::camera::WorldCamera>>()
            .single(app.world())
            .ok()
            .copied();
        let settled = !streaming && camera.is_some() && camera == last_camera;
        last_camera = camera;
        if height.is_some() && settled && app.world().resource::<TacticalView>().blend == 1.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let height = height.expect("the field's ground is built");
    let origin = *app
        .world()
        .resource::<crate::render::view3d::ground::GroundOrigin>();
    let point = crate::render::view3d::ground::cell_position(cell, f32::from(height), origin);
    let camera = *app
        .world_mut()
        .query_filtered::<&Transform, With<crate::render::camera::WorldCamera>>()
        .single(app.world())
        .unwrap();
    let fit = *app.world().resource::<crate::render::camera::CanvasFit>();
    let size = app
        .world()
        .resource::<crate::render::camera::CanvasSize>()
        .0;
    let slide = app
        .world()
        .resource::<crate::render::camera::CanvasSubPixel>()
        .0;
    let on_canvas = canvas_point(
        point,
        size,
        slide,
        crate::render::camera::PERSPECTIVE_FOV_DEGREES,
        &camera,
    );
    let at = on_canvas * fit.scale as f32 + fit.offset.as_vec2();
    app.world_mut()
        .write_message(crate::input::PointerGesture::Tap { at });
    app.update();
    let book = app.world().resource::<crate::render::fight::PlanBook>();
    let chosen = book.selected.unwrap();
    assert_eq!(book.path(fight, chosen).last(), Some(&target));

    // Everyone on the ground has a tag, and those in view show it.
    use crate::render::view3d::fight_tags::FighterTag;
    let world = app.world_mut();
    let mut tags = world.query::<(&FighterTag, &Node)>();
    assert_eq!(tags.iter(world).count(), fight.fighters.len());
    let up = |node: &Node| node.display != Display::None;
    assert!(tags.iter(world).any(|(_, node)| up(node)));
}

#[test]
fn a_save_reloads_to_the_same_world_and_bubble() {
    let mut app = three_d_app();
    let scratch = std::env::temp_dir().join(format!("varif-save-{}.ron", std::process::id()));
    app.insert_resource(super::super::save::SavePath(scratch.clone()));
    assert!(app.world().resource::<ActiveBubble>().is_dropped_in());
    let world = app.world().resource::<GameWorld>().0.clone();
    let bubble = app.world().resource::<ActiveBubble>().0.clone();
    app.world_mut()
        .write_message(super::super::save::SaveAction::Save);
    app.update();

    // Off the ground with the map up, so the state differs, then load.
    press_hud(&mut app, HudAction::ToggleMap);
    app.world_mut().resource_mut::<ActiveBubble>().0 = None;
    app.update();
    assert!(app.world().resource::<StrategyView>().active);
    app.world_mut()
        .write_message(super::super::save::SaveAction::Load);
    app.update();
    app.update();
    std::fs::remove_file(&scratch).ok();

    assert_eq!(app.world().resource::<GameWorld>().0, world);
    assert_eq!(app.world().resource::<ActiveBubble>().0, bubble);
    assert!(!app.world().resource::<StrategyView>().active);
}

/// Loaded from the title too, the party stands on the ground where it was
/// saved, off the cell a new arrival drops in at.
#[test]
fn a_save_loaded_from_the_title_puts_the_party_back_where_it_stood() {
    use super::super::save::{SaveAction, SavePath};
    let mut app = three_d_app();
    let scratch = std::env::temp_dir().join(format!("varif-title-{}.ron", std::process::id()));
    app.insert_resource(SavePath(scratch.clone()));
    let mut active = app.world_mut().resource_mut::<ActiveBubble>();
    let bubble = active.0.as_mut().unwrap();
    let start = bubble.party;
    bubble.party = [(1, 0), (0, 1), (-1, 0), (0, -1)]
        .map(|(dx, dy)| start.offset(dx, dy))
        .into_iter()
        .find(|&c| {
            bubble
                .cell(c)
                .is_some_and(|(_, f)| varif_core::cell_walkable(f))
        })
        .unwrap();
    let stood = bubble.party;
    app.world_mut().write_message(SaveAction::Save);
    app.update();
    let mode = |app: &App| *app.world().resource::<State<Mode>>().get();
    app.world_mut().write_message(SaveAction::NewGame);
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(mode(&app), Mode::Title);
    assert!(!app.world().resource::<ActiveBubble>().is_dropped_in());

    app.world_mut().write_message(SaveAction::Load);
    for _ in 0..4 {
        app.update();
    }
    std::fs::remove_file(&scratch).ok();
    assert_eq!(mode(&app), Mode::Place);
    let bubble = app.world().resource::<ActiveBubble>().0.as_ref();
    assert_eq!(bubble.map(|b| b.party), Some(stood));
}

/// A party dropped in on the road from Yhlgrym to Atzhaim, with one creature
/// of a species a few cells east of it and no other.
fn roadside_with(def: &str, time_mode: varif_core::TimeMode) -> App {
    let mut world = first_leg();
    let at = |world: &VarifWorld, key| world.find_place(key).unwrap();
    let (from, to) = (at(&world, "yhlgrym"), at(&world, "atzhaim"));
    let road = *world.road_between(from, to).unwrap();
    world.party_at = from;
    world.party_site = None;
    world.party_pos = None;
    world.time_mode = time_mode;
    world.journey = Some(varif_core::Journey {
        from,
        to,
        length: road.length,
        walked: varif_core::Distance::from_walk_minutes(60),
        encounter_chance: 0,
        last_encounter_roll: None,
    });
    let mut app = three_d_app_with(world);
    send_level(&mut app, LevelAction::DropIn);
    let mut bubble = app.world_mut().resource_mut::<ActiveBubble>();
    let active = bubble.0.as_mut().expect("dropped in");
    let party = active.party;
    let cell = (4..12)
        .map(|dx| party.offset(dx, 0))
        .find(|&c| {
            active
                .cell(c)
                .is_some_and(|(_, f)| varif_core::cell_walkable(f))
        })
        .unwrap();
    active.mobs = vec![varif_core::MobInstance {
        uid: varif_core::MobUid(1),
        def: varif_core::MobId::new(def),
        cell,
        home: active.centre,
        state: varif_core::MobState::Idle,
    }];
    app
}

/// Wolves near a party that stands still on the road come at it as the
/// real-time clock runs, and the fight is on the ground.
#[test]
fn creatures_come_at_a_standing_party_in_real_time() {
    let mut app = roadside_with("wolf", varif_core::TimeMode::RealTime);
    // A game second a real second: a tenth of one each update.
    for _ in 0..600 {
        app.update();
        if app.world().resource::<GameWorld>().0.fight.is_some() {
            break;
        }
    }
    let fight = &app.world().resource::<GameWorld>().0.fight;
    let fight = &fight.as_ref().expect("the wolf attacks").fight;
    assert!(fight.grid.origin.is_some());
}

/// H hunts the animal in sight, on the ground it stood on. A wraith is no
/// game, and the HUD says there is nothing to hunt.
#[test]
fn h_hunts_the_nearest_animal_in_sight() {
    let press_h = |app: &mut App| {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.press(KeyCode::KeyH);
        app.update();
        app.update();
    };
    let mut app = roadside_with("deer", varif_core::TimeMode::TurnBased);
    press_h(&mut app);
    let fight = app.world().resource::<GameWorld>().0.fight.clone();
    let fight = fight.expect("the hunt is on");
    assert!(matches!(
        fight.cause,
        varif_core::combat::FightCause::Hunt { .. }
    ));
    assert!(fight.fight.grid.origin.is_some());
    let bubble = &app.world().resource::<ActiveBubble>().0;
    assert!(bubble.as_ref().unwrap().mobs.is_empty());

    let mut app = roadside_with("mahni", varif_core::TimeMode::TurnBased);
    press_h(&mut app);
    assert!(app.world().resource::<GameWorld>().0.fight.is_none());
    let note = app.world().resource::<HudNote>().0.clone();
    assert_eq!(note.as_deref(), Some("There is nothing to hunt in sight."));
}

#[test]
fn can_drop_in_follows_rules() {
    let mut world = first_leg();
    let gen = built_in_ground(world.game_seed());
    assert!(can_drop_in(&world, &gen), "Sthepenhall has a town grid");

    let falls = world.find_place("falls").unwrap();
    world
        .apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(1),
        })
        .unwrap();
    assert!(
        can_drop_in(&world, &gen),
        "Sthepenhall-Falls road is shaped"
    );

    world.apply(Command::MakeCamp).unwrap();
    assert!(can_drop_in(&world, &gen), "a camp stands in the world");
}

/// Walking goes any way the camera faces, and the core hears one step
/// per cell crossed: taken, refused (held at the edge, sliding along
/// it, not retried), or overtaken by the party moving elsewhere. Each
/// step pays for the distance walked, so a diagonal costs its length.
#[test]
fn free_walk_moves_any_way_and_steps_the_core_at_each_cell() {
    assert_eq!(walk_direction(0.0, 0.0, 0.0), None);
    let north_east = walk_direction(1.0, 0.0, 45.0).unwrap();
    assert!((north_east - Vec2::new(1.0, -1.0).normalize()).length() < 1e-5);
    assert!((walk_direction(1.0, 1.0, 0.0).unwrap().length() - 1.0).abs() < 1e-5);

    let cost = |_| Some(8);
    let start = WorldCell::new(10, 10);
    let mut walk = FreeWalk::default();
    walk.settle(start);
    // Inside the cell: moves, no step.
    assert_eq!(walk.advance(Vec2::new(0.3, -0.2), cost), None);
    assert_eq!(walk.offset, Vec2::new(0.3, -0.2));
    // Over the east edge: one step east, taken.
    let east = start.offset(1, 0);
    assert_eq!(walk.advance(Vec2::new(0.3, 0.0), cost).unwrap().0, east);
    walk.settle(east);
    assert_eq!(walk.cell, Some(east));
    assert!((walk.offset - Vec2::new(-0.4, -0.2)).length() < 1e-5);

    // Over the north edge: refused, so held short of it and not tried
    // again while sliding along it, until walking back from it.
    let north = east.offset(0, -1);
    assert_eq!(walk.advance(Vec2::new(0.0, -0.4), cost).unwrap().0, north);
    walk.settle(east);
    assert_eq!(walk.offset.y, -FREE_WALK_EDGE);
    assert_eq!(walk.advance(Vec2::new(0.2, -0.2), cost), None);
    assert!((walk.offset - Vec2::new(-0.2, -0.5)).length() < 1e-5);
    walk.settle(east);
    assert_eq!(walk.advance(Vec2::new(0.0, 0.3), cost), None);
    assert_eq!(walk.advance(Vec2::new(0.0, -0.4), cost).unwrap().0, north);

    // Moved some other way: back to that cell's centre.
    walk.settle(WorldCell::new(50, 50));
    assert_eq!(walk.cell, Some(WorldCell::new(50, 50)));
    assert_eq!(walk.offset, Vec2::ZERO);

    // About 70.7 cells walked diagonally cross about 100 cells, and pay
    // for 70.7 cells, not 100.
    let (mut steps, mut paid) = (0, 0);
    for _ in 0..1000 {
        if let Some((to, quarters)) = walk.advance(Vec2::splat(0.05), cost) {
            steps += 1;
            paid += quarters.unwrap();
            walk.settle(to);
        }
    }
    assert!(steps >= 99, "{steps} cells crossed");
    let length = 1000.0 * Vec2::splat(0.05).length();
    assert!((paid as f32 - 8.0 * length).abs() < 8.0, "{paid} paid");
}

/// Walking off the grid's four ways, the party's stand-in faces the way it
/// walks on every frame, at any frame rate, and still does once it stops.
/// Its place crosses a cell edge one axis at a time, and is put back from an
/// edge it may not cross, and it used to turn with both (playtest of 23
/// Dec).
#[test]
fn the_party_faces_the_way_it_walks_on_every_frame() {
    use crate::render::view3d::party_model::PartyModel;
    let on_the_road = || roadside_with("deer", varif_core::TimeMode::TurnBased);
    let mut crossed = 0;
    for (mut app, millis, yaw) in [
        (three_d_app(), 16, 45.0_f32),
        (on_the_road(), 16, 45.0),
        (on_the_road(), 16, 200.0),
        (on_the_road(), 2, 30.0),
    ] {
        // A map that was up goes down first.
        for _ in 0..10 {
            app.update();
        }
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            millis,
        )));
        app.world_mut().resource_mut::<CameraRig>().yaw = yaw;
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyW);
        let mut cell = app.world().resource::<ActiveBubble>().party_cell();
        let walking = 1500 / millis;
        for frame in 0..walking + 5 {
            if frame == walking {
                app.world_mut()
                    .resource_mut::<ButtonInput<KeyCode>>()
                    .release(KeyCode::KeyW);
            }
            // No roaming creatures: this walk is about the party.
            let mut bubble = app.world_mut().resource_mut::<ActiveBubble>();
            bubble.0.as_mut().unwrap().mobs.clear();
            app.update();
            let now = app.world().resource::<ActiveBubble>().party_cell();
            crossed += usize::from(now != cell);
            cell = now;
            let world = app.world_mut();
            let model = world
                .query_filtered::<&Transform, With<PartyModel>>()
                .single(world)
                .unwrap();
            let faces = model.rotation * Vec3::NEG_Z;
            let (sin, cos) = yaw.to_radians().sin_cos();
            let off = faces.angle_between(Vec3::new(sin, 0.0, -cos)).to_degrees();
            assert!(
                off < 0.5,
                "frame {frame} of {millis} ms at {yaw} degrees: {off} degrees off"
            );
        }
    }
    assert!(crossed >= 10, "{crossed} cells crossed");
}

/// The map is taken out and put away where the party stands, and a leg
/// planned on it ends with the party on the ground again: map in hand on the
/// road, and put away where it was going.
#[test]
fn the_map_is_held_on_the_ground_and_travelled_by() {
    let mut world = first_leg();
    for road in &mut world.roads {
        road.encounter_chance = 0;
    }
    let mut app = three_d_app_with(world);
    let view = |app: &App| {
        let strategy = app.world().resource::<StrategyView>();
        (strategy.held, strategy.active)
    };
    let cell = |app: &App| app.world().resource::<ActiveBubble>().party_cell();
    let stood = cell(&app);
    assert!(stood.is_some(), "a game starts on the ground");
    assert_eq!(view(&app), (false, false));
    assert_eq!(toggle_map_button(&mut app), (true, "Map".to_string()));

    // Taking it out moves nobody and costs nothing.
    let before = but_for_idling(core(&app));
    press_hud(&mut app, HudAction::ToggleMap);
    app.update();
    assert_eq!(view(&app), (true, false));
    assert_eq!(cell(&app), stood);
    assert!(but_for_idling(core(&app)) == before);
    let put_away = (true, "Put away map".to_string());
    assert_eq!(toggle_map_button(&mut app), put_away);

    // The walking keys pan it.
    let centre = app.world().resource::<StrategyView>().centre;
    hold(&mut app, KeyCode::KeyA, 10);
    assert_eq!(cell(&app), stood);
    assert!(app.world().resource::<StrategyView>().centre.x < centre.x);

    // Escape puts it away.
    hold(&mut app, KeyCode::Escape, 1);
    (app.world_mut().resource_mut::<ButtonInput<KeyCode>>()).clear();
    assert_eq!(view(&app), (false, false));
    assert!(!app.world().resource::<MapOpen>().0);
    hold(&mut app, KeyCode::KeyD, 5);
    assert_ne!(cell(&app), stood, "and the keys walk again");

    // Off to the falls, a leg at a time.
    press_hud(&mut app, HudAction::ToggleMap);
    let falls = core(&app).find_place("falls").unwrap();
    app.world_mut().resource_mut::<SelectedPlace>().0 = Some(falls);
    let mut legs = 0;
    while core(&app).party_at != falls || core(&app).journey.is_some() {
        legs += 1;
        assert!(legs < 20, "never there");
        press_hud(&mut app, HudAction::Travel);
        if refused(&app).contains(&CommandError::TooTired) {
            for sheet in (app.world_mut().resource_mut::<GameWorld>().0.people)
                .iter_mut()
                .filter_map(|p| p.sheet.as_mut())
            {
                sheet.fatigue = 100;
            }
            app.update();
            app.update();
            continue;
        }
        assert_eq!(view(&app), (false, true), "nowhere to stand meanwhile");
        finish_leg(&mut app);
        assert!(cell(&app).is_some(), "on the ground after leg {legs}");
        let there = !core(&app).away() && core(&app).party_at == falls;
        assert_eq!(view(&app), (!there, false));
        let w = core(&app);
        let time = format!("{}, {:02}:{:02}", w.date, w.hour, w.minute);
        assert!(hud_string(&mut app).contains(&time), "no {time}");
    }
    assert!(legs > 1, "one leg shows only the arrival");
    assert_eq!(
        app.world().resource::<ViewFocus>().cell,
        cell(&app).unwrap()
    );
    let world = app.world_mut();
    let projection = world
        .query_filtered::<&Projection, With<WorldCamera>>()
        .single(world)
        .unwrap();
    assert!(matches!(projection, Projection::Perspective(_)));
}

/// A party with no map is told so, and cannot plan a journey on it.
#[test]
fn without_the_map_there_is_none_to_take_out() {
    let mut app = three_d_app();
    let game = &mut app.world_mut().resource_mut::<GameWorld>().0;
    for sheet in game.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        (sheet.inventory).retain(|item| item.name != varif_core::MAP_ITEM);
    }
    assert!(!core(&app).carries_map());
    press_hud(&mut app, HudAction::ToggleMap);
    app.update();
    assert!(!app.world().resource::<MapOpen>().0);
    let note = app.world().resource::<HudNote>().0.clone();
    assert_eq!(note.as_deref(), Some(crate::game::travel::NO_MAP_NOTE));
}

/// A talk needs the hands: the map goes away when one begins.
#[test]
fn a_talk_puts_the_map_away() {
    let mut app = three_d_app();
    press_hud(&mut app, HudAction::ToggleMap);
    app.update();
    assert!(app.world().resource::<StrategyView>().held);
    let someone = core(&app).person_by_key("donold").unwrap();
    let game = &mut app.world_mut().resource_mut::<GameWorld>().0;
    game.conversation = Some(someone);
    app.update();
    app.update();
    assert!(!app.world().resource::<StrategyView>().held);
    assert!(app.world().resource::<ActiveBubble>().is_dropped_in());
}

/// Skips to the end of the leg under way, through any encounter's card, and
/// lets the party stand on the ground.
/// Casimir, 29 Dec 2026: any point can be travelled to, road or none, and the
/// way watched in the world with the map put away. M goes over to the map and
/// back.
#[test]
fn the_way_to_a_marked_point_is_watched_in_the_world() {
    use crate::game::marks::{Pin, SelectedPin};
    use crate::game::travel::Watching;
    use crate::render::view3d::rig::CameraRig;
    use crate::render::view3d::time_lapse::TimeLapse;
    let mut app = three_d_app();
    let start = app.world().resource::<ActiveBubble>().party_cell().unwrap();
    let gen = app.world().resource::<WorldGround>().gen.clone();
    let world = &app.world().resource::<GameWorld>().0;
    let to = [(3000, 0), (0, 3000), (-3000, 0), (0, -3000)]
        .map(|(x, y)| start.offset(x, y))
        .into_iter()
        .find(|&to| varif_core::way_across(world, &gen, to).is_some_and(|way| !way.short))
        .expect("open country on some side");
    app.world_mut().resource_mut::<SelectedPin>().0 = Some(Pin::Point {
        cell: to,
        name: "a far field".into(),
    });
    press_hud(&mut app, HudAction::Watch);
    app.update();
    let on_the_map = |app: &App| {
        let up = app.world().resource::<MapOpen>().0;
        (up, app.world().resource::<StrategyView>().active)
    };
    assert!(app.world().resource::<PlaybackQueue>().0.busy());
    assert!(app.world().resource::<Watching>().under_way);
    assert_eq!(on_the_map(&app), (false, false));
    let moving = |app: &App| app.world().resource::<TimeLapse>().is_moving();
    assert!(moving(&app));

    press_hud(&mut app, HudAction::ToggleMap);
    app.update();
    assert_eq!(on_the_map(&app), (true, true));
    assert!(!moving(&app));
    press_hud(&mut app, HudAction::ToggleMap);
    app.update();
    assert_eq!(on_the_map(&app), (false, false));
    assert!(moving(&app));

    // The view goes along with it, and the clock with the view.
    let focus = |app: &App| app.world().resource::<ViewFocus>().cell;
    let far = |a: WorldCell| f64::from(a.x - to.x).hypot(f64::from(a.y - to.y));
    let mut last = far(focus(&app));
    let mut frames = 0;
    let mut buttons = app
        .world_mut()
        .query::<(&crate::render::hud::HudButton, &Node)>();
    while moving(&app) {
        // Nothing but Skip, or Continue on a card, until they stand there.
        let shown = |(button, node): &(&crate::render::hud::HudButton, &Node)| {
            node.display != Display::None
                && !matches!(button.0, HudAction::Skip | HudAction::Continue)
        };
        assert!(!buttons.iter(app.world()).any(|button| shown(&button)));
        app.update();
        if app.world().resource::<PlaybackQueue>().0.card().is_some() {
            press_hud(&mut app, HudAction::Continue);
        }
        let now = far(focus(&app));
        assert!(now <= last + 40.0, "{now} after {last}");
        last = now;
        frames += 1;
        assert!(frames < 600, "it comes to an end");
    }
    let party = app.world().resource::<ActiveBubble>().party_cell().unwrap();
    assert!(far(party) < 3.0, "{party:?} is not {to:?}");
    assert_eq!(app.world().resource::<SelectedPin>().0, None);
    assert_eq!(on_the_map(&app), (false, false));
    // Facing the way it went.
    let yaw = app.world().resource::<CameraRig>().yaw;
    let way = f64::from(to.x - start.x).atan2(f64::from(start.y - to.y));
    let off = (f64::from(yaw) - way.to_degrees() + 180.0).rem_euclid(360.0) - 180.0;
    assert!(off.abs() < 20.0, "{yaw}");
    // About as long as it was meant to be watched, at ten frames a second.
    assert!((20..200).contains(&frames), "{frames} frames");
}

/// A point seen in the world is clicked and is on the map, picked, and can be
/// rubbed out again.
#[test]
fn a_point_in_sight_is_marked_with_a_click_and_rubbed_out_again() {
    use crate::game::marks::{Pin, SelectedPin};
    use crate::game::travel::Sighting;
    use crate::input::PointerGesture;
    use crate::render::view3d::rig::CameraRig;
    let mut app = three_d_app();
    // Until the ground is built the view hangs at the height of the sea.
    let mut views = app
        .world_mut()
        .query_filtered::<&Transform, With<Camera3d>>();
    // The ground is built on other threads: alone it takes seconds, but
    // beside the whole suite on a busy runner it has taken over a minute.
    let started = std::time::Instant::now();
    while views
        .iter(app.world())
        .all(|view| view.translation.y < 100.0)
    {
        assert!(started.elapsed().as_secs() < 300, "no ground");
        std::thread::sleep(Duration::from_millis(5));
        app.update();
    }
    let marks = |app: &App| app.world().resource::<GameWorld>().0.known.marks.len();
    let click = |app: &mut App, at: Vec2| {
        app.world_mut().write_message(PointerGesture::Tap { at });
        app.update();
        app.update();
    };
    // Below the middle there is ground, and nothing is marked unasked.
    let ground = Vec2::new(700.0, 640.0);
    click(&mut app, ground);
    assert_eq!(marks(&app), 0);
    app.world_mut().resource_mut::<CameraRig>().pitch = -30.0;
    app.update();
    press_hud(&mut app, HudAction::Sight);
    assert!(app.world().resource::<Sighting>().0);
    click(&mut app, Vec2::new(700.0, 4.0));
    assert_eq!(marks(&app), 0, "nothing in the sky");
    assert!(!app.world().resource::<Sighting>().0);

    app.world_mut().resource_mut::<CameraRig>().pitch = 30.0;
    app.update();
    // A town's own ground is the town, already on the map: look from outside.
    let start = app.world().resource::<ActiveBubble>().party_cell().unwrap();
    press_hud(&mut app, HudAction::Sight);
    click(&mut app, ground);
    let selected = app.world().resource::<SelectedPlace>().0;
    let party_at = app.world().resource::<GameWorld>().0.party_at;
    if selected.is_some() {
        assert_eq!(selected, Some(party_at), "from {start:?}");
        app.world_mut().resource_mut::<StrategySpots>().0.clear();
        press_hud(&mut app, HudAction::Sight);
        click(&mut app, ground);
    }
    assert_eq!(marks(&app), 1);
    let pin = app.world().resource::<SelectedPin>().clone();
    assert!(matches!(pin.0, Some(Pin::Mark(_))));
    let cell = pin.cell(&app.world().resource::<GameWorld>().0).unwrap();
    let far = f64::from(cell.x - start.x).hypot(f64::from(cell.y - start.y));
    assert!(far < 200.0, "{far} cells");

    press_hud(&mut app, HudAction::RubOut);
    app.update();
    assert_eq!(marks(&app), 0);
    assert_eq!(app.world().resource::<SelectedPin>().0, None);
}

fn finish_leg(app: &mut App) {
    for _ in 0..32 {
        let queue = &app.world().resource::<PlaybackQueue>().0;
        if queue.card().is_some() {
            press_hud(app, HudAction::Continue);
        } else if queue.busy() {
            press_hud(app, HudAction::Skip);
        } else {
            break;
        }
    }
    app.update();
    app.update();
}

#[test]
fn space_skips_playback_and_ground_steps_update_hud_time_without_strategy_tweens() {
    let mut app = three_d_app();
    let falls = app
        .world()
        .resource::<GameWorld>()
        .0
        .find_place("falls")
        .unwrap();
    app.world_mut().resource_mut::<SelectedPlace>().0 = Some(falls);
    press_hud(&mut app, HudAction::Travel);
    assert!(app.world().resource::<PlaybackQueue>().0.busy());

    // Pressing Space skips fast-travel playback.
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Space);
    app.update();
    {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.release(KeyCode::Space);
        keys.clear();
    }
    app.update();
    while app.world().resource::<PlaybackQueue>().0.card().is_some() {
        press_hud(&mut app, HudAction::Continue);
    }
    assert!(!app.world().resource::<PlaybackQueue>().0.busy());

    // On the ground again, put the map away and walk 40 cells along the road:
    // time advances live on the HUD and PlaybackQueue never stalls on
    // Beat::Move.
    app.update();
    press_hud(&mut app, HudAction::ToggleMap);
    app.update();
    let gen = app.world().resource::<WorldGround>().gen.clone();
    let start_cell = app.world().resource::<ActiveBubble>().party_cell().unwrap();
    let path = road_path_from(&gen, "sthepenhall", "falls", start_cell, 40);
    let before_minute = app.world().resource::<GameWorld>().0.absolute_minute();

    for &cell in path.iter().skip(1) {
        send_level(&mut app, LevelAction::Step(cell));
        while app.world().resource::<PlaybackQueue>().0.card().is_some() {
            press_hud(&mut app, HudAction::Continue);
        }
        assert!(
            !app.world().resource::<PlaybackQueue>().0.busy(),
            "ground walking must not stall on strategy Beat::Move tweens"
        );
        assert!(!app.world().resource::<StrategyView>().active);
    }

    let after_minute = app.world().resource::<GameWorld>().0.absolute_minute();
    assert!(after_minute > before_minute, "walking advanced game time");
    let w = &app.world().resource::<GameWorld>().0;
    let expected_time = format!("{}, {:02}:{:02}", w.date, w.hour, w.minute);
    assert!(
        hud_string(&mut app).contains(&expected_time),
        "HUD shows updated walk time {expected_time}"
    );
}

/// Plan track T1: Make camp looks at the ground. Where there is room the camp
/// is laid out on it. Where there is none it says so, and offers a rough halt
/// until the party moves.
#[test]
fn make_camp_looks_for_room_and_offers_a_rough_halt() {
    let mut app = three_d_app();
    let gen = app.world().resource::<WorldGround>().gen.clone();
    let to = app
        .world()
        .resource::<GameWorld>()
        .0
        .find_place("falls")
        .unwrap();
    app.world_mut().resource_mut::<SelectedPlace>().0 = Some(to);
    for _ in 0..3 {
        press_hud(&mut app, HudAction::Travel);
        press_hud(&mut app, HudAction::Skip);
        press_hud(&mut app, HudAction::Continue);
    }
    let core = |app: &App| app.world().resource::<GameWorld>().0.clone();
    assert!(core(&app).journey.is_some());
    // The outline, and then the camp.
    press_hud(&mut app, HudAction::MakeCamp);
    press_hud(&mut app, HudAction::MakeCamp);
    assert!(core(&app).camp.is_some_and(|camp| !camp.fires.is_empty()));
    press_hud(&mut app, HudAction::Skip);
    press_hud(&mut app, HudAction::PackUp);
    press_hud(&mut app, HudAction::Skip);
    assert!(!core(&app).camped);

    // Walled in on every side, there is no room: a cell inside a house.
    let mut bubble = Bubble::drop_in(&core(&app), &gen).unwrap();
    let town = core(&app).places[0].grid.clone().expect("a town");
    bubble.party = (0..town.depth())
        .flat_map(|y| (0..town.width()).map(move |x| (x, y)))
        .find(|&(x, y)| !town.walkable(x, y))
        .map(|cell| town.world_cell(cell))
        .expect("a town has walls");
    app.world_mut().resource_mut::<ActiveBubble>().0 = Some(bubble);
    press_hud(&mut app, HudAction::MakeCamp);
    assert!(!core(&app).camped);
    let note = app.world().resource::<HudNote>().0.clone();
    assert!(note.is_some_and(|note| note.starts_with("There is no room for a camp here.")));
    let no_room = *app.world().resource::<crate::game::travel::NoRoomAt>();
    assert!(no_room.here(&core(&app)));
    press_hud(&mut app, HudAction::RoughHalt);
    assert!(core(&app).rough_halt);
}

/// Plan track T2: on the ground, Make camp shows where the camp would go. It
/// can be shifted, put away and agreed to. The party stays on the ground, at
/// the player's own seat, with the company round the fire, and walks about.
/// Packing up leaves nothing behind.
#[test]
fn a_camp_is_outlined_pitched_walked_about_in_and_packed_up() {
    use super::super::camp_plan::CampPlan;
    use crate::render::view3d::camp::{CampProp, CampThing};
    use crate::render::view3d::tests::stream_in;
    use crate::render::view3d::townsfolk::Townsperson;

    let mut world = first_leg();
    let donold = world.person_by_key("donold").unwrap();
    for i in 0..8 {
        let mut friend = world.person(donold).unwrap().clone();
        friend.key = format!("friend{i}");
        friend.in_party = true;
        world.people.push(friend);
    }
    let falls = world.find_place("falls").unwrap();
    let time = GameMinutes::new(120);
    world.apply(Command::Travel { to: falls, time }).unwrap();
    let company = world.party_ids().len();
    let mut app = three_d_app_with(world);
    if !app.world().resource::<ActiveBubble>().is_dropped_in() {
        send_level(&mut app, LevelAction::DropIn);
    }
    let core = |app: &App| app.world().resource::<GameWorld>().0.clone();
    let stands = |app: &App| app.world().resource::<ActiveBubble>().party_cell();
    let settle = |app: &mut App| {
        press_hud(app, HudAction::Skip);
        stream_in(app);
        for _ in 0..4 {
            app.update();
        }
    };
    let props = |app: &mut App, thing: CampThing| {
        let world = app.world_mut();
        let mut found = world.query::<&CampProp>();
        let of = |outline| {
            let same = |prop: &&CampProp| prop.thing == thing && prop.outline == outline;
            found.iter(world).filter(same).count()
        };
        [false, true].map(of)
    };
    settle(&mut app);
    let halted = stands(&app).expect("on the ground");
    let before = core(&app);

    press_hud(&mut app, HudAction::MakeCamp);
    settle(&mut app);
    assert!(!core(&app).camped, "nothing is pitched yet");
    let camp = |app: &App| app.world().resource::<CampPlan>().layout().cloned();
    let shown = camp(&app).expect("an outline");
    assert_eq!(props(&mut app, CampThing::Tent), [0, shown.tents.len()]);
    assert_eq!(props(&mut app, CampThing::Fire), [0, shown.fires.len()]);

    // The walking keys shift it, and the party stands still.
    let hold = |app: &mut App, down: bool| {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        if down {
            keys.press(KeyCode::KeyW);
        } else {
            keys.release(KeyCode::KeyW);
        }
    };
    hold(&mut app, true);
    for _ in 0..30 {
        app.update();
    }
    hold(&mut app, false);
    app.update();
    assert_ne!(camp(&app).unwrap(), shown);
    assert_eq!(stands(&app), Some(halted));
    press_hud(&mut app, HudAction::NoCamp);
    settle(&mut app);
    assert_eq!(camp(&app), None);
    assert_eq!(props(&mut app, CampThing::Tent), [0, 0]);
    assert!(
        but_for_idling(&core(&app)) == but_for_idling(&before),
        "looking costs nothing"
    );

    press_hud(&mut app, HudAction::MakeCamp);
    let agreed = camp(&app);
    press_hud(&mut app, HudAction::MakeCamp);
    settle(&mut app);
    let world = core(&app);
    assert!(world.camped);
    assert_eq!(world.camp, agreed);
    assert_eq!(stands(&app), Some(world.camp_seats()[0].at));
    let laid = agreed.unwrap();
    assert_eq!(props(&mut app, CampThing::Tent), [laid.tents.len(), 0]);
    assert_eq!(props(&mut app, CampThing::Embers), [laid.fires.len(), 0]);
    assert_eq!(props(&mut app, CampThing::Log), [company, 0]);
    let seated: std::collections::BTreeSet<_> =
        world.camp_seats().iter().map(|seat| seat.person).collect();
    let drawn = |app: &mut App| {
        let world = app.world_mut();
        let mut people = world.query::<&Townsperson>();
        let there = people.iter(world).filter(|who| seated.contains(&who.0));
        there.count()
    };
    assert_eq!(drawn(&mut app), company - 1);

    let seat = stands(&app).unwrap();
    let step = [(0, -1), (1, 0), (0, 1), (-1, 0)]
        .into_iter()
        .any(|(x, y)| {
            send_level(&mut app, LevelAction::Step(seat.offset(x, y)));
            stands(&app) != Some(seat)
        });
    assert!(step, "the player can get up");
    assert!(
        but_for_idling(&core(&app)) == but_for_idling(&world),
        "and no time passes"
    );

    press_hud(&mut app, HudAction::PackUp);
    settle(&mut app);
    assert!(!core(&app).camped);
    assert_eq!(stands(&app), Some(halted));
    let world = app.world_mut();
    assert_eq!(world.query::<&CampProp>().iter(world).count(), 0);
    let company = core(&app).company().people as usize;
    assert_eq!(drawn(&mut app), company - 1, "they get up and come along");
}

/// Casimir, 27 Dec 2026: the player sleeps by walking up to a bed and packs
/// up by walking up to the bags. Someone sitting by does not get in the way.
#[test]
fn sleeping_and_packing_up_are_done_at_the_things_of_the_camp() {
    use crate::render::view3d::reach::ReachPrompt;
    use crate::render::view3d::tests::stream_in;
    use crate::render::view3d::townsfolk::TALK_KEY;

    // Alone there is only a bedroll. More bring tents, and two tents are too
    // few for these.
    for (friends, tents) in [(0, 0), (4, 2)] {
        let mut world = first_leg();
        let donold = world.person_by_key("donold").unwrap();
        for i in 0..friends {
            let mut friend = world.person(donold).unwrap().clone();
            friend.key = format!("friend{i}");
            friend.in_party = true;
            world.people.push(friend);
        }
        let falls = world.find_place("falls").unwrap();
        let time = GameMinutes::new(120);
        world.apply(Command::Travel { to: falls, time }).unwrap();
        let mut app = three_d_app_with(world);
        if !app.world().resource::<ActiveBubble>().is_dropped_in() {
            send_level(&mut app, LevelAction::DropIn);
        }
        let core = |app: &App| app.world().resource::<GameWorld>().0.clone();
        let settle = |app: &mut App| {
            press_hud(app, HudAction::Skip);
            stream_in(app);
            for _ in 0..4 {
                app.update();
            }
        };
        let prompt = |app: &mut App| {
            let world = app.world_mut();
            let mut prompts = world.query_filtered::<(&Text, &Node), With<ReachPrompt>>();
            let (text, node) = prompts.single(world).unwrap();
            (node.display == Display::Flex).then(|| text.0.clone())
        };
        let go_to = |app: &mut App, cell: WorldCell| {
            let mut bubble = app.world_mut().resource_mut::<ActiveBubble>();
            bubble.0.as_mut().unwrap().party = cell;
            app.update();
            app.update();
        };
        let use_it = |app: &mut App| {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.press(TALK_KEY);
            app.update();
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.release(TALK_KEY);
            keys.clear();
            app.update();
            settle(app);
        };
        settle(&mut app);
        press_hud(&mut app, HudAction::MakeCamp);
        press_hud(&mut app, HudAction::MakeCamp);
        settle(&mut app);
        let camp = core(&app).camp.expect("a camp");
        assert!(
            camp.tents.len() <= tents && !camp.bedrolls.is_empty(),
            "{camp:?}"
        );
        let mut away = camp.fires[0].at;
        away.x += 12;
        go_to(&mut app, away);
        assert_eq!(prompt(&mut app), None, "outside there is nothing to use");

        go_to(&mut app, camp.bedrolls[0]);
        assert_eq!(prompt(&mut app).as_deref(), Some("E: lie down to sleep"));
        let before = core(&app).absolute_minute();
        use_it(&mut app);
        let world = core(&app);
        assert!(world.absolute_minute() > before + 60, "a night has passed");
        assert!(world.camped, "and the camp still stands");

        go_to(&mut app, camp.supplies.expect("the bags"));
        assert_eq!(prompt(&mut app).as_deref(), Some("E: pack up the camp"));
        use_it(&mut app);
        assert!(!core(&app).camped);
        assert_eq!(prompt(&mut app), None);
    }
}

/// Done when (Pixel Vista roadmap step 66): A trip from Sthepenhall to
/// Atzhaim mixing walking and fast travel gives the CLI's events for the
/// same seed.
#[test]
fn done_when_sthepenhall_to_atzhaim_mixing_walking_and_fast_travel_matches_cli() {
    let mut app = three_d_app();
    let gen = app.world().resource::<WorldGround>().gen.clone();
    let mut cli = first_leg();
    // The CLI reads the map layout beside the data, as the game does.
    cli.set_map_layout(&crate::render::strategic::GameLayout::default().0);
    cli.set_road_biomes(varif_core::encounter::road_biome_profiles(&gen));
    cli.set_stones(gen.stones());
    cli.set_field_biomes(varif_core::encounter::FieldBiomes::of(&gen.maps));
    let mut cli_events: Vec<Event> = Vec::new();
    let mut cli_bubble: Option<Bubble> = None;

    let falls = cli.find_place("falls").unwrap();
    let yhlgrym = cli.find_place("yhlgrym").unwrap();
    let atzhaim = cli.find_place("atzhaim").unwrap();

    // Helper: drain playback & encounter cards in Bevy.
    let settle_queue = |app: &mut App| {
        for _ in 0..32 {
            if app.world().resource::<PlaybackQueue>().0.card().is_some() {
                press_hud(app, HudAction::Continue);
            } else if app.world().resource::<PlaybackQueue>().0.busy() {
                press_hud(app, HudAction::Skip);
            } else {
                break;
            }
        }
    };

    // Helper: camp, rest, pack up in both Bevy and CLI when TooTired.
    let camp_both = |app: &mut App, cli: &mut CoreWorld, cli_events: &mut Vec<Event>| {
        for (hud, cmd) in [
            (HudAction::MakeCamp, Command::MakeCamp),
            (HudAction::Rest, Command::Rest),
            (HudAction::PackUp, Command::PackUp),
        ] {
            settle_queue(app);
            press_hud(app, hud);
            assert!(refused(app).is_empty(), "{hud:?}: {:?}", refused(app));
            cli_events.extend(cli.apply(cmd).unwrap());
        }
    };

    // Helper: issue one fast-travel order toward `dest` in both Bevy and CLI.
    // The game stops at good ground before dark, and so must the CLI.
    let mut halt = DuskHalt::default();
    let mut fast_travel_once =
        |app: &mut App, cli: &mut CoreWorld, cli_events: &mut Vec<Event>, dest: PlaceId| {
            app.world_mut().resource_mut::<SelectedPlace>().0 = Some(dest);
            let mut plan = Vec::new();
            let cmd = crate::game::travel::next_travel(cli, &mut plan, Some(dest)).unwrap();
            let cmd = stop_before_dark(cli, Some(&gen), cmd, &mut halt);
            press_hud(app, HudAction::Travel);
            if refused(app).contains(&CommandError::TooTired) {
                assert_eq!(cli.apply(cmd.clone()), Err(CommandError::TooTired));
                camp_both(app, cli, cli_events);
                let mut plan2 = Vec::new();
                let cmd2 = crate::game::travel::next_travel(cli, &mut plan2, Some(dest)).unwrap();
                let cmd2 = stop_before_dark(cli, Some(&gen), cmd2, &mut halt);
                press_hud(app, HudAction::Travel);
                assert!(refused(app).is_empty());
                cli_events.extend(cli.apply(cmd2).unwrap());
            } else {
                assert!(refused(app).is_empty());
                cli_events.extend(cli.apply(cmd).unwrap());
            }
            settle_queue(app);
        };

    // Helper: drop in, walk `max_steps` cells along `from -> to` in both Bevy and CLI.
    let walk_stretch = |app: &mut App,
                        cli: &mut CoreWorld,
                        cli_events: &mut Vec<Event>,
                        cli_bubble: &mut Option<Bubble>,
                        from: &str,
                        to: &str,
                        max_steps: usize| {
        // The game stands on the ground after a leg; the CLI drops in.
        app.update();
        assert!(app.world().resource::<ActiveBubble>().is_dropped_in());
        if cli_bubble.is_none() {
            *cli_bubble = Some(Bubble::drop_in(cli, &gen).unwrap());
        }
        let start = app.world().resource::<ActiveBubble>().party_cell().unwrap();
        assert_eq!(start, cli_bubble.as_ref().unwrap().party);
        let path = road_path_from(&gen, from, to, start, max_steps);
        for &cell in path.iter().skip(1) {
            // No roaming creatures: this walk is about the road.
            app.world_mut()
                .resource_mut::<ActiveBubble>()
                .0
                .as_mut()
                .unwrap()
                .mobs
                .clear();
            cli_bubble.as_mut().unwrap().mobs.clear();
            send_level(app, LevelAction::Step(cell));
            if refused(app).contains(&CommandError::TooTired) {
                assert_eq!(
                    cli_bubble.as_mut().unwrap().step(cli, &gen, cell),
                    Err(BubbleError::Refused(CommandError::TooTired))
                );
                // Camp off the ground, rest, pack up, drop back in, and retry the step.
                app.world_mut().resource_mut::<ActiveBubble>().0 = None;
                app.update();
                cli_bubble.take().unwrap().pull_out(cli, &gen).unwrap();
                camp_both(app, cli, cli_events);
                press_hud(app, HudAction::ToggleMap);
                app.update();
                *cli_bubble = Some(Bubble::drop_in(cli, &gen).unwrap());
                send_level(app, LevelAction::Step(cell));
                assert!(refused(app).is_empty());
                cli_events.extend(cli_bubble.as_mut().unwrap().step(cli, &gen, cell).unwrap());
            } else {
                assert!(refused(app).is_empty());
                cli_events.extend(cli_bubble.as_mut().unwrap().step(cli, &gen, cell).unwrap());
            }
            settle_queue(app);
            if cli.journey.is_none() {
                break;
            }
        }
    };

    // --- Leg 1: Sthepenhall -> Falls (fast travel + drop in + walk + fast travel)
    fast_travel_once(&mut app, &mut cli, &mut cli_events, falls);
    if cli.journey.is_some() {
        walk_stretch(
            &mut app,
            &mut cli,
            &mut cli_events,
            &mut cli_bubble,
            "sthepenhall",
            "falls",
            80,
        );
        // The game leaves the ground by travelling.
        cli_bubble.take().unwrap().pull_out(&mut cli, &gen).unwrap();
    }
    while cli.party_at != falls || cli.journey.is_some() {
        fast_travel_once(&mut app, &mut cli, &mut cli_events, falls);
    }
    assert_eq!(app.world().resource::<GameWorld>().0.party_at, falls);

    // --- Leg 2: Falls -> Yhlgrym (fast travel partway, then drop in and walk on foot)
    fast_travel_once(&mut app, &mut cli, &mut cli_events, yhlgrym);
    if cli.journey.is_some() {
        walk_stretch(
            &mut app,
            &mut cli,
            &mut cli_events,
            &mut cli_bubble,
            "falls",
            "yhlgrym",
            120,
        );
        if cli.journey.is_some() {
            cli_bubble.take().unwrap().pull_out(&mut cli, &gen).unwrap();
            while cli.party_at != yhlgrym || cli.journey.is_some() {
                fast_travel_once(&mut app, &mut cli, &mut cli_events, yhlgrym);
            }
        }
    }
    assert_eq!(app.world().resource::<GameWorld>().0.party_at, yhlgrym);

    // --- Leg 3: Yhlgrym -> Atzhaim (set out on foot from Yhlgrym, walk, fast travel)
    app.update();
    assert!(app.world().resource::<ActiveBubble>().is_dropped_in());
    if cli_bubble.is_none() {
        cli_bubble = Some(Bubble::drop_in(&cli, &gen).unwrap());
    }
    send_level(&mut app, LevelAction::SetOut(atzhaim));
    assert!(refused(&app).is_empty());
    cli_events.extend(
        cli_bubble
            .as_mut()
            .unwrap()
            .set_out(&mut cli, &gen, atzhaim)
            .unwrap(),
    );
    settle_queue(&mut app);

    walk_stretch(
        &mut app,
        &mut cli,
        &mut cli_events,
        &mut cli_bubble,
        "yhlgrym",
        "atzhaim",
        80,
    );
    // Fast-travel the rest of the way into Atzhaim.
    cli_bubble.take().unwrap().pull_out(&mut cli, &gen).unwrap();
    while cli.party_at != atzhaim || cli.journey.is_some() {
        fast_travel_once(&mut app, &mut cli, &mut cli_events, atzhaim);
    }

    // Verify arrival, exact event equality with CLI, exact world state, and HUD clock.
    let bevy_world = &app.world().resource::<GameWorld>().0;
    assert_eq!(bevy_world.party_at, atzhaim);
    assert!(bevy_world.journey.is_none());
    let seen = &app.world().resource::<SeenEvents>().0;
    assert_eq!(seen, &cli_events, "Bevy events must match CLI events");
    assert!(
        but_for_idling(bevy_world) == but_for_idling(&cli),
        "Bevy final world must match CLI world"
    );

    let final_time = format!("{}, {:02}:{:02}", cli.date, cli.hour, cli.minute);
    let hud = hud_string(&mut app);
    assert!(hud.contains("At Atzhaim"), "{hud}");
    assert!(hud.contains(&final_time), "{hud}");
}

/// The world of the app.
fn core(app: &App) -> &CoreWorld {
    &app.world().resource::<GameWorld>().0
}

/// Holds `key` for `frames` frames of a tenth of a second, with no roaming
/// creatures about.
fn hold(app: &mut App, key: KeyCode, frames: usize) {
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(key);
    for _ in 0..frames {
        if let Some(bubble) = app.world_mut().resource_mut::<ActiveBubble>().0.as_mut() {
            bubble.mobs.clear();
        }
        app.update();
    }
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .release(key);
    app.update();
}

/// The party stands `walked` minutes along the road to the falls, on the
/// ground, with every road quiet.
fn on_the_falls_road(walked: u32) -> (App, PlaceId, PlaceId) {
    let mut world = first_leg();
    for road in &mut world.roads {
        road.encounter_chance = 0;
    }
    let (start, falls) = (world.party_at, world.find_place("falls").unwrap());
    let time = GameMinutes::new(walked);
    world.apply(Command::Travel { to: falls, time }).unwrap();
    let mut app = three_d_app_with(world);
    if !app.world().resource::<ActiveBubble>().is_dropped_in() {
        press_hud(&mut app, HudAction::ToggleMap);
    }
    assert!(app.world().resource::<ActiveBubble>().is_dropped_in());
    (app, start, falls)
}

#[test]
fn the_keys_walk_the_party_through_its_town_and_out_of_the_gate() {
    // The game starts in Sthepenhall's west gate, where two roads leave.
    let mut app = three_d_app();
    let cell = |app: &App| app.world().resource::<ActiveBubble>().party_cell().unwrap();
    let gate = cell(&app);
    let home = core(&app).party_at;
    hold(&mut app, KeyCode::KeyD, 10);
    let inside = cell(&app);
    assert!(inside.x > gate.x, "east into the town: {inside:?}");
    assert!(!core(&app).away());
    assert_eq!(core(&app).party_at, home);
    hold(&mut app, KeyCode::KeyA, 40);
    let outside = cell(&app);
    assert!(outside.x < gate.x, "west out of the gate: {outside:?}");
    assert!(core(&app).away());
    let grid = core(&app).place(home).unwrap().grid.as_ref().unwrap();
    assert!(outside.x < grid.origin_cell().x);
}

#[test]
fn travel_pressed_on_the_ground_keeps_the_road_it_walks() {
    let (mut app, _, falls) = on_the_falls_road(30);
    app.world_mut().resource_mut::<SelectedPlace>().0 = Some(falls);
    let before = core(&app).absolute_minute();
    press_hud(&mut app, HudAction::Travel);
    assert!(refused(&app).is_empty());
    let world = core(&app);
    let spent = world.absolute_minute() - before;
    assert!(spent > 60);
    assert_eq!(
        u64::from(world.journey.unwrap().walked.walk_minutes()),
        30 + spent,
        "the hours spent are hours walked"
    );
    assert!(!app.world().resource::<ActiveBubble>().is_dropped_in());
    assert!(app.world().resource::<MapOpen>().0);
}

#[test]
fn travel_off_the_road_starts_where_the_party_stands() {
    let (mut app, start, falls) = on_the_falls_road(240);
    // Off the road by the core's own step, and shown there on the map.
    let cell = app
        .world()
        .resource::<ActiveBubble>()
        .party_cell()
        .unwrap()
        .offset(150, 150);
    app.world_mut().resource_mut::<ActiveBubble>().0 = None;
    let game = &mut app.world_mut().resource_mut::<GameWorld>().0;
    game.apply(Command::StepOffRoad {
        cell,
        quarters: 900,
        terrain: varif_core::Terrain::Open,
    })
    .unwrap();
    for _ in 0..3 {
        app.update();
    }
    assert!(hud_string(&mut app).contains("In open country"));
    let shown = crate::game::playback::Shown::of(core(&app)).spot;
    assert_eq!(shown, crate::game::playback::Spot::Field(cell));

    app.world_mut().resource_mut::<SelectedPlace>().0 = Some(falls);
    press_hud(&mut app, HudAction::Travel);
    assert!(refused(&app).is_empty(), "{:?}", refused(&app));
    let journey = core(&app).journey.expect("back on a road");
    assert_eq!((journey.from, journey.to), (start, falls));
    // Eight hours at most were spent, and none of them on going back.
    let walked = journey.walked.walk_minutes();
    assert!((240 + 400..=240 + 490).contains(&walked), "{walked}");
}

/// One long frame crosses many cells, in the order the straight line does, and
/// a refusal among them puts the party back to the last one it was let into.
#[test]
fn a_stride_crosses_many_cells_and_stops_at_a_refusal() {
    let start = WorldCell::new(10, 10);
    let mut walk = FreeWalk::default();
    walk.settle(start);
    let way = Vec2::new(5.0, 2.0).normalize();
    let steps = walk.stride(7.5, |_, _| Some(way * 7.5), |_| Some(8));
    let cells: Vec<WorldCell> = steps.iter().map(|step| step.0).collect();
    let by: Vec<(i32, i32)> = cells.iter().map(|c| (c.x - 10, c.y - 10)).collect();
    let line = [
        (1, 0),
        (1, 1),
        (2, 1),
        (3, 1),
        (4, 1),
        (4, 2),
        (5, 2),
        (6, 2),
        (6, 3),
        (7, 3),
    ];
    assert_eq!(by, line);
    // It pays for the distance, less what is still owed.
    let paid: u32 = steps.iter().map(|step| step.1.unwrap()).sum();
    assert!((56..=60).contains(&paid), "{paid}");
    let halfway = walk.clone();
    walk.settle(cells[9]);
    assert_eq!(walk.cell, Some(cells[9]));
    let stands = Vec2::new(7.0, 3.0) + walk.offset;
    assert!((stands - way * 7.5).length() < 0.02, "{stands}");
    assert_eq!(walk.held_by(), None);

    let mut walk = halfway;
    walk.settle(cells[3]);
    assert_eq!(walk.cell, Some(cells[3]));
    assert_eq!(walk.held_by(), Some(cells[4]));
    assert_eq!(walk.offset.x, FREE_WALK_EDGE);
    // The first of them refused, it has not left its cell.
    let steps = walk.stride(0.0, |_, _| Some(way), |_| Some(8));
    assert!(steps.is_empty());
}

/// Sends the party walking to what is picked, `pace` times as fast as a walk,
/// with no creatures about, until it stops or `frames` have gone by. The
/// frames it took.
fn auto_walk(app: &mut App, pace: u32, frames: usize) -> usize {
    app.world_mut()
        .resource_mut::<crate::settings::Settings>()
        .set_walk_pace(pace);
    // The walk waits for ground to be drawn, which takes real time.
    app.world_mut()
        .remove_resource::<crate::render::view3d::ground::TerrainStream>();
    press_hud(app, HudAction::AutoWalk);
    assert!(auto_walks(app), "{:?}", app.world().resource::<HudNote>());
    (0..frames)
        .find(|_| {
            if let Some(bubble) = app.world_mut().resource_mut::<ActiveBubble>().0.as_mut() {
                bubble.mobs.clear();
            }
            app.update();
            !auto_walks(app)
        })
        .unwrap_or(frames)
}

fn auto_walks(app: &App) -> bool {
    app.world()
        .resource::<crate::game::auto_walk::AutoWalk>()
        .is_on()
}

/// The party comes home by itself along the road, and the walk takes the same
/// game time at a walk as at ten times that, but a tenth of the frames.
#[test]
fn the_way_is_walked_as_long_at_any_speed() {
    let mut took = Vec::new();
    for (pace, clock) in [
        (1, varif_core::TimeMode::TurnBased),
        (10, varif_core::TimeMode::TurnBased),
        (10, varif_core::TimeMode::RealTime),
    ] {
        let (mut app, home, _) = on_the_falls_road(6);
        app.world_mut().resource_mut::<GameWorld>().0.time_mode = clock;
        app.world_mut().resource_mut::<SelectedPlace>().0 = Some(home);
        let before = core(&app).absolute_minute();
        let frames = auto_walk(&mut app, pace, 2000);
        let world = core(&app);
        let note = &app.world().resource::<HudNote>().0;
        assert!(!world.away(), "after {frames} frames: {note:?}");
        assert_eq!(world.party_at, home);
        assert!(!auto_walks(&app), "it stops there");
        took.push((world.absolute_minute() - before, frames));
    }
    for (minutes, _) in &took {
        assert!((5..=8).contains(minutes), "{took:?}");
        assert!(minutes.abs_diff(took[0].0) <= 1, "{took:?}");
    }
    let share = took[0].1 as f32 / took[1].1 as f32;
    assert!((9.0..11.0).contains(&share), "{took:?}");
}

/// Off the road it goes to the very point picked, and lets go of it. The map
/// holds it up, and the player's own steps end it.
#[test]
fn a_point_is_walked_to_and_the_player_can_stop() {
    let (mut app, ..) = on_the_falls_road(60);
    let cell = |app: &App| app.world().resource::<ActiveBubble>().party_cell().unwrap();
    let to = cell(&app).offset(90, 140);
    let pin = crate::game::marks::Pin::Point {
        cell: to,
        name: "there".into(),
    };
    app.world_mut().resource_mut::<SelectedPin>().0 = Some(pin);
    assert_eq!(auto_walk(&mut app, 4, 20), 20);
    let on_the_way = cell(&app);

    press_hud(&mut app, HudAction::ToggleMap);
    app.update();
    let stands = cell(&app);
    for _ in 0..5 {
        app.update();
    }
    assert_eq!(cell(&app), stands, "it waits while the map is up");
    assert!(auto_walks(&app));
    press_hud(&mut app, HudAction::ToggleMap);
    for _ in 0..5 {
        app.update();
    }
    assert_ne!(cell(&app), stands, "and goes on after");

    hold(&mut app, KeyCode::KeyS, 1);
    assert!(!auto_walks(&app), "a step of the player's own ends it");
    assert_ne!(on_the_way, to);

    let frames = auto_walk(&mut app, 10, 2000);
    let note = &app.world().resource::<HudNote>().0;
    assert_eq!(cell(&app), to, "after {frames} frames: {note:?}");
    assert_eq!(app.world().resource::<SelectedPin>().0, None);
}

/// A stalker ends the walk when it is first noticed, and does not keep a new
/// walk from setting out.
#[test]
fn a_stalker_ends_the_auto_walk_once() {
    let (mut app, home, _) = on_the_falls_road(60);
    app.world_mut().resource_mut::<SelectedPlace>().0 = Some(home);
    assert_eq!(auto_walk(&mut app, 1, 5), 5);
    let stalk = |app: &mut App| {
        let mut bubble = app.world_mut().resource_mut::<ActiveBubble>();
        let active = bubble.0.as_mut().unwrap();
        active.mobs = vec![varif_core::MobInstance {
            uid: varif_core::MobUid(1),
            def: varif_core::MobId::new("wolf"),
            cell: active.party.offset(9, 0),
            home: active.centre,
            state: varif_core::MobState::Stalk,
        }];
    };
    stalk(&mut app);
    app.update();
    assert!(!auto_walks(&app), "it stops for the player to choose");

    press_hud(&mut app, HudAction::AutoWalk);
    for _ in 0..3 {
        stalk(&mut app);
        app.update();
    }
    assert!(auto_walks(&app), "the player knows of this one");
}

/// With nowhere picked, in a camp, or with a caravan, it says why it doesn't go.
#[test]
fn the_auto_walk_says_why_it_does_not_set_out() {
    let (mut app, home, _) = on_the_falls_road(20);
    let said = |app: &mut App| {
        press_hud(app, HudAction::AutoWalk);
        assert!(!auto_walks(app));
        app.world().resource::<HudNote>().0.clone().unwrap()
    };
    assert!(said(&mut app).contains("Tap a point"));
    app.world_mut().resource_mut::<SelectedPlace>().0 = Some(home);
    app.world_mut().resource_mut::<GameWorld>().0.travel_mode = varif_core::TravelMode::Caravan;
    assert!(said(&mut app).contains(&CommandError::NotOnFoot.to_string()));
}
