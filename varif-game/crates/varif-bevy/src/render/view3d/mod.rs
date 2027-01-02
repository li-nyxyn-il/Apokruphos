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
//! distance haze and a fire drawn into the EFFECTS target, and
//! a composite after the outlines that lays them over the surfaces, every
//! colour bound to a palette ramp (D19).
//!
//! Fog, clouds and rain are volumes ([`volumes`]): marched through at half the
//! canvas's size, laid on its pixels, and shaded there by the composite.
//!
//! The playtest of 16 Dec adds mouse look and the game's own cursor
//! ([`look`]): click the world to look round with the mouse, Esc or C for
//! the cursor.
//!
//! The creatures around the party stand in it ([`mob_model`]), and the great
//! herds and the birds about it ([`fauna`]),
//! and the dead and their graves lie where they were left ([`dead`]). The
//! leaguestones stand by the roads and on the peaks ([`leaguestones`]).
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

pub mod arms;
pub mod camp;
#[cfg(not(target_arch = "wasm32"))]
pub mod capture;
pub mod clouds;
pub mod company;
pub mod compass;
pub mod constellations;
pub mod dead;
pub mod effects;
pub mod far;
pub mod fauna;
pub mod fight_tags;
pub mod forage;
pub mod ground;
pub mod id_pass;
pub mod leaguestones;
pub mod lighting;
pub mod local_lights;
pub mod look;
pub mod meadow;
pub(crate) mod mind;
pub mod mob_model;
pub mod models;
pub(crate) mod mounts;
pub mod orders;
pub(crate) mod params;
pub mod party_model;
pub mod plants;
pub mod post;
pub mod rainfall;
pub mod reach;
pub mod rig;
pub mod road_band;
pub mod sighting;
pub mod skirmish;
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
pub mod time_lapse;
pub mod town_kit;
pub mod town_labels;
pub mod townsfolk;
pub mod volumes;
pub mod woods;

use bevy::light::PointLightShadowMap;
use bevy::pbr::MaterialPlugin;
use bevy::prelude::*;
use bevy::render::extract_component::ExtractComponentPlugin;
use bevy::render::extract_resource::ExtractResourcePlugin;

use crate::game::marks::SelectedPin;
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
            .init_resource::<surface::WaterSeen>()
            .init_resource::<surface::SurfaceFinishes>()
            .init_resource::<models::ModelList>()
            .init_resource::<models::ModelShown>()
            .init_resource::<lighting::LightingKeys>()
            .init_resource::<lighting::LightingState>()
            .init_resource::<lighting::ToneCurve>()
            .init_resource::<lighting::LightingDebug>()
            .init_resource::<lighting::MoonShown>()
            .init_resource::<local_lights::LocalLights>()
            .init_resource::<clouds::Clouds>()
            .insert_resource(PointLightShadowMap {
                size: local_lights::LOCAL_SHADOW_SIZE,
            })
            .init_resource::<rig::CameraRig>()
            .init_resource::<talk::TalkFrame>()
            .init_resource::<crate::settings::Settings>()
            .init_resource::<tactical::TacticalView>()
            .init_resource::<skirmish::FreeCamera>()
            .add_systems(Startup, skirmish::spawn_the_mark)
            .init_resource::<strategy::StrategyView>()
            .init_resource::<strategy::StrategyTerrainState>()
            .init_resource::<strategy::StrategyOverlayState>()
            .init_resource::<strategy::HeldMap>()
            .init_resource::<strategy::MapRoute>()
            .init_resource::<GameLayout>()
            .init_resource::<SelectedPlace>()
            .init_resource::<SelectedPin>()
            .init_resource::<time_lapse::TimeLapse>()
            .init_resource::<fauna::herds::Herds>()
            .init_resource::<fauna::birds::Birds>()
            .init_resource::<company::Travellers>()
            .add_message::<PointerGesture>()
            .add_message::<crate::game::travel::HudAction>()
            .add_plugins((
                MaterialPlugin::<SurfaceMaterial>::default(),
                ExtractResourcePlugin::<PixelVistaTargets>::default(),
                ExtractResourcePlugin::<SurfacePaletteGpu>::default(),
                ExtractResourcePlugin::<SurfaceTexturesGpu>::default(),
                ExtractResourcePlugin::<SurfaceLighting>::default(),
                ExtractResourcePlugin::<surface::WaterSeen>::default(),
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
                        (
                            strategy::drop_the_map,
                            time_lapse::carry_the_view,
                            strategy::sync_strategy_active,
                            strategy::move_the_sheet,
                        )
                            .chain(),
                        ground::build_ground,
                        (tactical::steer_tactical, skirmish::steer_free_camera).chain(),
                        (rig::steer_rig, skirmish::keep_on_the_locked).chain(),
                        (ground::walk_the_road, time_lapse::lead_the_focus).chain(),
                        ground::keep_origin_near,
                        (
                            sky_light::update_sky_light,
                            lighting::update_lighting_state,
                            clouds::drift_clouds,
                        )
                            .chain(),
                        small_life::update_small_life,
                        ground::stream_terrain,
                        (woods::stream_woods, woods::hide_the_near_woods).chain(),
                        plants::show_the_season,
                        (far::stream_far_terrain, time_lapse::hide_the_near_ground).chain(),
                    )
                        .chain(),
                    (
                        strategy::build_strategy_overlays,
                        strategy::spawn_strategy_hud,
                        strategy::use_strategy_gestures,
                        (strategy::sync_parchment_layer, strategy::ink_the_way).chain(),
                        (
                            talk::frame_talk,
                            stargaze::follow_the_sky,
                            rig::place_camera,
                        )
                            .chain(),
                        (
                            company::move_the_company,
                            party_model::place_party_model,
                            models::show_the_model,
                            mob_model::draw_mobs,
                            (fauna::herds::draw_herds, fauna::birds::draw_birds).chain(),
                            townsfolk::draw_townsfolk,
                            (dead::draw_the_dead, leaguestones::draw_leaguestones),
                            forage::draw_carcasses,
                            camp::draw_the_camp,
                        )
                            .chain(),
                        (
                            tactical::draw_stand_ins,
                            (skirmish::draw_the_fight, orders::draw_the_orders).chain(),
                            (
                                fight_tags::hang_the_tags,
                                fight_tags::mark_the_locked,
                                skirmish::draw_the_mark,
                            )
                                .chain(),
                        )
                            .chain(),
                        (strategy::place_strategy_camera, strategy::draw_the_sheet).chain(),
                        (
                            strategy::update_strategy_3d_visuals,
                            strategy::mark_the_camp,
                            strategy::draw_the_pins,
                        )
                            .chain(),
                        strategy::update_strategy_parchment_and_hud,
                        (lighting::fit_the_shadows, lighting::light_the_scene).chain(),
                        (
                            local_lights::choose_local_lights,
                            local_lights::light_local_lights,
                        )
                            .chain(),
                        (
                            surface::sync_surface_uniform,
                            meadow::blow_the_grass,
                            meadow::stream_the_grass,
                        )
                            .chain(),
                        effects::place_effects_scene,
                        (
                            volumes::move_the_air,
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
            )
            .add_systems(
                Update,
                orders::point_while_paused
                    .in_set(GameSet::Input)
                    .after(crate::input::read_pointer),
            );
        #[cfg(not(target_arch = "wasm32"))]
        app.add_systems(
            Update,
            crate::render::strategic::watch_layout_file
                .run_if(resource_exists::<crate::render::strategic::LayoutFile>)
                .before(GameSet::Presentation),
        );
        #[cfg(not(target_arch = "wasm32"))]
        app.init_resource::<models::ModelFiles>().add_systems(
            Update,
            models::fit_models
                .in_set(GameSet::Presentation)
                .after(models::show_the_model)
                .before(surface::sync_surface_uniform),
        );

        meadow::build_meadow(app);
        look::build_look(app);
        stargaze::build_stargaze(app);
        star_chart::build_star_chart(app);
        stargaze_page::build_stargaze_page(app);
        compass::build_compass(app);
        reach::build_reach(app);
        sighting::build_sighting(app);
        app.add_systems(Update, camp::offer_the_camp.in_set(reach::ReachSet::Offer));
        townsfolk::build_talking(app);
        town_labels::build_town_labels(app);
        forage::build_foraging(app);
        mounts::build_mounts(app);
        leaguestones::build_leaguestones(app);

        id_pass::build_id_pass(app);
        post::build_post_pass(app);
        effects::build_effects_passes(app);
        volumes::build_volumes(app);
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
pub(crate) mod tests;
