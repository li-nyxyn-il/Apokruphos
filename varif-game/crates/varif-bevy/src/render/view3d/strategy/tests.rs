use super::*;
use crate::game::playback::{Beat, Playback, PlaybackQueue};
use crate::game::testing::{but_for_idling, first_leg};
use crate::game::travel::HudAction;
use crate::game::{InsertWorld, LoadWorld};
use crate::render::camera::CanvasSprite;
use crate::{VarifGamePlugins, View};
use bevy::time::TimeUpdateStrategy;
use bevy::window::WindowResolution;
use std::time::Duration;
use varif_core::layout::MapLayout;
use varif_core::{map_cell_centre, Command, GameMinutes, MapCell};

/// Full 3D game headless on a `width × height` window, past the title screen.
fn strategy_app(width: u32, height: u32) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        VarifGamePlugins { view: View::ThreeD },
    ));
    app.init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<ButtonInput<KeyCode>>()
        .add_message::<bevy::input::mouse::MouseWheel>()
        .init_asset::<Image>()
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )))
        .insert_world(first_leg());
    app.world_mut().spawn((
        Window {
            resolution: WindowResolution::new(width, height).with_scale_factor_override(1.0),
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

/// Opens the relief map from Sthepenhall via `HudAction::ToggleMap` and
/// waits until the background `StrategyTerrain` mesh is ready.
fn open_strategy(app: &mut App) {
    app.world_mut().resource_mut::<StrategyView>().parchment = false;
    app.world_mut().write_message(HudAction::ToggleMap);
    // The terrain is built on another thread, slowly on a busy machine.
    for _ in 0..2000 {
        app.update();
        let ready = app
            .world_mut()
            .query_filtered::<Entity, With<StrategyTerrain>>()
            .iter(app.world())
            .count()
            > 0;
        if ready {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    app.update();
}

/// Logical window position of a map pixel on a 1920 × 1080 window
/// (640 × 360 canvas at ×3 scale, no bars).
fn window_at(app: &App, map_point: Vec2) -> Vec2 {
    let view = app.world().resource::<StrategyView>();
    let cam = snapped_map_centre(view);
    let scale = view.zoom.map_scale();
    let canvas = Vec2::new(320.0, 180.0) + (map_point - cam) / scale;
    canvas * 3.0
}

fn count<C: Component>(app: &mut App) -> usize {
    let world = app.world_mut();
    world.query_filtered::<(), With<C>>().iter(world).count()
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

fn moved_layout(key: &str, to: (i32, i32)) -> MapLayout {
    let mut entries = MapLayout::from_text(crate::render::strategic::MAP_LAYOUT)
        .unwrap()
        .entries()
        .clone();
    entries.insert(key.to_string(), to);
    MapLayout::new(entries)
}

#[test]
fn three_fixed_zoom_tiers_step_cleanly_and_cover_neck() {
    assert!(map_dimensions_match());
    assert_eq!(StrategyZoom::ALL.len(), 3);
    assert_eq!(StrategyZoom::Close.map_scale(), 0.5);
    assert_eq!(StrategyZoom::Regional.map_scale(), 1.0);
    assert_eq!(StrategyZoom::Overview.map_scale(), 3.0);
    assert_eq!(StrategyZoom::Close.metres_per_pixel(), 744.0);
    assert_eq!(StrategyZoom::Regional.metres_per_pixel(), 1_488.0);
    assert_eq!(StrategyZoom::Overview.metres_per_pixel(), 4_464.0);

    assert_eq!(StrategyZoom::Close.closer(), StrategyZoom::Close);
    assert_eq!(StrategyZoom::Close.further(), StrategyZoom::Regional);
    assert_eq!(StrategyZoom::Regional.closer(), StrategyZoom::Close);
    assert_eq!(StrategyZoom::Regional.further(), StrategyZoom::Overview);
    assert_eq!(StrategyZoom::Overview.closer(), StrategyZoom::Regional);
    assert_eq!(StrategyZoom::Overview.further(), StrategyZoom::Overview);
}

#[test]
fn coordinates_and_snapping_align_world_cells_and_whole_pixels() {
    let cell = map_cell_centre(MapCell::new(1117, 1303));
    let back = world_cell_to_map(cell);
    assert!((back.x - 1117.0).abs() < 1e-4);
    assert!((back.y - 1303.0).abs() < 1e-4);

    let origin = GroundOrigin(cell.chunk());
    let from_cell = super::super::ground::cell_position(cell, 0.0, origin);
    let from_map = map_to_world_pos(Vec2::new(1117.0, 1303.0), 0.0, origin);
    assert!(
        from_cell.distance(from_map) < 1e-2,
        "cell {from_cell:?} vs map {from_map:?}"
    );

    let mut view = StrategyView {
        centre: Vec2::new(1000.4, 800.6),
        zoom: StrategyZoom::Close,
        ..default()
    };
    assert_eq!(snapped_map_centre(&view), Vec2::new(1000.5, 800.5));
    view.zoom = StrategyZoom::Regional;
    assert_eq!(snapped_map_centre(&view), Vec2::new(1000.0, 801.0));
    view.zoom = StrategyZoom::Overview;
    assert_eq!(snapped_map_centre(&view), Vec2::new(999.0, 801.0));

    assert_eq!(clamp_map(Vec2::new(-10.0, -5.0)), Vec2::ZERO);
    assert_eq!(
        clamp_map(Vec2::new(4000.0, 4000.0)),
        Vec2::new(MAP_WIDTH as f32, MAP_HEIGHT as f32)
    );
}

#[test]
fn road_overlays_use_road_raster_for_shaped_roads_and_layout_fallback_elsewhere() {
    let world = first_leg();
    let gen = super::super::ground::tests::slice_ground();
    let spots = StrategySpots(
        GameLayout::default()
            .0
            .positions(&world)
            .into_iter()
            .map(|(x, y)| Vec2::new(x, y))
            .collect(),
    );
    let polylines = road_polylines(&world, &spots, Some(&gen.roads));
    assert_eq!(polylines.len(), world.roads.len());
    let shaped_count = polylines
        .iter()
        .filter(|(shaped, pts)| *shaped && pts.len() > 2)
        .count();
    assert_eq!(
        shaped_count,
        gen.roads.lines.len(),
        "every shaped road in road_raster contributes its traced polyline"
    );
    let fallback_count = polylines
        .iter()
        .filter(|(shaped, pts)| !*shaped && pts.len() == 2)
        .count();
    assert_eq!(shaped_count + fallback_count, world.roads.len());

    let palette = Palette::bundled();
    let ribbon = build_road_ribbon_mesh(
        &polylines,
        STRATEGY_ROAD_WIDTH_PX * StrategyZoom::Regional.metres_per_pixel(),
        palette.swatch("Sandstone"),
        palette.swatch("Canyon Shade"),
    );
    assert!(!ribbon.positions.is_empty());
    assert_eq!(ribbon.positions.len(), ribbon.normals.len());
    assert!(ribbon.surface_ids.iter().all(|&id| id == SURFACE_ID_ROAD));
    assert!(ribbon.normals.iter().all(|&n| n == [0.0, 1.0, 0.0]));
}

#[test]
fn strategy_terrain_mesh_covers_whole_map_in_palette() {
    let gen = super::super::ground::tests::slice_ground();
    let palette = Palette::bundled();
    let colours = TerrainColours::new(&palette, &gen.maps.table);
    let mesh = mesh_strategy_terrain(&gen, &colours);
    assert!(!mesh.positions.is_empty());
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_z = f32::INFINITY;
    let mut max_z = f32::NEG_INFINITY;
    for &[x, _, z] in &mesh.positions {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_z = min_z.min(z);
        max_z = max_z.max(z);
    }
    let expected_w = MAP_WIDTH as f32 * MAP_CELL_METRES;
    let expected_h = MAP_HEIGHT as f32 * MAP_CELL_METRES;
    assert!((max_x - min_x - expected_w).abs() < 1.0);
    assert!((max_z - min_z - expected_h).abs() < 1.0);
    assert!(mesh.surface_ids.contains(&SURFACE_ID_GROUND));
    assert!(mesh
        .surface_ids
        .iter()
        .all(|&id| id == SURFACE_ID_GROUND || id == SURFACE_ID_WATER));
    let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
    for &[_, y, _] in &mesh.positions {
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    assert!(max_y > min_y, "strategy terrain carries real relief");
    assert!(
        mesh.flags.iter().all(|&f| f == 0),
        "strategy terrain omits fine ground noise to prevent shimmer"
    );
    assert!(mesh
        .colours
        .iter()
        .all(|&c| usize::from(c) < palette.swatches.len()));
}

#[test]
fn strategy_camera_is_orthographic_top_down_and_still_frames_write_nothing() {
    let mut app = strategy_app(1920, 1080);
    open_strategy(&mut app);

    for zoom in StrategyZoom::ALL {
        app.world_mut().resource_mut::<StrategyView>().zoom = zoom;
        for _ in 0..3 {
            app.update();
        }

        let snapshot = |app: &mut App| {
            let world = app.world_mut();
            let (tf, proj) = world
                .query_filtered::<(Ref<Transform>, Ref<Projection>), With<WorldCamera>>()
                .single(world)
                .expect("one world camera");
            let (t, p, t_tick, p_tick) =
                (*tf, (*proj).clone(), tf.last_changed(), proj.last_changed());
            let sprite = world
                .query_filtered::<Ref<CanvasSprite>, With<CanvasSprite>>()
                .single(world)
                .expect("one canvas sprite");
            let _ = sprite;
            let s = world
                .query_filtered::<Ref<Sprite>, With<CanvasSprite>>()
                .single(world)
                .expect("one canvas sprite");
            (t, p, s.rect, [t_tick, p_tick, s.last_changed()])
        };

        let before = snapshot(&mut app);
        let Projection::Orthographic(ortho) = &before.1 else {
            panic!("{zoom:?}: strategy camera must be orthographic");
        };
        assert_eq!(ortho.scale, zoom.metres_per_pixel());
        assert!(matches!(
            ortho.scaling_mode,
            ScalingMode::Fixed {
                width: 644.0,
                height: 364.0
            }
        ));
        let forward = before.0.rotation * Vec3::NEG_Z;
        let up = before.0.rotation * Vec3::Y;
        assert!(forward.distance(Vec3::NEG_Y) < 1e-5, "{forward:?}");
        assert!(up.distance(Vec3::NEG_Z) < 1e-5, "{up:?}");
        assert_eq!(
            *app.world().resource::<CanvasSubPixel>(),
            CanvasSubPixel(Vec2::ZERO)
        );

        for _ in 0..30 {
            app.update();
        }
        let after = snapshot(&mut app);
        assert_eq!(before.0, after.0, "{zoom:?}: still camera moves nothing");
        assert_eq!(before.2, after.2, "{zoom:?}: still canvas rect unchanged");
        assert_eq!(
            before.3, after.3,
            "{zoom:?}: still strategy camera performs zero rewrites"
        );
    }
}

/// Done when (Pixel Vista roadmap step 65): You can pan the Neck and pick
/// a place, as today.
#[test]
fn done_when_you_can_pan_the_neck_and_pick_a_place_as_today() {
    let mut app = strategy_app(1920, 1080);
    let untouched = app.world().resource::<GameWorld>().0.clone();
    open_strategy(&mut app);

    let place_count = untouched.places.len();
    assert_eq!(count::<StrategyPlaceToken>(&mut app), place_count);
    // One ribbon of the roads, and one of the rivers.
    assert_eq!(count::<StrategyRoadMesh>(&mut app), 2);
    assert_eq!(count::<StrategyPartyToken>(&mut app), 1);
    assert_eq!(count::<StrategyTerrain>(&mut app), 1);

    // Starts centred on Sthepenhall (1117, 1303).
    assert_eq!(
        app.world().resource::<StrategyView>().centre,
        Vec2::new(1117.0, 1303.0)
    );

    // Dragging pans across the Neck with the finger (30 logical px = 10 canvas px at ×3).
    let before = app.world().resource::<StrategyView>().centre;
    app.world_mut().write_message(PointerGesture::Drag {
        by: Vec2::new(30.0, 15.0),
    });
    app.update();
    assert_eq!(
        app.world().resource::<StrategyView>().centre,
        before + Vec2::new(-10.0, -5.0)
    );

    // Zoom out to Overview and back in through Regional to Close about Yhlgrym.
    let yhlgrym = untouched.find_place("yhlgrym").unwrap();
    let yhlgrym_spot = app.world().resource::<StrategySpots>().of(yhlgrym);
    let at = window_at(&app, yhlgrym_spot);
    app.world_mut()
        .write_message(PointerGesture::Zoom { closer: false, at });
    app.update();
    assert_eq!(
        app.world().resource::<StrategyView>().zoom,
        StrategyZoom::Overview
    );
    let still = window_at(&app, yhlgrym_spot);
    assert!(still.distance(at) < 12.0, "{still} drifted from {at}");

    app.world_mut()
        .write_message(PointerGesture::Zoom { closer: true, at });
    app.update();
    assert_eq!(
        app.world().resource::<StrategyView>().zoom,
        StrategyZoom::Regional
    );
    app.world_mut()
        .write_message(PointerGesture::Zoom { closer: true, at });
    app.update();
    assert_eq!(
        app.world().resource::<StrategyView>().zoom,
        StrategyZoom::Close
    );

    // Tapping near Yhlgrym selects it, highlights its 3D token, and updates the HUD.
    let tap_at = window_at(&app, yhlgrym_spot) + Vec2::new(10.0, -8.0);
    app.world_mut()
        .write_message(PointerGesture::Tap { at: tap_at });
    app.update();
    assert_eq!(app.world().resource::<SelectedPlace>().0, Some(yhlgrym));
    assert!(hud_string(&mut app).contains("Selected: Yhlgrym"));

    let selected_handle = app
        .world()
        .resource::<StrategyTokenMeshes>()
        .place_selected
        .clone();
    let yhlgrym_mesh = {
        let world = app.world_mut();
        world
            .query::<(&StrategyPlaceToken, &Mesh3d)>()
            .iter(world)
            .find(|(tok, _)| tok.0 == yhlgrym)
            .map(|(_, mesh)| mesh.0.clone())
            .unwrap()
    };
    assert_eq!(yhlgrym_mesh, selected_handle);

    // Tapping empty map clears selection.
    app.world_mut().write_message(PointerGesture::Tap {
        at: Vec2::new(50.0, 50.0),
    });
    app.update();
    assert_eq!(app.world().resource::<SelectedPlace>().0, None);

    // Gestures are ignored while an encounter card is open.
    let playback = Playback::new(&app.world().resource::<GameWorld>().0);
    app.insert_resource(PlaybackQueue(playback));
    let here = untouched.party_at;
    app.world_mut()
        .resource_mut::<PlaybackQueue>()
        .0
        .push([Beat::Encounter {
            from: here,
            to: here,
        }]);
    let locked_centre = app.world().resource::<StrategyView>().centre;
    app.world_mut().write_message(PointerGesture::Drag {
        by: Vec2::new(90.0, 0.0),
    });
    app.update();
    assert_eq!(app.world().resource::<StrategyView>().centre, locked_centre);

    // Standing rule D11: rendering and strategy view never mutate GameWorld.
    let world = but_for_idling(&app.world().resource::<GameWorld>().0);
    assert_eq!(world, but_for_idling(&untouched));
}

#[test]
fn painted_parchment_map_toggle_swaps_cameras_and_tiles_preserving_state() {
    let mut app = strategy_app(1920, 1080);
    open_strategy(&mut app);

    let yhlgrym = app
        .world()
        .resource::<GameWorld>()
        .0
        .find_place("yhlgrym")
        .unwrap();
    app.world_mut().resource_mut::<SelectedPlace>().0 = Some(yhlgrym);
    app.world_mut().resource_mut::<StrategyView>().centre = Vec2::new(1226.0, 1161.0);
    app.update();

    // At first the relief is up.
    assert!(!app.world().resource::<StrategyView>().parchment);
    let world_active = |app: &mut App| {
        let world = app.world_mut();
        world
            .query_filtered::<&Camera, With<WorldCamera>>()
            .single(world)
            .unwrap()
            .is_active
    };
    let parchment_active = |app: &mut App| {
        let world = app.world_mut();
        world
            .query_filtered::<&Camera, With<ParchmentCamera>>()
            .single(world)
            .unwrap()
            .is_active
    };
    assert!(world_active(&mut app));

    // Press P to toggle painted parchment map on.
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::KeyP);
    app.update();
    {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.release(KeyCode::KeyP);
        keys.clear();
    }
    app.update();

    assert!(app.world().resource::<StrategyView>().parchment);
    assert_eq!(count::<ParchmentCamera>(&mut app), 1);
    assert_eq!(count::<ParchmentMapPiece>(&mut app), 9);
    assert_eq!(count::<ParchmentOverviewPiece>(&mut app), 1);
    // The sheet is in the player's hands, and the world shows behind it.
    let view = app.world().resource::<StrategyView>();
    assert!(view.held && !view.active);
    assert!(world_active(&mut app));
    assert!(parchment_active(&mut app));
    assert_eq!(app.world().resource::<SelectedPlace>().0, Some(yhlgrym));

    // At Regional zoom: full pieces shown, overview hidden.
    let piece_vis = |app: &mut App| {
        let world = app.world_mut();
        world
            .query_filtered::<&Visibility, With<ParchmentMapPiece>>()
            .iter(world)
            .all(|v| *v != Visibility::Hidden)
    };
    let overview_vis = |app: &mut App| {
        let world = app.world_mut();
        world
            .query_filtered::<&Visibility, With<ParchmentOverviewPiece>>()
            .iter(world)
            .all(|v| *v != Visibility::Hidden)
    };
    assert!(piece_vis(&mut app));
    assert!(!overview_vis(&mut app));

    // Zoom out to Overview: overview shown, pieces hidden, markers scaled ×3.
    app.world_mut().resource_mut::<StrategyView>().zoom = StrategyZoom::Overview;
    app.update();
    assert!(!piece_vis(&mut app));
    assert!(overview_vis(&mut app));
    let party_scale = {
        let world = app.world_mut();
        world
            .query_filtered::<&Transform, With<ParchmentPartyMarker>>()
            .single(world)
            .unwrap()
            .scale
    };
    assert_eq!(party_scale, Vec3::new(3.0, 3.0, 1.0));

    // Press P again: back to 3D orthographic world with state preserved.
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::KeyP);
    app.update();
    {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.release(KeyCode::KeyP);
        keys.clear();
    }
    app.update();
    let view = app.world().resource::<StrategyView>();
    assert!(!view.parchment && view.active && !view.held);
    assert!(world_active(&mut app));
    // The sheet goes down first.
    for _ in 0..6 {
        app.update();
    }
    assert!(!parchment_active(&mut app));
    assert_eq!(
        app.world().resource::<StrategyView>().zoom,
        StrategyZoom::Overview
    );
    assert_eq!(
        app.world().resource::<StrategyView>().centre,
        Vec2::new(1226.0, 1161.0)
    );
}

#[test]
fn explore_and_strategy_modes_round_trip_cleanly() {
    let mut app = strategy_app(1920, 1080);

    // Starts in Sthepenhall (Mode::Place, MapOpen = false) -> 3D explore perspective.
    assert!(!app.world().resource::<StrategyView>().active);
    let is_perspective = |app: &mut App| {
        let world = app.world_mut();
        matches!(
            world
                .query_filtered::<&Projection, With<WorldCamera>>()
                .single(world)
                .unwrap(),
            Projection::Perspective(_)
        )
    };
    assert!(is_perspective(&mut app));

    // Open strategy map: switches to orthographic and suppresses ground effects/haze.
    open_strategy(&mut app);
    assert!(app.world().resource::<StrategyView>().active);
    assert!(!is_perspective(&mut app));
    let fx = app
        .world()
        .resource::<super::super::effects::EffectsFrame>();
    assert!(fx.fires.is_empty());
    assert!(fx.smokes.is_empty());
    assert!(fx.haze_bands.iter().all(|&b| b >= 1e8));
    let air = app.world().resource::<super::super::volumes::AirFrame>();
    assert!(air.look.is_none());

    // Close strategy map via ToggleMap: returns cleanly to perspective explore.
    app.world_mut().write_message(HudAction::ToggleMap);
    app.update();
    app.update();
    assert!(!app.world().resource::<StrategyView>().active);
    assert!(is_perspective(&mut app));
}

#[test]
fn a_new_layout_and_live_file_move_3d_place_tokens_without_moving_view() {
    let mut app = strategy_app(1920, 1080);
    open_strategy(&mut app);
    let falls = first_leg().find_place("falls").unwrap();
    let before_centre = app.world().resource::<StrategyView>().centre;
    let token_pos = |app: &mut App, place: PlaceId| {
        let world = app.world_mut();
        world
            .query::<(&StrategyPlaceToken, &Transform)>()
            .iter(world)
            .find(|(tok, _)| tok.0 == place)
            .map(|(_, tf)| tf.translation)
            .unwrap()
    };
    let before_pos = token_pos(&mut app, falls);

    app.world_mut().resource_mut::<GameLayout>().0 = moved_layout("falls", (1000, 1000));
    app.update();

    let origin = *app.world().resource::<GroundOrigin>();
    let expected = map_to_world_pos(Vec2::new(1000.0, 1000.0), STRATEGY_PLACE_Y, origin);
    assert_ne!(before_pos, expected);
    assert_eq!(token_pos(&mut app, falls), expected);
    assert_eq!(app.world().resource::<StrategyView>().centre, before_centre);
}

#[test]
fn party_token_follows_road_journey_and_new_world_load() {
    let mut world = first_leg();
    let gen = super::super::ground::tests::slice_ground();
    let spots = StrategySpots(
        GameLayout::default()
            .0
            .positions(&world)
            .into_iter()
            .map(|(x, y)| Vec2::new(x, y))
            .collect(),
    );
    let falls = world.find_place("falls").unwrap();
    let start = party_map_point(&world, &spots, Some(&gen.roads));
    assert_eq!(start, spots.of(world.party_at));

    world
        .apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(1),
        })
        .unwrap();
    let mid = party_map_point(&world, &spots, Some(&gen.roads));
    assert_ne!(mid, start);
    assert_ne!(mid, spots.of(falls));

    // Loading a new world with the party at Yhlgrym recentres the strategy view and moves the party token.
    let mut app = strategy_app(1920, 1080);
    open_strategy(&mut app);
    let mut other = first_leg();
    let yhlgrym = other.find_place("yhlgrym").unwrap();
    other.party_at = yhlgrym;
    other.party_site = None;
    other.party_pos = None;
    app.world_mut().write_message(LoadWorld(Box::new(other)));
    app.update();
    app.update();

    let expected_map = app.world().resource::<StrategySpots>().of(yhlgrym);
    assert_eq!(app.world().resource::<StrategyView>().centre, expected_map);
    let origin = *app.world().resource::<GroundOrigin>();
    let party_tf = {
        let w = app.world_mut();
        *w.query_filtered::<&Transform, With<StrategyPartyToken>>()
            .single(w)
            .unwrap()
    };
    assert_eq!(
        party_tf.translation,
        map_to_world_pos(expected_map, STRATEGY_PARTY_Y, origin)
    );
}

/// A camp pitched on the ground is seen there, with its fire, and still is
/// with the map up; and packing up leaves the party standing on the ground.
#[test]
fn a_camp_is_seen_from_where_it_was_pitched() {
    use crate::game::level::ActiveBubble;
    use crate::render::view3d::local_lights::{LightKind, LocalLights};

    let mut world = first_leg();
    let falls = world.find_place("falls").unwrap();
    world
        .apply(varif_core::Command::Travel {
            to: falls,
            time: varif_core::GameMinutes::new(120),
        })
        .unwrap();
    let mut app = strategy_app(1920, 1080);
    app.insert_world(world);
    app.update();
    app.world_mut()
        .resource_mut::<NextState<Mode>>()
        .set(Mode::Strategic);
    let settle = |app: &mut App| {
        for _ in 0..200 {
            app.update();
        }
    };
    let on_map = |app: &App| app.world().resource::<StrategyView>().held;
    let dropped_in = |app: &App| app.world().resource::<ActiveBubble>().is_dropped_in();
    let fire = |app: &App| {
        let lights = &app.world().resource::<LocalLights>().0;
        lights.iter().any(|l| l.key.kind == LightKind::Campfire)
    };
    // The ground under the camp streams in on other threads.
    let fire_soon = |app: &mut App| {
        (0..2000).any(|_| {
            app.update();
            std::thread::sleep(Duration::from_millis(5));
            fire(app)
        })
    };
    let press = |app: &mut App, action: HudAction| {
        app.world_mut().write_message(action);
        settle(app);
    };
    settle(&mut app);
    assert!(dropped_in(&app), "a new game begins on the ground");
    // The outline, and then the camp.
    press(&mut app, HudAction::MakeCamp);
    assert!(!app.world().resource::<GameWorld>().0.camped);
    press(&mut app, HudAction::MakeCamp);
    assert!(app.world().resource::<GameWorld>().0.camped);
    assert!(!on_map(&app));
    assert!(fire_soon(&mut app));
    press(&mut app, HudAction::ToggleMap);
    assert!(on_map(&app) && dropped_in(&app) && fire(&app));
    press(&mut app, HudAction::ToggleMap);
    assert!(!on_map(&app));
    press(&mut app, HudAction::PackUp);
    assert!(!app.world().resource::<GameWorld>().0.camped);
    assert!(!on_map(&app) && dropped_in(&app) && !fire(&app));
}

/// The camp left standing is marked on both maps, says how it does, and can
/// be picked as a place can (Casimir, 23 Dec 2026).
#[test]
fn the_standing_camp_is_marked_and_can_be_picked() {
    let mut app = strategy_app(1920, 1080);
    open_strategy(&mut app);
    assert_eq!(count::<StrategyCampToken>(&mut app), 0);

    let mut world = app.world().resource::<GameWorld>().0.clone();
    for road in &mut world.roads {
        road.encounter_chance = 0;
    }
    let falls = world.find_place("falls").unwrap();
    let travel = |hours| Command::Travel {
        to: falls,
        time: GameMinutes::from_hours(hours),
    };
    let split = varif_core::Split::ByHeads;
    for command in [travel(6), Command::MakeCamp, Command::LeaveCamp { split }] {
        world.apply(command).unwrap();
    }
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.fatigue = 100;
    }
    world.apply(travel(8)).unwrap();
    app.world_mut().resource_mut::<GameWorld>().0 = world.clone();
    app.update();
    app.update();

    assert_eq!(count::<StrategyCampToken>(&mut app), 1);
    assert_eq!(count::<ParchmentCampMark>(&mut app), 1);
    assert!(hud_string(&mut app).contains("Your camp:"));

    let ground = app.world().resource::<Ground>().gen.clone();
    let spots = app.world().resource::<StrategySpots>().clone();
    let camp = camp_map_point(&world, &spots, Some(&ground.roads)).unwrap();
    let party = party_map_point(&world, &spots, Some(&ground.roads));
    assert!(camp.distance(party) > 1.0, "{camp} {party}");
    app.world_mut().resource_mut::<StrategyView>().zoom = StrategyZoom::Close;
    app.world_mut().resource_mut::<StrategyView>().centre = camp;
    app.update();
    let at = window_at(&app, camp);
    app.world_mut().write_message(PointerGesture::Tap { at });
    app.update();
    app.update();
    assert!(app.world().resource::<CampTrip>().bound);
    assert_eq!(app.world().resource::<SelectedPlace>().0, None);
    assert!(hud_string(&mut app).contains("Selected: your camp"));

    // Back together, the marks are gone.
    let mut together = world;
    together.standing_camp = None;
    app.world_mut().resource_mut::<GameWorld>().0 = together;
    app.update();
    app.update();
    assert_eq!(count::<StrategyCampToken>(&mut app), 0);
    assert_eq!(count::<ParchmentCampMark>(&mut app), 0);
}

/// Picking, dragging and the marks work on the held sheet as they do on the
/// whole screen, and a tap past its edge picks nothing. The way to the picked
/// place is inked and measured.
#[test]
fn the_held_map_picks_a_place_and_inks_the_way() {
    let mut app = strategy_app(1920, 1080);
    app.world_mut().write_message(HudAction::ToggleMap);
    for _ in 0..8 {
        app.update();
    }
    assert!(app.world().resource::<StrategyView>().held);
    let spots = app.world().resource::<StrategySpots>().clone();
    let falls = first_leg().find_place("falls").unwrap();
    let party = app.world().resource::<StrategyView>().centre;
    assert_eq!(
        party,
        spots.of(first_leg().party_at),
        "it opens at the party"
    );
    let tap = |app: &mut App, point: Vec2| {
        let at = window_at(app, point);
        app.world_mut().write_message(PointerGesture::Tap { at });
        app.update();
        app.update();
        app.world().resource::<SelectedPlace>().0
    };

    app.world_mut().resource_mut::<StrategyView>().centre = spots.of(falls);
    assert_eq!(tap(&mut app, spots.of(falls)), Some(falls));
    let way = app.world().resource::<MapRoute>().way.clone();
    let way = way.expect("a way to the falls");
    assert!(way.points[0].distance(party) < 2.0);
    assert!(way.points.last().unwrap().distance(spots.of(falls)) < 2.0);
    assert!(count::<ParchmentRouteLine>(&mut app) > 0);
    let words = hud_string(&mut app);
    assert!(
        words.contains("leagues, about ") && words.contains(" on foot"),
        "{words}"
    );

    // With the falls under the hand at the canvas's edge, nothing is there.
    app.world_mut().resource_mut::<SelectedPlace>().0 = None;
    let scale = app.world().resource::<StrategyView>().zoom.map_scale();
    let aside = Vec2::new(300.0, 0.0) * scale;
    app.world_mut().resource_mut::<StrategyView>().centre = spots.of(falls) - aside;
    assert_eq!(tap(&mut app, spots.of(falls)), None);
    assert!(app.world().resource::<MapRoute>().way.is_none());
    assert_eq!(count::<ParchmentRouteLine>(&mut app), 0);
}

/// A tap where there is no place puts a pin there to travel to, and nothing is
/// left on the map unless it is kept. A mark is picked by a tap and rubbed out.
#[test]
fn a_tap_on_open_country_pins_it_and_marks_come_and_go() {
    use crate::game::marks::{Pin, SelectedPin};
    let mut app = strategy_app(1920, 1080);
    app.world_mut().write_message(HudAction::ToggleMap);
    for _ in 0..8 {
        app.update();
    }
    app.world_mut().resource_mut::<StrategyView>().zoom = StrategyZoom::Close;
    app.update();
    let spots = app.world().resource::<StrategySpots>().clone();
    let party = app.world().resource::<StrategyView>().centre;
    let gen = app.world().resource::<Ground>().gen.clone();
    let world = app.world().resource::<GameWorld>().0.clone();
    let lonely = |at: Vec2| spots.0.iter().all(|spot| spot.distance(at) > 12.0);
    let point = (0..16)
        .map(|i| party + Vec2::from_angle(i as f32 * std::f32::consts::TAU / 16.0) * 16.0)
        .find(|&at| {
            let cell = map_point_to_cell(at);
            lonely(at) && varif_core::way_across(&world, &gen, cell).is_some_and(|w| !w.short)
        })
        .expect("open country near the party");
    let tap = |app: &mut App, point: Vec2| {
        let at = window_at(app, point);
        app.world_mut().write_message(PointerGesture::Tap { at });
        app.update();
        app.update();
        app.world().resource::<SelectedPin>().0.clone()
    };
    let press = |app: &mut App, action: HudAction| {
        app.world_mut().write_message(action);
        app.update();
        app.update();
    };
    let marks = |app: &App| app.world().resource::<GameWorld>().0.known.marks.len();

    let Some(Pin::Point { cell, name }) = tap(&mut app, point) else {
        panic!("a pin where the tap fell");
    };
    assert!(world_cell_to_map(cell).distance(point) < 1.0);
    assert!(name.contains(" of "), "{name}");
    assert_eq!(marks(&app), 0);
    assert_eq!(count::<DrawnPin>(&mut app), 4, "one cross on its paper");
    let way = app.world().resource::<MapRoute>().way.clone();
    let way = way.expect("a way with no road");
    assert_eq!(way.across, Some(false));
    assert!(way.points[0].distance(party) < 2.0);
    assert!(way.points.last().unwrap().distance(point) < 1.0);
    let words = hud_string(&mut app);
    assert!(words.contains("across country"), "{words}");

    // Tapped again it is gone, and nothing was kept.
    assert_eq!(tap(&mut app, point), None);
    assert_eq!(count::<DrawnPin>(&mut app), 0);

    tap(&mut app, point);
    press(&mut app, HudAction::KeepMark);
    assert_eq!(marks(&app), 1);
    let falls = first_leg().find_place("falls").unwrap();
    app.world_mut().resource_mut::<StrategyView>().centre = spots.of(falls);
    tap(&mut app, spots.of(falls));
    assert_eq!(app.world().resource::<SelectedPlace>().0, Some(falls));
    assert_eq!(app.world().resource::<SelectedPin>().0, None);
    assert_eq!(count::<DrawnPin>(&mut app), 4, "the mark stays");

    app.world_mut().resource_mut::<StrategyView>().centre = party;
    assert!(matches!(tap(&mut app, point), Some(Pin::Mark(_))));
    assert_eq!(app.world().resource::<SelectedPlace>().0, None);
    press(&mut app, HudAction::RubOut);
    assert_eq!(marks(&app), 0);
    assert_eq!(app.world().resource::<SelectedPin>().0, None);
    assert_eq!(count::<DrawnPin>(&mut app), 0);
}

/// The planned way is as long as the roads it takes: from a town, from
/// partway along a road, and back the way the party came.
#[test]
fn the_planned_way_is_measured_from_where_the_party_stands() {
    let mut world = first_leg();
    for road in &mut world.roads {
        road.encounter_chance = 0;
    }
    let gen = super::super::ground::tests::slice_ground();
    let layout = GameLayout::default().0.positions(&world);
    let spots = StrategySpots(layout.into_iter().map(|(x, y)| Vec2::new(x, y)).collect());
    let start = world.party_at;
    let [falls, yhlgrym] = ["falls", "yhlgrym"].map(|key| world.find_place(key).unwrap());
    let way = |world: &VarifWorld, to| planned_way(world, &spots, Some(&gen), to);
    let miles = |a, b| world.road_between(a, b).unwrap().length;
    let (first, second) = (miles(start, falls), miles(falls, yhlgrym));

    assert_eq!(way(&world, falls).unwrap().length, Some(first));
    let whole = way(&world, yhlgrym).unwrap();
    assert_eq!(whole.length, Some(first + second));
    assert!(whole.time > way(&world, falls).unwrap().time);
    assert!(whole.words(world.travel_mode).ends_with("on foot"));
    assert!(way(&world, start).is_none(), "already there");

    let time = GameMinutes::from_hours(1);
    world.apply(Command::Travel { to: falls, time }).unwrap();
    let walked = world.journey.unwrap().walked;
    let on = way(&world, falls).unwrap();
    let back = way(&world, start).unwrap();
    let here = party_map_point(&world, &spots, Some(&gen.roads));
    assert_eq!(on.points[0], here);
    assert_eq!(back.points[0], here);
    assert!(back.time < on.time, "{back:?} {on:?}");
    assert_eq!(on.length, Some(first - walked));
}
