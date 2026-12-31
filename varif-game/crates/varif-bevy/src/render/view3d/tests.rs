use super::targets::{PixelVistaTargets, EFFECTS_FORMAT, ID_FORMAT, STARS_FORMAT};
use super::*;
use crate::render::camera::{
    fit_canvas, CanvasFit, CanvasSprite, PixelCanvas, PixelCanvasPlugin, WorldCamera,
    PERSPECTIVE_FOV_DEGREES,
};
use bevy::camera::{Hdr, Projection, RenderTarget};
use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::image::{ImageFilterMode, ImageSampler};
use bevy::render::render_resource::TextureFormat;
use bevy::render::view::{DebandDither, Msaa, Tonemapping};
use bevy::window::{PrimaryWindow, WindowResolution};

/// The canvas, its cameras and the 3D view, headless on a window of
/// `width` × `height` physical pixels.
pub(crate) fn view3d_app(width: u32, height: u32) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        PixelCanvasPlugin,
        View3dPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Mesh>()
    .init_asset::<StandardMaterial>();
    app.world_mut().spawn((
        Window {
            resolution: WindowResolution::new(width, height).with_scale_factor_override(1.0),
            ..default()
        },
        PrimaryWindow,
    ));
    app.update();
    app
}

/// Checks a whole shader module as naga does for the GPU.
pub(crate) fn validate_wgsl(wgsl: &str) {
    let module = naga::front::wgsl::parse_str(wgsl).expect("the WGSL parses");
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    )
    .validate(&module)
    .expect("the shader module validates");
}

/// Component `T` of the one entity marked `C`.
fn one<C: Component, T: Component + Clone>(app: &mut App) -> T {
    let world = app.world_mut();
    world
        .query_filtered::<&T, With<C>>()
        .single(world)
        .expect("exactly one")
        .clone()
}

fn image(app: &App, handle: &Handle<Image>) -> Image {
    app.world()
        .resource::<Assets<Image>>()
        .get(handle)
        .expect("the image exists")
        .clone()
}

fn assert_nearest(image: &Image) {
    let ImageSampler::Descriptor(sampler) = &image.sampler else {
        panic!("the target sets its own sampler");
    };
    assert_eq!(sampler.mag_filter, ImageFilterMode::Nearest);
    assert_eq!(sampler.min_filter, ImageFilterMode::Nearest);
}

/// The 3D canvas is 640 × 360 inside a 2 px guard, and the id and
/// effects targets match its image.
#[test]
fn the_3d_canvas_is_640_by_360_inside_a_2_px_guard() {
    let app = view3d_app(1920, 1080);
    assert_eq!(app.world().resource::<CanvasSize>().0, UVec2::new(640, 360));
    assert_eq!(*app.world().resource::<CanvasGuard>(), CanvasGuard(2));
    let canvas = image(&app, &app.world().resource::<PixelCanvas>().0);
    assert_eq!(canvas.size(), UVec2::new(644, 364));
    assert_eq!(
        canvas.texture_descriptor.format,
        TextureFormat::Rgba8UnormSrgb
    );
    assert_nearest(&canvas);
    // The id and effects targets match the canvas image.
    let targets = app.world().resource::<PixelVistaTargets>().clone();
    let id = image(&app, &targets.id);
    let effects = image(&app, &targets.effects);
    let stars = image(&app, &targets.stars);
    for (target, format) in [
        (&id, ID_FORMAT),
        (&effects, EFFECTS_FORMAT),
        (&stars, STARS_FORMAT),
    ] {
        assert_eq!(target.size(), UVec2::new(644, 364));
        assert_eq!(target.texture_descriptor.format, format);
        assert_nearest(target);
    }
    assert_eq!(ID_FORMAT, TextureFormat::R16Uint);
    assert_eq!(EFFECTS_FORMAT, TextureFormat::Rgba16Float);
}

/// The world camera is 3D and HDR, with a tone curve and no MSAA or
/// dither, drawing into the canvas at 60° across the shown canvas.
#[test]
fn the_world_camera_is_3d_and_hdr_with_msaa_and_dither_off() {
    let mut app = view3d_app(1920, 1080);
    let canvas = app.world().resource::<PixelCanvas>().0.clone();
    let world = app.world_mut();
    let mut cameras = world.query_filtered::<Entity, (With<WorldCamera>, With<Camera3d>)>();
    assert_eq!(cameras.iter(world).count(), 1, "one 3D world camera");
    assert_eq!(
        world
            .query_filtered::<Entity, (With<WorldCamera>, With<Camera2d>)>()
            .iter(world)
            .count(),
        0,
        "no flat world camera"
    );
    assert_eq!(one::<WorldCamera, Msaa>(&mut app), Msaa::Off);
    let _hdr = one::<WorldCamera, Hdr>(&mut app);
    assert_eq!(
        one::<WorldCamera, Tonemapping>(&mut app),
        Tonemapping::TonyMcMapface
    );
    assert_eq!(
        one::<WorldCamera, DebandDither>(&mut app),
        DebandDither::Disabled
    );
    let _depth_prepass = one::<WorldCamera, DepthPrepass>(&mut app);
    assert_eq!(
        one::<WorldCamera, PixelVistaSurfacePass>(&mut app),
        PixelVistaSurfacePass
    );
    assert!(app.world().contains_resource::<SurfacePaletteGpu>());
    let target = one::<WorldCamera, RenderTarget>(&mut app);
    assert!(matches!(target, RenderTarget::Image(image) if image.handle == canvas));
    let Projection::Perspective(projection) = one::<WorldCamera, Projection>(&mut app) else {
        panic!("the 3D world camera has a perspective projection");
    };
    // Bevy's angle is vertical, over the whole 364 px image. Taken per
    // pixel to the 320 px half of the shown width, it is 30° each way.
    let per_pixel = (projection.fov / 2.0).tan() / 182.0;
    let across = (per_pixel * 320.0).atan().to_degrees() * 2.0;
    assert!(
        (across - PERSPECTIVE_FOV_DEGREES).abs() < 1e-3,
        "{across}° across"
    );
    assert!((projection.aspect_ratio - 644.0 / 364.0).abs() < 1e-6);
}

/// Done when (Pixel Vista roadmap step 43): the test scene shows sharp
/// square pixels at ×2, ×3 and ×4. Headless, that is: the shown canvas
/// is the 640 × 360 inside of the guard, sampled nearest, at a whole
/// scale, on a whole screen pixel. How it looks is checked on screen.
#[test]
fn the_canvas_shows_whole_square_pixels_at_x2_x3_and_x4() {
    for (width, height, scale) in [(1280, 720, 2), (1920, 1080, 3), (2560, 1440, 4)] {
        let mut app = view3d_app(width, height);
        assert_eq!(
            *app.world().resource::<CanvasFit>(),
            CanvasFit {
                scale,
                offset: IVec2::ZERO
            },
            "{width} × {height}"
        );
        let sprite = one::<CanvasSprite, Sprite>(&mut app);
        assert_eq!(
            sprite.custom_size,
            Some(Vec2::new(640.0, 360.0) * scale as f32)
        );
        assert_eq!(
            sprite.rect,
            Some(Rect::new(2.0, 2.0, 642.0, 362.0)),
            "the guard is not shown"
        );
        assert_eq!(
            one::<CanvasSprite, Transform>(&mut app)
                .translation
                .truncate(),
            Vec2::ZERO
        );
        assert_nearest(&image(&app, &sprite.image));
    }
    // A window that is not a whole multiple keeps whole pixels too.
    let fit = fit_canvas(UVec2::new(1366, 768), CANVAS_3D);
    assert_eq!(
        fit,
        CanvasFit {
            scale: 2,
            offset: IVec2::new(43, 24)
        }
    );
}

/// Runs `app` until every chunk of the 7 × 7 around the focus is drawn
/// and every far level is up, and returns the drawn chunks.
pub(crate) fn stream_in(app: &mut App) -> Vec<varif_core::ChunkCoord> {
    use super::ground::{TerrainChunk, ViewFocus};
    use super::stream::{ring, VIEW_RADIUS};
    let mut drawn = Vec::new();
    for _ in 0..6000 {
        app.update();
        let world = app.world_mut();
        drawn = world
            .query::<&TerrainChunk>()
            .iter(world)
            .map(|chunk| chunk.0)
            .collect();
        let levels = world.query::<&super::far::FarLevel>().iter(world).count();
        let Some(centre) = world
            .get_resource::<ViewFocus>()
            .map(|focus| focus.cell.chunk())
        else {
            continue;
        };
        if levels == super::far::FAR_LEVELS as usize
            && ring(centre, VIEW_RADIUS)
                .iter()
                .all(|coord| drawn.contains(coord))
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    drawn
}

/// The render distance changes while the game runs (Casimir, 22 Dec
/// 2026): made short, the far levels past it and the outer chunks go at
/// once, and made long again they are all built back.
#[test]
fn the_render_distance_changes_while_the_game_runs() {
    use super::far::{FarLevel, LevelFrame, FAR_LEVELS};
    use super::ground::{TerrainChunk, TerrainStream};
    use super::stream::{mesh_radius, VIEW_RADIUS};
    use crate::game::testing::first_leg;
    use crate::settings::{Graphics, GraphicsChoice, Settings};
    use crate::InsertWorld;

    /// The far levels drawn, nearest first, and how many near chunks.
    type Drawn = (Vec<LevelFrame>, usize);

    let mut app = view3d_app(1920, 1080);
    app.insert_world(first_leg());
    stream_in(&mut app);
    let set = |app: &mut App, graphics: Graphics| {
        let mut settings = app.world_mut().resource_mut::<Settings>();
        settings.choose(GraphicsChoice::FarLevels(graphics.far_levels));
        settings.choose(GraphicsChoice::NearRadius(graphics.near_radius));
    };
    let drawn = |app: &mut App| -> Drawn {
        let world = app.world_mut();
        let mut levels: Vec<_> = world
            .query::<&FarLevel>()
            .iter(world)
            .map(|level| level.0)
            .collect();
        levels.sort_by_key(|frame| frame.level);
        let chunks = world.query::<&TerrainChunk>().iter(world).count();
        (levels, chunks)
    };
    let side = |radius| (2 * mesh_radius(radius) + 1).pow(2) as usize;

    let short = Graphics {
        far_levels: 2,
        near_radius: 1,
        ..Graphics::default()
    };
    let (full_levels, _) = drawn(&mut app);
    assert_eq!(full_levels.len(), FAR_LEVELS as usize);
    set(&mut app, short);
    app.update();
    let (levels, chunks) = drawn(&mut app);
    assert_eq!(levels.len(), 2);
    assert!(chunks <= side(1), "{chunks} chunks");
    // The hole in level 1 closes in on the smaller ring.
    let settle = |app: &mut App, done: &dyn Fn(&Drawn) -> bool| {
        for _ in 0..6000 {
            app.update();
            if done(&drawn(app)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("it never settles: {:?}", drawn(app));
    };
    let hole = |levels: &[LevelFrame]| levels[0].hole_max.0 - levels[0].hole_min.0;
    let cells = |radius| (2 * radius + 1) * varif_core::CHUNK_SIZE;
    settle(&mut app, &|(levels, _)| hole(levels) == cells(1));

    // Drawn far again, the hole opens only once the wider ring is built.
    set(&mut app, Graphics::default());
    app.update();
    let near_radius = app.world().resource::<TerrainStream>().near_radius;
    assert_eq!(near_radius, Some(1));
    settle(&mut app, &|(levels, chunks)| {
        *levels == full_levels && *chunks >= side(VIEW_RADIUS)
    });
}

/// What the world camera draws from, and when each part last changed.
fn camera_state(
    app: &mut App,
) -> (
    Transform,
    Projection,
    Option<Rect>,
    [bevy::ecs::change_detection::Tick; 3],
) {
    let world = app.world_mut();
    let (transform, projection) = world
        .query_filtered::<(Ref<Transform>, Ref<Projection>), With<WorldCamera>>()
        .single(world)
        .expect("one world camera");
    let (t, p) = (
        (*transform, transform.last_changed()),
        ((*projection).clone(), projection.last_changed()),
    );
    let sprite = world
        .query_filtered::<Ref<Sprite>, With<CanvasSprite>>()
        .single(world)
        .expect("one canvas sprite");
    (t.0, p.0, sprite.rect, [t.1, p.1, sprite.last_changed()])
}

/// Done when (Pixel Vista roadmap step 47): a still camera gives 0
/// changed pixels in both modes. Headless, that is: with no input, the
/// world camera's place, turn and projection and the canvas's slide are
/// not just equal frame to frame but never written, in third person
/// and in first person, after the ground has streamed in. What the
/// pixels are is then a pure function of an unchanged scene; the
/// on-screen capture is step 50's.
#[test]
fn a_still_camera_changes_nothing_in_either_mode() {
    use super::rig::{CameraRig, RigMode};
    use crate::game::testing::first_leg;
    use crate::InsertWorld;

    let mut app = view3d_app(1920, 1080);
    app.insert_world(first_leg());
    stream_in(&mut app);
    for mode in [RigMode::ThirdPerson, RigMode::FirstPerson] {
        app.world_mut().resource_mut::<CameraRig>().set_mode(mode);
        for _ in 0..3 {
            app.update();
        }
        let before = camera_state(&mut app);
        for _ in 0..60 {
            app.update();
        }
        let after = camera_state(&mut app);
        assert_eq!(before.0, after.0, "{mode:?}: the camera stays put");
        assert_eq!(before.2, after.2, "{mode:?}: the canvas stays put");
        assert_eq!(before.3, after.3, "{mode:?}: nothing is rewritten");
        let Projection::Perspective(projection) = after.1 else {
            panic!("perspective");
        };
        let per_pixel = (projection.fov / 2.0).tan() / 182.0;
        let across = (per_pixel * 320.0).atan().to_degrees() * 2.0;
        let wanted = app.world().resource::<CameraRig>().fov_degrees(75.0);
        assert!((across - wanted).abs() < 1e-3, "{mode:?}: {across}°");
    }
}

/// Done when (Pixel Vista roadmap step 61): drop in and pull out
/// still change nothing. At breakfast, with the chimneys smoking and
/// the water glinting, drawing the 3D view leaves the world exactly as
/// it was, and dropping in and pulling out of it afterwards gives the
/// same bubble and the same world as it does on a world the view never
/// saw.
#[test]
fn smoke_and_glints_leave_drop_in_and_pull_out_unchanged() {
    use super::effects::EffectsFrame;
    use super::surface::WaterGlints;
    use crate::game::testing::first_leg;
    use crate::game::GameWorld;
    use crate::InsertWorld;
    use varif_core::Bubble;

    let mut world = first_leg();
    (world.hour, world.minute) = (7, 15);
    let untouched = world.clone();
    let mut app = view3d_app(1920, 1080);
    app.insert_world(world);
    stream_in(&mut app);
    let mut steps = Vec::new();
    for _ in 0..30 {
        app.update();
        steps.push(app.world().resource::<WaterGlints>().step);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        !app.world().resource::<EffectsFrame>().smokes.is_empty(),
        "the chimneys smoke at breakfast"
    );
    assert!(steps.first() < steps.last(), "the glints step: {steps:?}");
    let seen = app.world().resource::<GameWorld>().0.clone();
    assert_eq!(seen, untouched, "the view wrote nothing back");

    let gen = super::ground::tests::slice_ground();
    let round_trip = |mut world: varif_core::World| {
        let bubble = Bubble::drop_in(&world, &gen).expect("drops in");
        bubble.pull_out(&mut world, &gen).expect("pulls out");
        (bubble, world)
    };
    assert_eq!(round_trip(seen), round_trip(untouched));
}

/// The party's stand-in stands on the party's feet in third person,
/// in front of the camera, and hides in first person.
#[test]
fn the_party_stands_in_front_of_the_third_person_camera() {
    use super::ground::{GroundOrigin, TerrainStream, ViewFocus};
    use super::party_model::PartyModel;
    use super::rig::{feet_height, feet_position, CameraRig, RigMode};
    use crate::game::testing::first_leg;
    use crate::InsertWorld;

    let mut app = view3d_app(1920, 1080);
    app.insert_world(first_leg());
    stream_in(&mut app);
    app.update();
    let focus = app.world().resource::<ViewFocus>().clone();
    let origin = *app.world().resource::<GroundOrigin>();
    let height = feet_height(app.world().resource::<TerrainStream>(), &focus)
        .expect("the focus's chunk is built");
    // The altitude meter reads the ground they stand on.
    let meter = one::<super::compass::Compass, Text>(&mut app);
    let reads = super::compass::altitude_label(height);
    assert!(meter.0.ends_with(&reads), "{:?} for {reads}", meter.0);
    let feet = feet_position(&focus, height, origin);
    let model = one::<PartyModel, Transform>(&mut app);
    assert!(
        (model.translation - feet).length() < 1e-4,
        "{:?} at the feet {feet:?}",
        model.translation
    );
    assert_eq!(
        one::<PartyModel, Visibility>(&mut app),
        Visibility::Inherited
    );
    // The camera looks towards it.
    let camera = one::<WorldCamera, Transform>(&mut app);
    let chest = feet + Vec3::Y * 1.2 - camera.translation;
    let forward = camera.rotation * Vec3::NEG_Z;
    assert!(
        forward.dot(chest.normalize()) > 0.9,
        "{forward:?} {chest:?}"
    );

    app.world_mut()
        .resource_mut::<CameraRig>()
        .set_mode(RigMode::FirstPerson);
    app.update();
    assert_eq!(one::<PartyModel, Visibility>(&mut app), Visibility::Hidden);

    // Fog lies about them in foggy weather, and in no other.
    app.insert_resource(crate::game::clock::ClockHeld);
    for sky in [
        varif_core::SkyState::Fog,
        varif_core::SkyState::Haze,
        varif_core::SkyState::Fog,
    ] {
        let mut game = app.world_mut().resource_mut::<crate::game::GameWorld>();
        game.0.weather_override = Some(sky);
        app.world_mut()
            .resource_scope(|_, mut air: Mut<super::volumes::AirWorks>| {
                *air = default();
                air.is_drawn = true;
            });
        for _ in 0..4 {
            app.update();
        }
        let frame = app.world().resource::<super::volumes::AirFrame>();
        let look = frame.look.expect("there is air about them");
        assert_eq!(
            look.fog.w > 0.0,
            sky == varif_core::SkyState::Fog,
            "{sky:?}"
        );
    }
}

/// Talking in first person turns the view to the speaker and narrows it,
/// whatever the mouse and V do meanwhile, and leaving puts the camera
/// back exactly where it was. In third person a talk changes nothing.
#[test]
fn a_talk_in_first_person_frames_the_speaker_and_then_lets_go() {
    use super::rig::{CameraRig, RigMode};
    use super::talk::{EASE_SECONDS, TALK_NARROWING};
    use crate::game::level::ActiveBubble;
    use crate::game::testing::first_leg;
    use crate::game::GameWorld;
    use crate::settings::Settings;
    use crate::InsertWorld;
    use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;
    use varif_core::Bubble;

    let world = first_leg();
    let bren = world.person_by_key("bren").unwrap();
    let gen = super::ground::tests::slice_ground();
    let mut bubble = Bubble::drop_in(&world, &gen).expect("drops in");
    // Two cells east of the party.
    bubble.people = vec![(bren, bubble.party.offset(2, 0))];
    let mut app = view3d_app(1920, 1080);
    app.insert_world(world);
    app.insert_resource(ActiveBubble(Some(bubble)));
    stream_in(&mut app);
    let frame = Duration::from_millis(50);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(frame))
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<AccumulatedMouseScroll>()
        .init_resource::<AccumulatedMouseMotion>();
    let settle = |app: &mut App| {
        for _ in 0..(EASE_SECONDS / frame.as_secs_f32()) as u32 + 3 {
            app.update();
        }
    };
    let talk = |app: &mut App, who| {
        app.world_mut().resource_mut::<GameWorld>().0.conversation = who;
    };
    let across = |projection: &Projection| {
        let Projection::Perspective(projection) = projection else {
            panic!("perspective");
        };
        let per_pixel = (projection.fov / 2.0).tan() / 182.0;
        (per_pixel * 320.0).atan().to_degrees() * 2.0
    };
    // The camera's place and turn, its width, and the canvas's slide.
    let seen = |app: &mut App| {
        let (transform, projection, slide, _) = camera_state(app);
        (transform, across(&projection), slide)
    };
    app.world_mut()
        .resource_mut::<Settings>()
        .set_first_person_fov(85);

    settle(&mut app);
    let third = seen(&mut app);
    assert!((third.1 - 60.0).abs() < 1e-3);
    talk(&mut app, Some(bren));
    settle(&mut app);
    assert_eq!(seen(&mut app), third, "third person never changes");
    // The view a talk began in is the one it ends in.
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::KeyV);
    app.update();
    assert_eq!(seen(&mut app), third);
    talk(&mut app, None);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .reset_all();
    settle(&mut app);

    let rig = {
        let mut rig = app.world_mut().resource_mut::<CameraRig>();
        rig.set_mode(RigMode::FirstPerson);
        rig.yaw = 200.0;
        *rig
    };
    settle(&mut app);
    let before = seen(&mut app);
    assert!((before.1 - 85.0).abs() < 1e-3);

    talk(&mut app, Some(bren));
    app.update();
    let first = seen(&mut app);
    assert!(first.0 != before.0 && first.1 > 75.1, "it eases");
    settle(&mut app);
    let framed = seen(&mut app);
    let ahead = framed.0.rotation * Vec3::NEG_Z;
    // At Bren's stand-in, a little to one side of the middle of his cell.
    let party = one::<super::party_model::PartyModel, Transform>(&mut app);
    let mut models = app
        .world_mut()
        .query::<(&super::townsfolk::Townsperson, &Transform)>();
    let mut models = models.iter(app.world());
    let them = models.find(|(who, _)| who.0 == bren).expect("drawn").1;
    let way = (them.translation - party.translation).with_y(0.0);
    let off = ahead.with_y(0.0).angle_between(way).to_degrees();
    assert!(
        ahead.x > 0.9 && off < 0.1,
        "looks east: {ahead}, {off}° off"
    );
    assert!((framed.1 - (85.0 - TALK_NARROWING)).abs() < 1e-3);
    // Mouse look, the wheel and V are left alone while it holds.
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::KeyV);
    app.world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .press(MouseButton::Right);
    app.insert_resource(AccumulatedMouseMotion {
        delta: Vec2::new(300.0, 40.0),
    });
    app.world_mut()
        .resource_mut::<AccumulatedMouseScroll>()
        .delta = Vec2::NEG_Y;
    app.update();
    assert_eq!(seen(&mut app), framed);
    assert_eq!(*app.world().resource::<CameraRig>(), rig);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .reset_all();
    app.world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .reset_all();
    app.insert_resource(AccumulatedMouseMotion::default())
        .insert_resource(AccumulatedMouseScroll::default());

    talk(&mut app, None);
    settle(&mut app);
    let after = seen(&mut app);
    assert_eq!(after, before);
}

/// A body and a grave stand near where they were left, off the map only,
/// and go when they do; the view changes nothing in the world.
#[test]
fn the_dead_lie_where_they_were_left() {
    use super::dead::DeadProp;
    use super::ground::{cell_position, GroundOrigin};
    use super::strategy::StrategyView;
    use crate::game::testing::first_leg;
    use crate::game::GameWorld;
    use crate::InsertWorld;
    use varif_core::{spot_cell, Command, DebugCommand, PersonId, Rest, Tend};

    let mut world = first_leg();
    let gen = super::ground::tests::slice_ground();
    let others: Vec<_> = (0..world.people.len() as u32)
        .map(PersonId)
        .filter(|&id| !world.person(id).unwrap().is_player())
        .take(2)
        .collect();
    for &person in &others {
        let leave = DebugCommand::LeaveBody { person };
        world.apply(Command::Debug(leave)).unwrap();
    }
    let tend = Tend::LayToRest {
        how: Rest::Grave,
        at_dawn: false,
    };
    let person = others[1];
    world.apply(Command::TendDead { person, tend }).unwrap();
    let near = spot_cell(&world, &gen, world.party_spot()).unwrap();

    let mut app = view3d_app(1920, 1080);
    app.insert_world(world.clone());
    stream_in(&mut app);
    app.update();
    let models = |app: &mut App| -> Vec<(DeadProp, Vec3)> {
        let world = app.world_mut();
        let mut found: Vec<_> = world
            .query::<(&DeadProp, &Transform)>()
            .iter(world)
            .map(|(prop, at)| (*prop, at.translation))
            .collect();
        found.sort_by_key(|m| m.0);
        found
    };
    let drawn = models(&mut app);
    let props: Vec<_> = drawn.iter().map(|m| (m.0.person, m.0.mark)).collect();
    assert_eq!(props, [(others[0], None), (person, Some(Rest::Grave))]);
    let origin = *app.world().resource::<GroundOrigin>();
    let near = cell_position(near, 0.0, origin);
    for (_, at) in &drawn {
        assert!((*at - near).with_y(0.0).length() < 10.0, "{at} {near}");
    }
    assert_ne!(drawn[0].1, drawn[1].1);
    assert_eq!(app.world().resource::<GameWorld>().0, world);

    app.world_mut().resource_mut::<StrategyView>().manual_open = true;
    app.update();
    assert!(models(&mut app).is_empty());
    app.world_mut().resource_mut::<StrategyView>().manual_open = false;
    app.world_mut().resource_mut::<GameWorld>().0.bodies.clear();
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(models(&mut app).len(), 1);
}

/// Every creature in the bubble has one model, where it stands, with an
/// outline of its own; the models go with the creatures, on the map and
/// in a fight, and the view changes nothing in the world.
#[test]
fn each_creature_in_the_bubble_has_one_model() {
    use super::ground::{cell_position, GroundOrigin};
    use super::mob_model::MobModel;
    use super::strategy::StrategyView;
    use super::surface::{SurfaceObjectId, SURFACE_ID_OBJECT_BASE};
    use crate::game::level::ActiveBubble;
    use crate::game::testing::first_leg;
    use crate::game::GameWorld;
    use crate::InsertWorld;
    use std::collections::BTreeSet;
    use varif_core::{Bubble, Command, MobId, MobInstance, MobState, MobUid};

    let world = first_leg();
    let gen = super::ground::tests::slice_ground();
    let mut bubble = Bubble::drop_in(&world, &gen).expect("drops in");
    let creature = |n: u64, def: &str| MobInstance {
        uid: MobUid(n),
        def: MobId::new(def),
        cell: bubble.party.offset(3 * n as i32, 2),
        home: bubble.centre,
        state: MobState::Idle,
    };
    let mobs = vec![
        creature(1, "deer"),
        creature(2, "deer"),
        creature(3, "mahni"),
    ];
    bubble.mobs = mobs.clone();
    let mut app = view3d_app(1920, 1080);
    app.insert_world(world.clone());
    app.insert_resource(ActiveBubble(Some(bubble)));
    stream_in(&mut app);
    app.update();
    let models = |app: &mut App| -> Vec<(MobUid, u16, Vec3)> {
        let world = app.world_mut();
        let mut found: Vec<_> = world
            .query::<(&MobModel, &SurfaceObjectId, &Transform)>()
            .iter(world)
            .map(|(model, id, at)| (model.0, id.0, at.translation))
            .collect();
        found.sort_by_key(|m| m.0);
        found
    };
    let drawn = models(&mut app);
    let uids = |drawn: &[(MobUid, u16, Vec3)]| drawn.iter().map(|m| m.0 .0).collect::<Vec<_>>();
    assert_eq!(uids(&drawn), [1, 2, 3]);
    let ids: BTreeSet<u16> = drawn.iter().map(|m| m.1).collect();
    assert_eq!(ids.len(), 3);
    assert!(ids.iter().all(|&id| id >= SURFACE_ID_OBJECT_BASE));
    let origin = *app.world().resource::<GroundOrigin>();
    for (model, creature) in drawn.iter().zip(&mobs) {
        let wanted = cell_position(creature.cell, 0.0, origin);
        assert!((model.2 - wanted).with_y(0.0).length() < 1e-3, "{model:?}");
    }
    assert_eq!(app.world().resource::<GameWorld>().0, world);

    // One leaves the bubble.
    let mut bubble = app.world_mut().resource_mut::<ActiveBubble>();
    bubble.0.as_mut().unwrap().mobs.remove(1);
    app.update();
    assert_eq!(uids(&models(&mut app)), [1, 3]);

    // None on the map, all back on the ground.
    let held = app.world_mut().resource_mut::<ActiveBubble>().0.take();
    app.world_mut().resource_mut::<StrategyView>().manual_open = true;
    app.update();
    assert!(app.world().resource::<StrategyView>().active, "on the map");
    assert!(models(&mut app).is_empty());
    app.world_mut().resource_mut::<ActiveBubble>().0 = held;
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(uids(&models(&mut app)), [1, 3]);

    // None in a fight.
    app.world_mut()
        .resource_mut::<GameWorld>()
        .0
        .apply(Command::MeetMobs {
            mob: MobId::new("wolf"),
            count: 2,
        })
        .unwrap();
    app.update();
    assert!(models(&mut app).is_empty());
}

/// Casimir, 30 Dec 2026: the company goes with the player in the world, rides
/// when they ride, and travels in the wagons, those who aren't of the five
/// first.
#[test]
fn the_company_goes_with_the_party_on_foot_on_horses_and_in_wagons() {
    use super::company::{Train, Travellers};
    use super::party_model::{PartyHorse, PartyModel};
    use super::townsfolk::Townsperson;
    use crate::game::testing::first_leg;
    use crate::game::GameWorld;
    use crate::InsertWorld;
    use varif_core::{Command, DebugCommand, GameMinutes, TravelMode};

    let mut world = first_leg();
    let donold = world.person_by_key("donold").unwrap();
    while world.party_ids().len() < 9 {
        let mut friend = world.person(donold).unwrap().clone();
        friend.key = format!("friend{}", world.people.len());
        world.people.push(friend);
    }
    let to = world.find_place("falls").unwrap();
    let time = GameMinutes::from_hours(2);
    for road in &mut world.roads {
        road.encounter_chance = 0;
    }
    world.apply(Command::Travel { to, time }).unwrap();
    let mut app = view3d_app(1920, 1080);
    app.insert_world(world);
    stream_in(&mut app);
    app.update();

    // How far each model is from the player's, in metres, and how high.
    let company = |app: &mut App| -> Vec<Vec3> {
        let party = one::<PartyModel, Transform>(app).translation;
        let world = app.world_mut();
        let mut models = world.query_filtered::<&Transform, With<Townsperson>>();
        models.iter(world).map(|m| m.translation - party).collect()
    };
    let train = |app: &mut App| {
        let world = app.world_mut();
        let mut train = world.query::<&Train>();
        let count = |is: fn(&Train) -> bool, train: &Vec<Train>| {
            train.iter().filter(|thing| is(thing)).count()
        };
        let train = train.iter(world).copied().collect();
        (
            count(|t| matches!(t, Train::Horse(..)), &train),
            count(|t| matches!(t, Train::Ox(_)), &train),
            count(|t| matches!(t, Train::Wagon(_)), &train),
        )
    };
    let on_foot = company(&mut app);
    assert_eq!(on_foot.len(), 8);
    for (i, a) in on_foot.iter().enumerate() {
        assert!((0.8..20.0).contains(&a.length()), "{a}");
        assert!(on_foot[..i].iter().all(|b| a.distance(*b) > 0.5), "{a}");
    }
    assert_eq!(train(&mut app), (0, 0, 0));
    assert_eq!(one::<PartyHorse, Visibility>(&mut app), Visibility::Hidden);

    // Everyone rides, or nobody does.
    let stood = one::<PartyModel, Transform>(&mut app).translation.y;
    let set = |app: &mut App, mode| {
        let mut game = app.world_mut().resource_mut::<GameWorld>();
        game.0.travel_mode = mode;
        app.update();
    };
    set(&mut app, TravelMode::Horse);
    assert_eq!(train(&mut app), (8, 0, 0));
    assert_eq!(
        one::<PartyHorse, Visibility>(&mut app),
        Visibility::Inherited
    );
    assert!(one::<PartyModel, Transform>(&mut app).translation.y > stood + 0.5);

    // One wagon: the three who aren't of the five sit in it, and three of
    // those; two walk beside the player.
    set(&mut app, TravelMode::OnFoot);
    let mut game = app.world_mut().resource_mut::<GameWorld>();
    let provision = DebugCommand::Provision { days: 1 };
    game.0.apply(Command::Debug(provision)).unwrap();
    assert_eq!(game.0.wagons_driven(), 1);
    app.update();
    let places = app.world().resource::<Travellers>().clone();
    assert!(!places.player_rides);
    let there = company(&mut app).len();
    assert_eq!((there, train(&mut app)), (8, (0, 2, 1)));
}

/// The company does as it likes round a party that stands: everyone goes
/// somewhere, and nobody is lost. In a camp they go to their seats, and get
/// up from them again.
#[test]
fn the_company_wanders_while_the_party_stands_and_in_camp() {
    use super::townsfolk::{Townsperson, Walker};
    use crate::game::testing::first_leg;
    use crate::game::GameWorld;
    use crate::InsertWorld;
    use bevy::platform::collections::HashMap;
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;
    use varif_core::{plan_camp, Command, GameMinutes};

    let mut world = first_leg();
    let donold = world.person_by_key("donold").unwrap();
    while world.party_ids().len() < 5 {
        let mut friend = world.person(donold).unwrap().clone();
        friend.key = format!("friend{}", world.people.len());
        world.people.push(friend);
    }
    let to = world.find_place("falls").unwrap();
    for road in &mut world.roads {
        road.encounter_chance = 0;
    }
    let time = GameMinutes::from_hours(2);
    world.apply(Command::Travel { to, time }).unwrap();
    let mut app = view3d_app(1920, 1080);
    app.insert_world(world);
    stream_in(&mut app);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        200,
    )));
    // Lets a minute pass. How far each was from the player at the most, how
    // far each walked in all, and for how many frames each sat.
    let minute = |app: &mut App| {
        let mut all: HashMap<_, (f32, f32, u32)> = HashMap::default();
        let mut last: HashMap<_, Vec3> = HashMap::default();
        for _ in 0..300 {
            app.update();
            let party = one::<super::party_model::PartyModel, Transform>(app).translation;
            let world = app.world_mut();
            let mut models = world.query::<(&Townsperson, &Walker, &Transform)>();
            for (who, walker, at) in models.iter(world) {
                let seen = all.entry(who.0).or_default();
                seen.0 = seen.0.max(at.translation.distance(party));
                let before = last.insert(who.0, at.translation);
                let step = before.map_or(0.0, |before| at.translation.distance(before));
                assert!(step < 2.5, "nobody jumps: {step}");
                seen.1 += step;
                seen.2 += u32::from(walker.sits.is_some());
            }
        }
        all.into_values().collect::<Vec<_>>()
    };
    let on_the_road = minute(&mut app);
    assert_eq!(on_the_road.len(), 4);
    for (far, walked, sat) in on_the_road {
        assert!(far < 45.0 && walked > 3.0 && sat == 0, "{far} {walked}");
    }

    let gen = super::ground::tests::slice_ground();
    let mut game = app.world_mut().resource_mut::<GameWorld>();
    let layout = plan_camp(&game.0, &gen, None).expect("room for a camp");
    (game.0.camped, game.0.camp) = (true, Some(layout));
    minute(&mut app);
    let in_camp = [minute(&mut app), minute(&mut app)].concat();
    assert_eq!(in_camp.len(), 8);
    let sat = in_camp.iter().filter(|(.., sat)| *sat > 0).count();
    let stood = in_camp.iter().filter(|(.., sat)| *sat < 300).count();
    assert!(sat > 2 && stood > 2, "{in_camp:?}");
}

/// Everyone living in the bubble has one model, where the core has them.
/// It follows them as they idle, someone beside the party is offered and
/// talked to with the key and turns to it, and none shows on the map.
/// Drawing them changes nothing in the world.
#[test]
fn the_townspeople_are_drawn_where_they_are_and_can_be_talked_to() {
    use super::ground::{cell_position, GroundOrigin};
    use super::strategy::StrategyView;
    use super::townsfolk::{TalkPrompt, Townsperson, EASE_SECONDS, KEEP_APART, TALK_KEY};
    use crate::game::level::ActiveBubble;
    use crate::game::testing::first_leg;
    use crate::game::{GameCommand, GameWorld, Mode};
    use crate::InsertWorld;
    use bevy::state::app::StatesPlugin;
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;
    use varif_core::sandbox::stand_before;
    use varif_core::{Bubble, Command, PersonId, WorldCell};

    let mut world = first_leg();
    let syla = world.person_by_key("syla").unwrap();
    world.hour = 10;
    stand_before(&mut world, syla);
    let gen = super::ground::tests::slice_ground();
    let bubble = Bubble::drop_in(&world, &gen).expect("drops in");
    let mut app = view3d_app(1920, 1080);
    app.add_plugins(StatesPlugin)
        .insert_state(Mode::Place)
        .add_message::<GameCommand>()
        .init_resource::<ButtonInput<KeyCode>>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )));
    app.insert_world(world.clone());
    app.insert_resource(ActiveBubble(Some(bubble)));
    stream_in(&mut app);
    app.update();
    let models = |app: &mut App| -> Vec<(PersonId, Transform)> {
        let world = app.world_mut();
        let mut found: Vec<_> = world
            .query::<(&Townsperson, &Transform)>()
            .iter(world)
            .map(|(who, at)| (who.0, *at))
            .collect();
        found.sort_by_key(|m| m.0);
        found
    };
    let people = |app: &App| -> Vec<(PersonId, WorldCell)> {
        let bubble = app.world().resource::<ActiveBubble>().0.as_ref().unwrap();
        bubble.people.clone()
    };
    let in_place = |app: &mut App| {
        let origin = *app.world().resource::<GroundOrigin>();
        let (mut drawn, people) = (models(app), people(app));
        // Those who came with the party stay by it.
        let world = app.world().resource::<GameWorld>().0.clone();
        let company = world.company_here();
        let came = drawn.len();
        drawn.retain(|(who, _)| !company.contains(who));
        assert_eq!(came - drawn.len(), company.len() - 1);
        assert!(drawn.len() > 1);
        assert_eq!(drawn.len(), people.len());
        for ((who, at), (id, cell)) in drawn.iter().zip(&people) {
            assert_eq!(who, id);
            let off = (at.translation - cell_position(*cell, 0.0, origin)).with_y(0.0);
            // Half a cell each way, and to their own side of it.
            let most = (0.5 * 2f32.sqrt() + KEEP_APART) * super::terrain::CELL_METRES;
            assert!(off.length() <= most, "{id:?} is {off} off");
        }
        drawn
    };
    let before = in_place(&mut app);
    assert_eq!(app.world().resource::<GameWorld>().0, world);

    // A while on they have moved, and their models after them.
    let mut game = app.world_mut().resource_mut::<GameWorld>();
    game.0.let_idle(60);
    let world = game.0.clone();
    let mut active = app.world_mut().resource_mut::<ActiveBubble>();
    active.0.as_mut().unwrap().place_people(&world, &gen);
    for _ in 0..(EASE_SECONDS / 0.1) as u32 + 1 {
        app.update();
    }
    assert_ne!(in_place(&mut app), before);

    // Syla keeps to her stall, with the party at it.
    let prompt = |app: &mut App| {
        let world = app.world_mut();
        let mut prompts = world.query_filtered::<(&Text, &Node), With<TalkPrompt>>();
        let (text, node) = prompts.single(world).unwrap();
        (node.display == Display::Flex).then(|| text.0.clone())
    };
    let offered = prompt(&mut app).expect("someone is near");
    assert!(offered.starts_with("E: talk to "), "{offered}");
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(TALK_KEY);
    app.update();
    let sent = app.world_mut().resource_mut::<Messages<GameCommand>>();
    let sent: Vec<_> = sent.iter_current_update_messages().cloned().collect();
    let [GameCommand(Command::Interact { person })] = sent[..] else {
        panic!("{sent:?}");
    };
    let name = &world.person(person).unwrap().name;
    assert!(offered.ends_with(name.as_str()), "{offered}, not {name}");

    // They turn to the party, and nobody else is offered meanwhile.
    app.world_mut().resource_mut::<GameWorld>().0.conversation = Some(person);
    app.update();
    app.update();
    assert_eq!(prompt(&mut app), None);
    let (_, them) = models(&mut app)
        .into_iter()
        .find(|m| m.0 == person)
        .unwrap();
    let party = one::<super::party_model::PartyModel, Transform>(&mut app);
    let to_party = (party.translation - them.translation).with_y(0.0);
    let faces = them.rotation * Vec3::NEG_Z;
    assert!(faces.dot(to_party.normalize()) > 0.99, "{faces} {to_party}");

    app.world_mut().resource_mut::<GameWorld>().0.conversation = None;
    app.world_mut().resource_mut::<StrategyView>().manual_open = true;
    app.world_mut().resource_mut::<ActiveBubble>().0 = None;
    app.update();
    assert!(models(&mut app).is_empty());
}

/// The near terrain streams in around the party when a world is
/// loaded: every chunk of the 7 × 7 around the focus is drawn, from
/// background tasks, with every far level round it, and the camera
/// looks at the focus.
#[test]
fn the_near_terrain_streams_in_around_the_party() {
    use super::ground::{cell_position, GroundOrigin, ViewFocus};
    use super::rig::{ORBIT_DISTANCE, SHOULDER_OFFSET};
    use super::stream::{ring, VIEW_RADIUS};
    use crate::game::testing::first_leg;
    use crate::InsertWorld;

    let mut app = view3d_app(1920, 1080);
    app.insert_world(first_leg());
    let drawn = stream_in(&mut app);
    let focus = app.world().resource::<ViewFocus>().clone();
    for coord in ring(focus.cell.chunk(), VIEW_RADIUS) {
        assert!(
            drawn.contains(&coord),
            "chunk ({}, {}) is drawn",
            coord.x,
            coord.y
        );
    }
    app.update();
    let origin = *app.world().resource::<GroundOrigin>();
    let camera = one::<WorldCamera, Transform>(&mut app);
    let feet = cell_position(focus.cell, 0.0, origin);
    // The default third-person orbit: south of the party, at most 4 m
    // and a shoulder away across the ground, looking north and down.
    let across = Vec2::new(camera.translation.x - feet.x, camera.translation.z - feet.z);
    assert!(across.length() <= ORBIT_DISTANCE + SHOULDER_OFFSET + 0.01);
    assert!(across.y > 0.0, "the camera is south of the party");
    let forward = camera.rotation * Vec3::NEG_Z;
    assert!(forward.z < 0.0 && forward.y < 0.0, "{forward:?}");
}
