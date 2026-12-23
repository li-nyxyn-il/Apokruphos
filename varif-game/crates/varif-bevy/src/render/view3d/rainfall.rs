//! Rain and snow (implementation plan of 21 Dec 2026, step H2): drops and
//! flakes near the camera, from the visual weather.
//!
//! - **Which sky.** Rain falls in rain and harder in a storm, snow in snow,
//!   nothing in the rest ([`shower`]). At most [`MAX_DROPS`] are ever drawn.
//! - **Where.** They fill a box ahead of the camera, each from its number
//!   alone ([`drop_at`]). The box wraps, so a drop that leaves one side comes
//!   in at the other: they stay put in the world as the camera moves, and
//!   the box divides a chunk, so they do too when the view's origin moves.
//! - **How they fall.** By real time, as the flames flicker, leaning with the
//!   hour's wind ([`falling`]).
//! - **What lights them.** The sky's own light, so they are dark at night but
//!   near a lantern or a fire.
//!
//! They are drawn into the EFFECTS target after its volumes, tested against
//! the surface depth. Nothing here writes to the world (D4).

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::schedule::{Core3d, Core3dSystems};
use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::binding_types::{texture_2d, uniform_buffer};
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendState,
    CachedRenderPipelineId, ColorTargetState, ColorWrites, FragmentState, LoadOp, Operations,
    PipelineCache, RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor,
    ShaderStages, ShaderType, StoreOp, TextureSampleType, UniformBuffer, VertexState,
};
use bevy::render::renderer::{RenderContext, ViewQuery};
use bevy::render::view::ExtractedView;
use bevy::render::{RenderApp, RenderStartup};
use std::path::{Path, PathBuf};
use varif_core::{SkyState, Weather};

use super::effects::EffectsStep;
use super::id_pass::PixelVistaSurfacePass;
use super::lighting::{linear, LightLook, LightingState};
use super::local_lights::LocalLights;
use super::params::PassInputs;
use super::sky_light::SkyLight;
use super::strategy::StrategyView;
use super::surface::hash_u32;
use super::targets::EFFECTS_FORMAT;
use crate::game::Mode;
use crate::render::palette::Palette;

/// Embedded path for the rain and snow shader.
pub const RAIN_SHADER_PATH: &str = "varif_bevy/view3d/rainfall.wesl";

/// The rain and snow shader source.
pub const RAIN_SHADER_SOURCE: &str = include_str!("rainfall.wesl");

/// The most drops or flakes drawn at once. PLACEHOLDER.
pub const MAX_DROPS: u32 = 6_000;

/// The box they fall in, in metres. Its sides divide a chunk's. PLACEHOLDER.
pub const RAIN_BOX: Vec3 = Vec3::new(32.0, 24.0, 32.0);

/// How far ahead of the camera the box's middle is, in metres. PLACEHOLDER.
pub const RAIN_AHEAD: f32 = 12.0;

/// How far off they begin to thin out and are gone, in metres. PLACEHOLDER.
pub const RAIN_FADE: [f32; 2] = [14.0, 26.0];

/// How far a flake sways either way, in metres, and the seconds it takes to
/// sway there and back. PLACEHOLDER.
pub const FLAKE_SWAY: f32 = 0.25;
pub const FLAKE_SWAY_SECONDS: f64 = 4.0;

/// How wide a flake is, in metres; never drawn under a pixel. PLACEHOLDER.
pub const FLAKE_SIZE: f32 = 0.045;

/// How much of the wind's speed the drops have near the ground. PLACEHOLDER.
pub const WIND_SHARE: f32 = 0.5;

/// Seconds of its fall a raindrop's streak shows. PLACEHOLDER.
pub const STREAK_SECONDS: f32 = 0.05;

/// The most lamps that light the drops: the party's own, then the nearest.
pub const MAX_RAIN_LAMPS: usize = 4;

/// What falls from a sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shower {
    pub snow: bool,
    /// How many drops or flakes are in the box.
    pub count: u32,
    /// How fast they fall, in metres a second.
    pub speed: f32,
    /// How much one covers what is behind it, 0 to 1.
    pub cover: f32,
    /// How bright they are beside the horizon's sky.
    pub bright: f32,
}

/// What falls from `sky`, if anything does. PLACEHOLDER numbers.
pub fn shower(sky: SkyState) -> Option<Shower> {
    let rain = Shower {
        snow: false,
        count: 3_000,
        speed: 9.0,
        cover: 0.35,
        bright: 1.3,
    };
    match sky {
        SkyState::Rain => Some(rain),
        SkyState::Storm => Some(Shower {
            count: MAX_DROPS,
            speed: 11.0,
            cover: 0.45,
            ..rain
        }),
        SkyState::Snow => Some(Shower {
            snow: true,
            count: MAX_DROPS,
            speed: 1.2,
            cover: 1.0,
            bright: 2.4,
        }),
        SkyState::Clear | SkyState::Haze | SkyState::Overcast | SkyState::Fog => None,
    }
}

/// How the drops of `shower` move in `weather`'s wind, in metres a second
/// (x east, y up, z south).
pub fn falling(shower: Shower, weather: Weather) -> Vec3 {
    // Metres a second from the Beaufort scale.
    let wind = 0.836 * f32::from(weather.wind_force).powf(1.5) * WIND_SHARE;
    // It blows toward the opposite of where it comes from.
    let toward = (f32::from(weather.wind_from_deg) + 180.0).to_radians();
    Vec3::new(toward.sin() * wind, -shower.speed, -toward.cos() * wind)
}

/// The rain or snow drawn this frame, in the view's floating-origin metres.
#[derive(Resource, ExtractResource, Clone, Debug, Default, PartialEq)]
#[extract_app(bevy::render::RenderApp)]
pub struct Rainfall {
    /// `None` when nothing falls.
    pub shower: Option<Shower>,
    /// How far the drops have fallen, less whole boxes, in metres.
    pub fallen: Vec3,
    /// Where the flakes are in their sway, in radians.
    pub sway: f32,
    /// From a drop to the tail of its streak, in metres.
    pub streak: Vec3,
    /// The drops' colour by the sky's light, linear.
    pub tone: Vec3,
    /// The lamps near enough to light them, each with its reach in metres.
    pub lamps: Vec<(Vec3, f32)>,
    /// The lamps' colour, linear.
    pub lamp_colour: Vec3,
}

impl Rainfall {
    /// What falls in `weather` after `seconds` of real time, in `look`'s
    /// light.
    pub fn of(weather: Weather, seconds: f64, look: &LightLook) -> Rainfall {
        let Some(shower) = shower(weather.sky) else {
            return Rainfall::default();
        };
        let speed = falling(shower, weather);
        let size = RAIN_BOX.as_dvec3();
        let level = look.sky_horizon.dot(Vec3::new(0.2126, 0.7152, 0.0722));
        let grey = look.sky_horizon.lerp(Vec3::splat(level), 0.6);
        Rainfall {
            shower: Some(shower),
            fallen: (speed.as_dvec3() * seconds).rem_euclid(size).as_vec3(),
            sway: ((seconds / FLAKE_SWAY_SECONDS).fract() * std::f64::consts::TAU) as f32,
            streak: if shower.snow {
                Vec3::ZERO
            } else {
                -speed * STREAK_SECONDS
            },
            tone: (grey * shower.bright).min(Vec3::ONE),
            ..default()
        }
    }
}

/// Works out this frame's [`Rainfall`]. The strategy map, the title screen
/// and the editor show none.
pub(crate) fn update_rainfall(
    sky: Option<Res<SkyLight>>,
    light: Res<LightingState>,
    lights: Res<LocalLights>,
    screen: (Option<Res<State<Mode>>>, Option<Res<StrategyView>>),
    time: Res<Time>,
    mut rainfall: ResMut<Rainfall>,
    mut lamp_colour: Local<Option<Vec3>>,
) {
    let (mode, strategy) = screen;
    let hidden = strategy.is_some_and(|s| s.active)
        || mode.is_some_and(|m| matches!(m.get(), Mode::Title | Mode::Editor));
    let weather = sky.filter(|_| !hidden).and_then(|sky| sky.weather);
    let mut wanted = weather.map_or_else(Rainfall::default, |weather| {
        Rainfall::of(weather, time.elapsed_secs_f64(), &light.look)
    });
    if wanted.shower.is_some() {
        wanted.lamps = lights
            .0
            .iter()
            .take(MAX_RAIN_LAMPS)
            .map(|lamp| (lamp.at, lamp.key.kind.reach()))
            .collect();
        wanted.lamp_colour = *lamp_colour.get_or_insert_with(lamp_gold);
    }
    rainfall.set_if_neq(wanted);
}

/// The palette's lamp colour, linear.
fn lamp_gold() -> Vec3 {
    Palette::bundled()
        .swatches
        .iter()
        .find(|s| s.name == "Lamp Gold")
        .map_or(Vec3::ONE, |s| linear(s.rgb))
}

/// The low corner of the drops' box for a camera at `eye` looking along
/// `forward`.
pub fn box_corner(eye: Vec3, forward: Vec3) -> Vec3 {
    eye + forward * RAIN_AHEAD - RAIN_BOX * 0.5
}

/// Where drop `i` is in the box at `corner` once all have `fallen` so far,
/// before a flake's sway: `drop_at` in `rainfall.wesl`.
pub fn drop_at(i: u32, corner: Vec3, fallen: Vec3) -> Vec3 {
    let unit = |v: u32| (hash_u32(v) & 0xffff) as f32 / 65_536.0;
    let home = Vec3::new(unit(i * 4 + 1), unit(i * 4 + 2), unit(i * 4 + 3));
    corner + (home + (fallen - corner) / RAIN_BOX).fract_gl() * RAIN_BOX
}

/// The uniform `rainfall.wesl` reads.
#[derive(Clone, Copy, Debug, ShaderType)]
pub struct RainUniform {
    pub clip_from_world: Mat4,
    pub eye: Vec4,
    pub corner: Vec4,
    /// w: the flakes' sway.
    pub fallen: Vec4,
    /// w: how much a drop covers.
    pub streak: Vec4,
    pub tone: Vec4,
    /// w: how far the lamp reaches.
    pub lamps: [Vec4; MAX_RAIN_LAMPS],
    pub lamp_colour: Vec4,
    pub lamp_count: u32,
    pub snow: u32,
}

impl RainUniform {
    /// `shower` of `rain` for a camera at `world_from_view`.
    pub fn new(
        rain: &Rainfall,
        shower: Shower,
        clip_from_view: Mat4,
        world_from_view: Mat4,
    ) -> Self {
        let eye = world_from_view.w_axis.truncate();
        let forward = -world_from_view.z_axis.truncate().normalize_or_zero();
        let mut lamps = [Vec4::ZERO; MAX_RAIN_LAMPS];
        for (slot, (at, reach)) in lamps.iter_mut().zip(&rain.lamps) {
            *slot = at.extend(*reach);
        }
        Self {
            clip_from_world: clip_from_view * world_from_view.inverse(),
            eye: eye.extend(1.0),
            corner: box_corner(eye, forward).extend(0.0),
            fallen: rain.fallen.extend(rain.sway),
            streak: rain.streak.extend(shower.cover),
            tone: rain.tone.extend(1.0),
            lamps,
            lamp_colour: rain.lamp_colour.extend(1.0),
            lamp_count: rain.lamps.len().min(MAX_RAIN_LAMPS) as u32,
            snow: u32::from(shower.snow),
        }
    }
}

/// Registers the shader, the resource and the pass (no pass in headless
/// tests without `RenderApp`).
pub(crate) fn build_rainfall(app: &mut App) {
    app.world_mut()
        .resource_mut::<EmbeddedAssetRegistry>()
        .insert_asset(
            PathBuf::new(),
            Path::new(RAIN_SHADER_PATH),
            RAIN_SHADER_SOURCE.as_bytes(),
        );
    app.init_resource::<Rainfall>()
        .add_plugins(ExtractResourcePlugin::<Rainfall>::default());
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .add_systems(RenderStartup, init_rain_pipeline)
        .add_systems(
            Core3d,
            rain_pass
                .in_set(Core3dSystems::PostProcess)
                .after(EffectsStep::Volumes)
                .before(EffectsStep::Composite),
        );
}

#[derive(Resource)]
struct RainPipeline {
    layout: BindGroupLayoutDescriptor,
    pipeline: CachedRenderPipelineId,
}

fn init_rain_pipeline(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    pipeline_cache: Res<PipelineCache>,
) {
    let shader: Handle<Shader> = asset_server.load(format!("embedded://{RAIN_SHADER_PATH}"));
    let layout = BindGroupLayoutDescriptor::new(
        "pixel_vista_rain_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::VERTEX_FRAGMENT,
            (
                uniform_buffer::<RainUniform>(false),
                texture_2d(TextureSampleType::Depth),
            ),
        ),
    );
    let pipeline = pipeline_cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("pixel_vista_rain_pipeline".into()),
        layout: vec![layout.clone()],
        vertex: VertexState {
            shader: shader.clone(),
            entry_point: Some("rain_vertex".into()),
            ..default()
        },
        fragment: Some(FragmentState {
            shader,
            entry_point: Some("rain_fragment".into()),
            targets: vec![Some(ColorTargetState {
                format: EFFECTS_FORMAT,
                blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: ColorWrites::ALL,
            })],
            ..default()
        }),
        ..default()
    });
    commands.insert_resource(RainPipeline { layout, pipeline });
}

/// Draws the drops over the effects.
fn rain_pass(
    view: ViewQuery<(&ExtractedView, &ViewPrepassTextures), With<PixelVistaSurfacePass>>,
    pass: PassInputs,
    rain: Option<Res<Rainfall>>,
    pipeline: Option<Res<RainPipeline>>,
    mut ctx: RenderContext,
) {
    let (view, prepass) = view.into_inner();
    let (Some(targets), Some(rain), Some(ours)) = (pass.targets, rain, pipeline) else {
        return;
    };
    let Some(shower) = rain.shower else {
        return;
    };
    let (Some(pipeline), Some(depth), Some(effects)) = (
        pass.pipeline_cache.get_render_pipeline(ours.pipeline),
        prepass.depth_only_view(),
        pass.gpu_images.get(&targets.effects),
    ) else {
        return;
    };
    let mut uniform = UniformBuffer::from(RainUniform::new(
        &rain,
        shower,
        view.clip_from_view,
        view.world_from_view.to_matrix(),
    ));
    uniform.write_buffer(ctx.render_device(), &pass.render_queue);
    let Some(uniform) = uniform.binding() else {
        return;
    };
    let bind_group = ctx.render_device().create_bind_group(
        "pixel_vista_rain_bind_group",
        &pass.pipeline_cache.get_bind_group_layout(&ours.layout),
        &BindGroupEntries::sequential((uniform, depth)),
    );
    let mut draw = ctx
        .command_encoder()
        .begin_render_pass(&RenderPassDescriptor {
            label: Some("pixel_vista_rain_pass"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &effects.texture_view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Load,
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    draw.set_pipeline(pipeline);
    draw.set_bind_group(0, &bind_group, &[]);
    draw.draw(0..shower.count.min(MAX_DROPS) * 6, 0..1);
}

#[cfg(test)]
mod tests {
    use super::super::lighting::LightingKeys;
    use super::super::terrain::CHUNK_METRES;
    use super::super::tests::{validate_wgsl, view3d_app};
    use super::*;
    use crate::game::GameWorld;

    fn weather(sky: SkyState, wind_from_deg: u16, wind_force: u8) -> Weather {
        Weather {
            sky,
            wind_from_deg,
            wind_force,
            visibility: sky.visibility(),
        }
    }

    fn day() -> LightLook {
        LightingState::clear_day(&LightingKeys::default().0).look
    }

    #[test]
    fn rain_and_snow_fall_only_from_their_own_skies() {
        for sky in SkyState::ALL {
            let falls = shower(sky);
            let wet = matches!(sky, SkyState::Rain | SkyState::Storm | SkyState::Snow);
            assert_eq!(falls.is_some(), wet, "{sky:?}");
            assert_eq!(falls.is_some_and(|s| s.snow), sky == SkyState::Snow);
            assert!(falls.is_none_or(|s| s.count <= MAX_DROPS));
            let drawn = Rainfall::of(weather(sky, 270, 3), 5.0, &day());
            assert_eq!(drawn.shower, falls);
        }
        let [rain, storm] = [SkyState::Rain, SkyState::Storm].map(|s| shower(s).unwrap());
        assert!(storm.count > rain.count && storm.speed > rain.speed);
    }

    /// Drops fall and lean downwind, more in a stronger wind; the streak
    /// trails behind.
    #[test]
    fn they_fall_with_the_wind() {
        let rain = shower(SkyState::Rain).unwrap();
        let west = falling(rain, weather(SkyState::Rain, 270, 4));
        assert!(
            west.x > 1.0 && west.z.abs() < 1e-3 && west.y < 0.0,
            "{west}"
        );
        let north = falling(rain, weather(SkyState::Rain, 0, 4));
        assert!(north.z > 1.0, "a north wind blows south: {north}");
        assert!(falling(rain, weather(SkyState::Rain, 270, 6)).x > west.x);
        let calm = falling(rain, weather(SkyState::Rain, 270, 0));
        assert_eq!((calm.x, calm.y), (0.0, -rain.speed));
        let drawn = Rainfall::of(weather(SkyState::Rain, 270, 4), 5.0, &day());
        assert!(drawn.streak.dot(west) < 0.0);
    }

    /// As the camera moves, a drop stays where it is in the world until it
    /// leaves the box, and every drop is always in the box.
    #[test]
    fn the_drops_stay_put_as_the_camera_moves() {
        let fallen = Vec3::new(3.0, 7.0, 11.0);
        let corner = box_corner(Vec3::new(40.0, 12.0, -9.0), Vec3::NEG_Z);
        let moved = corner + Vec3::new(1.5, 0.25, -0.5);
        let mut stayed = 0;
        for i in 0..2_000 {
            let (a, b) = (drop_at(i, corner, fallen), drop_at(i, moved, fallen));
            for (p, low) in [(a, corner), (b, moved)] {
                let high = low + RAIN_BOX;
                assert!(p.cmpge(low - 1e-3).all() && p.cmple(high + 1e-3).all());
            }
            stayed += usize::from(a.distance(b) < 1e-2);
        }
        assert!(stayed > 1_700, "{stayed}");
    }

    /// The view's origin moves by whole chunks, which are whole boxes, so
    /// the drops do not jump.
    #[test]
    fn moving_the_origin_moves_no_drop() {
        for side in [RAIN_BOX.x, RAIN_BOX.z] {
            assert_eq!(CHUNK_METRES % side, 0.0);
        }
        let corner = Vec3::new(5.0, 3.0, -8.0);
        let shift = Vec3::new(CHUNK_METRES, 0.0, -2.0 * CHUNK_METRES);
        for i in 0..200 {
            let a = drop_at(i, corner, Vec3::ZERO) + shift;
            let b = drop_at(i, corner + shift, Vec3::ZERO);
            let gap = ((a - b).abs() + 0.5).rem_euclid(RAIN_BOX) - 0.5;
            assert!(gap.length() < 1e-2, "{a} {b}");
        }
    }

    /// Hours in, the drops still fall by the frame's own time.
    #[test]
    fn they_fall_smoothly_for_hours() {
        let at = |seconds| Rainfall::of(weather(SkyState::Rain, 270, 0), seconds, &day()).fallen;
        let (a, b) = (at(36_000.0), at(36_000.01));
        let fell = (a.y - b.y).rem_euclid(RAIN_BOX.y);
        assert!((fell - 0.09).abs() < 1e-3, "{fell}");
    }

    /// At night the sky gives them almost no light.
    #[test]
    fn they_are_dark_at_night() {
        let night = LightLook::of(LightingKeys::default().0.key(varif_core::TimeKey::Night));
        let snow = weather(SkyState::Snow, 0, 1);
        let [by_day, by_night] = [day(), night.under_cloud()]
            .map(|look| Rainfall::of(snow, 1.0, &look).tone.max_element());
        assert!(by_day > 0.4 && by_night < 0.1, "{by_day} {by_night}");
    }

    /// It rains in the 3D view, but not on the title screen or the map.
    #[test]
    fn the_map_and_the_title_show_no_rain() {
        let mut world = crate::load_built_in_world().unwrap();
        world.weather_override = Some(SkyState::Rain);
        let mut app = view3d_app(1280, 720);
        app.insert_resource(GameWorld(world));
        app.update();
        assert!(app.world().resource::<Rainfall>().shower.is_some());
        app.insert_resource(State::new(Mode::Title));
        app.update();
        assert_eq!(*app.world().resource::<Rainfall>(), Rainfall::default());
        // Out of the title with the party not on the ground, the map opens.
        app.insert_resource(State::new(Mode::Strategic));
        app.update();
        assert!(app.world().resource::<StrategyView>().active);
        assert_eq!(*app.world().resource::<Rainfall>(), Rainfall::default());
    }

    #[test]
    fn the_rain_shader_validates_and_has_the_numbers_here() {
        use bevy::shader::{Shader, ShaderCache, ShaderCacheSource};
        let mut cache: ShaderCache<String, ()> =
            ShaderCache::new((), |_, source, _| match source {
                ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
                ShaderCacheSource::SpirV(_) => Ok(String::new()),
            });
        let id = AssetId::from(bevy::asset::uuid::Uuid::from_u128(41));
        cache.set_shader(id, Shader::from_wesl(RAIN_SHADER_SOURCE, RAIN_SHADER_PATH));
        let wgsl = cache.get(0, id, &[]).expect("rainfall.wesl compiles");
        validate_wgsl(&wgsl);
        let Vec3 { x, y, z } = RAIN_BOX;
        for line in [
            format!("BOX: vec3<f32> = vec3<f32>({x:?}, {y:?}, {z:?});"),
            format!("FADE_FROM: f32 = {:?};", RAIN_FADE[0]),
            format!("FADE_TO: f32 = {:?};", RAIN_FADE[1]),
            format!("SWAY: f32 = {FLAKE_SWAY:?};"),
            format!("FLAKE: f32 = {FLAKE_SIZE:?};"),
            format!("lamps: array<vec4<f32>, {MAX_RAIN_LAMPS}>"),
            format!("min(rain.lamp_count, {MAX_RAIN_LAMPS}u)"),
        ] {
            assert!(RAIN_SHADER_SOURCE.contains(&line), "{line}");
        }
    }
}
