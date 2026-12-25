//! The 3D view (Pixel Vista spec, roadmap steps 43 onward).
//!
//! Step 43 gives it its canvas (spec §1.2 and §1.3): a perspective world
//! camera drawing a 640 × 360 canvas with a 2 px guard band and no MSAA, shown at a whole-number scale by the shared
//! [`CanvasFit`](crate::render::camera::CanvasFit). Beside the canvas,
//! which is the SURFACE target, it makes the ID and EFFECTS targets
//! ([`targets`]) that later steps draw into.
//!
//! Step 44 puts the near terrain on it ([`ground`]): the chunks the core
//! generates for the game's seed, meshed ([`terrain`]) and streamed in a
//! 7 × 7 ring around the view's focus on background tasks ([`stream`]).
//! Step 45 rings it with the far terrain ([`far`]): six coarser levels
//! out to about 16 km, from the core's coarse ground height.
//!
//! Step 46 gives surfaces their look ([`surface`], [`id_pass`], [`post`]):
//! world-anchored palette texels, an `R16Uint` surface ID pass, and outlines
//! on characters and props. The Lighting System Spec's step A2 lights them
//! with Bevy's own lights in HDR ([`lighting`]).
//!
//! Step 47 gives it its camera rig ([`rig`]): third person orbiting at a
//! locked 60°, first person at the player's own width
//! ([`crate::settings`]), collision with the ground, and
//! translation snapped to the pixel lattice with the rest made up by
//! sliding the canvas inside its guard.
//!
//! Step 48 adds effects and the composite ([`effects`]): the sky dome,
//! distance haze, low fog and a fire drawn into the EFFECTS target, and
//! a composite after the outlines that lays them over the surfaces, every
//! colour bound to a palette ramp (D19).
//!
//! The playtest of 16 Dec adds mouse look and the game's own cursor
//! ([`look`]): click the world to look round with the mouse, Esc or C for
//! the cursor.
//!
//! The creatures around the party stand in it as capsules ([`mob_model`]),
//! and the dead and their graves lie where they were left ([`dead`]).
//! A camp's tents, wagons, animals and fires stand where it was pitched, or
//! its outline where it could be ([`camp`]).
//! The people of a town walk about it as capsules the player can talk to
//! ([`townsfolk`]).
//! The party stands in the view as a placeholder capsule ([`party_model`]),
//! seen from the third-person camera, until the humanoid (step 49).
//!
//! Plants and the other scattered props stand on the near terrain as
//! placeholder shapes ([`plants`]).
//!
//! `cargo bevy -- --capture <folder>` measures it all ([`capture`]).
//!
//! In first person the view turns to whoever is speaking ([`talk`]).
//!
//! Step 61 adds small life ([`small_life`]): chimney smoke at meal hours,
//! leaning with the visual weather's wind, and glints on the water, both
//! read-only views of the world.

pub mod camp;
#[cfg(not(target_arch = "wasm32"))]
pub mod capture;
pub mod clouds;
pub mod compass;
pub mod constellations;
pub mod dead;
pub mod effects;
pub mod far;
pub mod ground;
pub mod id_pass;
pub mod lighting;
pub mod local_lights;
pub mod look;
pub mod mob_model;
pub(crate) mod params;
pub mod party_model;
pub mod plants;
pub mod post;
pub mod rainfall;
pub mod rig;
pub mod road_band;
pub mod sky_light;
pub mod small_life;
pub mod star_chart;
pub mod star_pass;
pub mod stargaze;
pub mod strategy;
pub mod stream;
pub mod surface;
pub mod tactical;
pub mod talk;
pub mod targets;
pub mod terrain;
pub mod terrain_textures;
pub mod town_kit;
pub mod townsfolk;

use bevy::light::PointLightShadowMap;
use bevy::pbr::MaterialPlugin;
use bevy::prelude::*;
use bevy::render::extract_component::ExtractComponentPlugin;
use bevy::render::extract_resource::ExtractResourcePlugin;

use crate::game::travel::SelectedPlace;
use crate::game::{GameSet, WorldGeneration};
use crate::input::PointerGesture;
use crate::render::camera::{
    shift_canvas, spawn_canvas, CanvasGuard, CanvasSize, WorldCamera, WorldCameraKind,
};
use crate::render::stargaze_page;
use crate::render::strategic::GameLayout;
use id_pass::PixelVistaSurfacePass;
use surface::{SurfaceLighting, SurfaceMaterial, SurfacePaletteGpu};
use targets::PixelVistaTargets;
use terrain_textures::SurfaceTexturesGpu;

/// The 3D view's shown canvas, in art pixels (spec §1.3, D6): whole-number
/// scales ×2 at 720p, ×3 at 1080p, ×4 at 1440p and ×6 at 4K.
pub const CANVAS_3D: UVec2 = UVec2::new(640, 360);

/// Art pixels drawn beyond each edge of the 3D canvas and never shown, for
/// the camera's sub-pixel offset (spec §3.3, [`rig`]).
pub const GUARD_3D: u32 = 2;

/// Draws the world in 3D: the canvas, its targets, near and far terrain,
/// Bevy-lit palette surfaces, ID pass, outline pass, effects composite, small life, and orthographic strategy view.
pub struct View3dPlugin;

impl Plugin for View3dPlugin {
    fn build(&self, app: &mut App) {
        surface::embed_surface_shader(app);

        app.insert_resource(CanvasSize(CANVAS_3D))
            .insert_resource(CanvasGuard(GUARD_3D))
            .insert_resource(WorldCameraKind::Perspective)
            .init_resource::<WorldGeneration>()
            .init_resource::<SurfaceLighting>()
            .init_resource::<surface::SurfaceFinishes>()
            .init_resource::<lighting::LightingKeys>()
            .init_resource::<lighting::LightingState>()
            .init_resource::<lighting::ToneCurve>()
            .init_resource::<lighting::LightingDebug>()
            .init_resource::<local_lights::LocalLights>()
            .init_resource::<clouds::Clouds>()
            .insert_resource(PointLightShadowMap {
                size: local_lights::LOCAL_SHADOW_SIZE,
            })
            .init_resource::<rig::CameraRig>()
            .init_resource::<talk::TalkFrame>()
            .init_resource::<crate::settings::Settings>()
            .init_resource::<tactical::TacticalView>()
            .init_resource::<strategy::StrategyView>()
            .init_resource::<strategy::StrategyTerrainState>()
            .init_resource::<strategy::StrategyOverlayState>()
            .init_resource::<GameLayout>()
            .init_resource::<SelectedPlace>()
            .add_message::<PointerGesture>()
            .add_message::<crate::game::travel::HudAction>()
            .add_plugins((
                MaterialPlugin::<SurfaceMaterial>::default(),
                ExtractResourcePlugin::<PixelVistaTargets>::default(),
                ExtractResourcePlugin::<SurfacePaletteGpu>::default(),
                ExtractResourcePlugin::<SurfaceTexturesGpu>::default(),
                ExtractResourcePlugin::<SurfaceLighting>::default(),
                ExtractResourcePlugin::<lighting::LightingDebug>::default(),
                ExtractResourcePlugin::<effects::EffectsFrame>::default(),
                ExtractComponentPlugin::<PixelVistaSurfacePass>::default(),
            ))
            .add_systems(
                Startup,
                (
                    targets::spawn_targets,
                    surface::init_palette_gpu,
                    terrain_textures::init_textures_gpu,
                    attach_surface_pass,
                    lighting::spawn_lights,
                )
                    .after(spawn_canvas),
            )
            .add_systems(
                Update,
                (
                    (
                        strategy::sync_strategy_active,
                        ground::build_ground,
                        tactical::steer_tactical,
                        rig::steer_rig,
                        ground::walk_the_road,
                        ground::keep_origin_near,
                        (
                            sky_light::update_sky_light,
                            lighting::update_lighting_state,
                            clouds::drift_clouds,
                        )
                            .chain(),
                        small_life::update_small_life,
                        ground::stream_terrain,
                        plants::show_the_season,
                        far::stream_far_terrain,
                    )
                        .chain(),
                    (
                        strategy::build_strategy_overlays,
                        strategy::spawn_strategy_hud,
                        strategy::use_strategy_gestures,
                        strategy::sync_parchment_layer,
                        (
                            talk::frame_talk,
                            stargaze::follow_the_sky,
                            rig::place_camera,
                        )
                            .chain(),
                        (
                            party_model::place_party_model,
                            mob_model::draw_mobs,
                            townsfolk::draw_townsfolk,
                            dead::draw_the_dead,
                            camp::draw_the_camp,
                        )
                            .chain(),
                        tactical::draw_stand_ins,
                        strategy::place_strategy_camera,
                        (
                            strategy::update_strategy_3d_visuals,
                            strategy::mark_the_camp,
                        )
                            .chain(),
                        strategy::update_strategy_parchment_and_hud,
                        (lighting::fit_the_shadows, lighting::light_the_scene).chain(),
                        (
                            local_lights::choose_local_lights,
                            local_lights::light_local_lights,
                        )
                            .chain(),
                        surface::sync_surface_uniform,
                        effects::place_effects_scene,
                        (
                            effects::update_effects_frame,
                            rainfall::update_rainfall,
                            constellations::update_night_layout,
                            star_chart::aim_the_chart,
                            star_pass::update_stars,
                            (
                                stargaze_page::frame_the_sky,
                                stargaze_page::name_the_figures,
                                stargaze_page::tell_of_the_picked,
                            )
                                .chain(),
                        )
                            .chain(),
                    )
                        .chain(),
                )
                    .chain()
                    .in_set(GameSet::Presentation)
                    .after(crate::game::playback::play)
                    .before(shift_canvas),
            )
            .add_systems(
                Update,
                tactical::pick_on_ground
                    .in_set(GameSet::Input)
                    .after(crate::input::read_pointer)
                    .run_if(resource_exists::<crate::game::GameWorld>)
                    .run_if(resource_exists::<crate::render::fight::FightScreen>)
                    .run_if(resource_exists::<crate::render::fight::PlanBook>),
            );
        #[cfg(not(target_arch = "wasm32"))]
        app.add_systems(
            Update,
            crate::render::strategic::watch_layout_file
                .run_if(resource_exists::<crate::render::strategic::LayoutFile>)
                .before(GameSet::Presentation),
        );

        look::build_look(app);
        stargaze::build_stargaze(app);
        star_chart::build_star_chart(app);
        stargaze_page::build_stargaze_page(app);
        compass::build_compass(app);
        townsfolk::build_talking(app);
        id_pass::build_id_pass(app);
        post::build_post_pass(app);
        effects::build_effects_passes(app);
        rainfall::build_rainfall(app);
        star_pass::build_star_pass(app);
    }
}

/// Marks the 3D world camera so the surface ID and outline passes run on it.
fn attach_surface_pass(mut commands: Commands, cameras: Query<Entity, With<WorldCamera>>) {
    for entity in &cameras {
        commands.entity(entity).insert(PixelVistaSurfacePass);
    }
}

#[cfg(test)]
pub(crate) mod tests {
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

        // Low fog lies round them in foggy weather, and in no other.
        for sky in varif_core::SkyState::ALL {
            let mut game = app.world_mut().resource_mut::<crate::game::GameWorld>();
            game.0.weather_override = Some(sky);
            app.update();
            app.update();
            let fog = app.world().resource::<super::effects::EffectsFrame>().fog;
            let is_round_them =
                fog.is_some_and(|(lo, hi, _)| lo.cmplt(feet).all() && hi.cmpgt(feet).all());
            let is_foggy = sky == varif_core::SkyState::Fog;
            assert_eq!(
                (fog.is_some(), is_round_them),
                (is_foggy, is_foggy),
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
        let them = one::<super::townsfolk::Townsperson, Transform>(&mut app);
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
            let (drawn, people) = (models(app), people(app));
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
}
