//! The lights on the pixel base (Lighting System Spec B1, step A2).
//!
//! Bevy's own lighting shades the world: one directional light for the sun,
//! or the moon by night, and a flat ambient light. The frame goes: lit
//! surfaces in HDR, outlines ([`super::post`]), effects and sky
//! ([`super::effects`]), bloom, then the tone curve.
//!
//! What the light looks like at each time of day comes from the lighting file
//! ([`LightingKeys`]). At each whole game minute [`LightingState`] blends its
//! keys by the sun's height and picks the one directional light: the sun
//! until the end of twilight, then the moon, or nothing with no moon up. That
//! light casts shadows to [`SHADOW_REACH`] (step A3), or less if the player has
//! set so ([`Shadows`]).
//!
//! Two switches, both on the dev menu: the [`ToneCurve`], and
//! [`LightingDebug::Albedo`], which shows the palette colours alone.

use bevy::camera::visibility::RenderLayers;
use bevy::camera::Exposure;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::ecs::system::SystemParam;
use bevy::light::{
    AmbientLight, CascadeShadowConfig, CascadeShadowConfigBuilder, DirectionalLight,
    DirectionalLightShadowMap, ShadowFilteringMethod,
};
use bevy::post_process::bloom::{Bloom, BloomCompositeMode, BloomPrefilter};
use bevy::prelude::*;
use bevy::render::extract_resource::ExtractResource;
use varif_core::{
    parse_lighting, KeyLight as Body, LightingFile, LightingKey, Moon, MoonMode, Rgb, Sun, TimeKey,
};

use super::sky_light::{clouded, dome_vector, SkyLight};
use super::strategy::StrategyView;
use super::surface::PLACEHOLDER_SUN_DIR;
use crate::render::camera::{WorldCamera, WORLD_LAYER};
use crate::settings::{Settings, Shadows};

/// The curve that brings the HDR frame into the screen's range.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToneCurve {
    #[default]
    TonyMcMapface,
    AgX,
    KhronosPbrNeutral,
}

impl ToneCurve {
    pub const ALL: [ToneCurve; 3] = [
        ToneCurve::TonyMcMapface,
        ToneCurve::AgX,
        ToneCurve::KhronosPbrNeutral,
    ];

    pub fn tonemapping(self) -> Tonemapping {
        match self {
            ToneCurve::TonyMcMapface => Tonemapping::TonyMcMapface,
            ToneCurve::AgX => Tonemapping::AgX,
            ToneCurve::KhronosPbrNeutral => Tonemapping::KhronosPbrNeutral,
        }
    }
}

/// What the view draws of its lighting.
#[derive(Resource, ExtractResource, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[extract_app(bevy::render::RenderApp)]
pub enum LightingDebug {
    /// Everything.
    #[default]
    Lit,
    /// The pixel base alone: no lights, outlines, effects, bloom or tone
    /// curve, so every pixel is a palette colour.
    Albedo,
}

impl LightingDebug {
    pub const ALL: [LightingDebug; 2] = [LightingDebug::Lit, LightingDebug::Albedo];
}

/// Which moon is drawn. Only the dev menu changes it, and it changes only
/// the disc, not the moon's light.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MoonShown(pub MoonMode);

/// The lighting file the view reads, built into the program. No region has a
/// file of its own yet.
pub const LIGHTING_RON: &str = include_str!("../../../../../../data/render/lighting/default.ron");

/// The lighting file, read.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct LightingKeys(pub LightingFile);

impl Default for LightingKeys {
    fn default() -> Self {
        LightingKeys(parse_lighting(LIGHTING_RON).expect("the built-in lighting file reads"))
    }
}

/// A colour in linear RGB.
pub fn linear(rgb: Rgb) -> Vec3 {
    let c = Color::srgb_u8(rgb[0], rgb[1], rgb[2]).to_linear();
    Vec3::new(c.red, c.green, c.blue)
}

/// The look of the light, the air and the sky: one key of the lighting file,
/// or a blend of two. Colours are linear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightLook {
    /// The sun's colour; at night, the moon's.
    pub light: Vec3,
    /// The sun's light, in lux: none from the night key, whose light is the
    /// moon's ([`moonlight`]).
    pub sunlight: f32,
    pub ambient: Vec3,
    /// In cd/m², multiplied by [`Self::ambient`]. This is all that reaches a
    /// face turned from the light.
    pub ambient_brightness: f32,
    pub exposure_ev100: f32,
    pub bloom: f32,
    /// The haze, the fog and the smoke.
    pub fog: Vec3,
    pub sky_zenith: Vec3,
    pub sky_horizon: Vec3,
}

impl LightLook {
    /// The look of one key.
    pub fn of(key: &LightingKey) -> LightLook {
        LightLook {
            light: linear(key.light_colour),
            sunlight: match key.key_light {
                Body::Sun => key.illuminance,
                Body::Moon => 0.0,
            },
            ambient: linear(key.ambient_colour),
            ambient_brightness: key.ambient_brightness,
            exposure_ev100: key.exposure_ev100,
            bloom: key.bloom,
            fog: linear(key.fog_colour),
            sky_zenith: linear(key.sky_zenith),
            sky_horizon: linear(key.sky_horizon),
        }
    }

    /// This look turned `t` of the way to `other`, 0 to 1.
    pub fn toward(&self, other: &LightLook, t: f32) -> LightLook {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        LightLook {
            light: self.light.lerp(other.light, t),
            sunlight: mix(self.sunlight, other.sunlight),
            ambient: self.ambient.lerp(other.ambient, t),
            ambient_brightness: mix(self.ambient_brightness, other.ambient_brightness),
            exposure_ev100: mix(self.exposure_ev100, other.exposure_ev100),
            bloom: mix(self.bloom, other.bloom),
            fog: self.fog.lerp(other.fog, t),
            sky_zenith: self.sky_zenith.lerp(other.sky_zenith, t),
            sky_horizon: self.sky_horizon.lerp(other.sky_horizon, t),
        }
    }

    /// The look with the sun at `elevation_mdeg`, before noon or after it.
    ///
    /// Night holds below its band's top and day above its band's foot. Dawn,
    /// dusk and golden hour each come to their full look at the middle of
    /// their band, and between those points the two neighbours blend, so no
    /// key gives way with a jump.
    pub fn at(file: &LightingFile, elevation_mdeg: i32, morning: bool) -> LightLook {
        let twilight = if morning {
            TimeKey::Dawn
        } else {
            TimeKey::Dusk
        };
        let (night, low, golden) = (
            file.night_below_mdeg,
            file.twilight_below_mdeg,
            file.golden_below_mdeg,
        );
        let points = [
            (night, TimeKey::Night),
            ((night + low) / 2, twilight),
            ((low + golden) / 2, TimeKey::Golden),
            (golden, TimeKey::Day),
        ];
        let look = |key| LightLook::of(file.key(key));
        if elevation_mdeg <= points[0].0 {
            return look(points[0].1);
        }
        for pair in points.windows(2) {
            let ((from, a), (to, b)) = (pair[0], pair[1]);
            if elevation_mdeg < to {
                let t = (elevation_mdeg - from) as f32 / (to - from) as f32;
                return look(a).toward(&look(b), t);
            }
        }
        look(TimeKey::Day)
    }

    /// This look under cloud, which scatters the sun: less light, more from
    /// all round, and a sky and air of one grey as bright as they were.
    /// PLACEHOLDER numbers.
    pub fn under_cloud(self) -> LightLook {
        let grey = |c: Vec3, share: f32| {
            let level = c.dot(Vec3::new(0.2126, 0.7152, 0.0722));
            c.lerp(Vec3::splat(level), share)
        };
        let sky = grey((self.sky_zenith + self.sky_horizon) / 2.0, 0.8);
        LightLook {
            light: grey(self.light, 0.8),
            sunlight: self.sunlight * 0.4,
            ambient: grey(self.ambient, 0.5),
            ambient_brightness: self.ambient_brightness * 1.6,
            fog: grey(self.fog, 0.5),
            sky_zenith: sky * 0.8,
            sky_horizon: sky,
            ..self
        }
    }
}

/// The share of the light on it that the ground gives back, as metal mirrors
/// it: between bare earth and dry grass as they are drawn. PLACEHOLDER.
const MIRRORED_GROUND: Vec3 = Vec3::new(0.42, 0.33, 0.18);

impl LightingState {
    /// What metal mirrors: the sky overhead, the sky at the horizon and the
    /// ground, as bright as they are drawn. The flat ambient light, which
    /// Bevy already gives metal, is taken off each, so they stand in for it.
    pub fn mirrored(&self) -> [Vec3; 3] {
        let look = &self.look;
        let exposure = Exposure {
            ev100: look.exposure_ev100,
        }
        .exposure();
        let ambient = look.ambient * look.ambient_brightness * exposure;
        let shining = self.illuminance * self.toward.y.max(0.0) * std::f32::consts::FRAC_1_PI;
        let ground = MIRRORED_GROUND * (look.light * shining * exposure + ambient);
        [look.sky_zenith, look.sky_horizon, ground].map(|colour| colour - ambient)
    }
}

/// How far below the horizon's end of twilight the sun is when the moon's
/// light is in full, in thousandths of a degree. PLACEHOLDER.
pub const MOON_HANDOVER_MDEG: i32 = 2_000;

/// How high the moon is when its light is in full. PLACEHOLDER.
pub const MOON_FULL_LIGHT_MDEG: i32 = 5_000;

/// How much of the moon's light cloud lets through. PLACEHOLDER.
pub const MOON_THROUGH_CLOUD: f32 = 0.25;

/// How far `x` is from `from` to `to`, kept to 0 to 1.
fn part(x: i32, from: i32, to: i32) -> f32 {
    ((x - from) as f32 / (to - from) as f32).clamp(0.0, 1.0)
}

/// The moon's light in lux: the night key's when it is full and well up,
/// less by the dark share of its face, and [`LightingFile::moonless_illuminance`]
/// with no moon up. It comes in as the sun's last light goes, so there is
/// never a jump, nor two lights at once.
pub fn moonlight(file: &LightingFile, sun: Sun, moon: Moon) -> f32 {
    let night = part(
        file.night_below_mdeg - sun.elevation_mdeg,
        0,
        MOON_HANDOVER_MDEG,
    );
    let up = part(moon.elevation_mdeg, 0, MOON_FULL_LIGHT_MDEG);
    let turn = moon.phase_permille as f32 / 1000.0 * std::f32::consts::TAU;
    let lit_face = (1.0 - turn.cos()) / 2.0;
    let full = file.key(TimeKey::Night).illuminance;
    let none = file.moonless_illuminance;
    (none + (full - none) * up * lit_face) * night
}

/// How the scene is lit, worked out afresh at each whole game minute.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct LightingState {
    pub look: LightLook,
    /// The one directional light, sun or moon, in lux: 0 on a night with no
    /// moon up.
    pub illuminance: f32,
    /// Toward the sun, or the moon.
    pub toward: Vec3,
    /// How much of the sun shows, 0 to 1: its disc, its glow and its colour
    /// in the air. None at night or under cloud.
    pub sun_show: f32,
    /// Toward the moon.
    pub moon_dir: Vec3,
    /// How much of the moon's disc shows: all of it at night, none by day or
    /// under cloud.
    pub moon_show: f32,
    /// How much of the stars shows.
    pub star_show: f32,
}

impl LightingState {
    /// A clear noon, for the strategy map and for a view with no world.
    pub fn clear_day(file: &LightingFile) -> LightingState {
        let look = LightLook::of(file.key(TimeKey::Day));
        LightingState {
            look,
            illuminance: look.sunlight,
            toward: PLACEHOLDER_SUN_DIR.normalize(),
            sun_show: 1.0,
            moon_dir: Vec3::NEG_Y,
            moon_show: 0.0,
            star_show: 0.0,
        }
    }

    /// The light under `sky`.
    pub fn of(file: &LightingFile, sky: &SkyLight) -> LightingState {
        let height = sky.sun.elevation_mdeg;
        let clouded = sky.weather.is_some_and(|w| clouded(w.sky));
        let mut look = LightLook::at(file, height, sky.sun.azimuth_mdeg < 180_000);
        let mut moonlight = moonlight(file, sky.sun, sky.moon);
        if clouded {
            look = look.under_cloud();
            moonlight *= MOON_THROUGH_CLOUD;
        }
        let night = part(-height, -file.twilight_below_mdeg, -file.night_below_mdeg);
        let clear = if clouded { 0.0 } else { 1.0 };
        LightingState {
            look,
            // The night key gives no sunlight, and the moon none until night.
            illuminance: look.sunlight + moonlight,
            toward: sky.key_dir,
            sun_show: part(height, file.night_below_mdeg, 0) * clear,
            moon_dir: dome_vector(sky.moon.azimuth_mdeg, sky.moon.elevation_mdeg),
            moon_show: night * clear,
            star_show: part(file.night_below_mdeg - height, 0, MOON_HANDOVER_MDEG) * clear,
        }
    }
}

impl FromWorld for LightingState {
    fn from_world(world: &mut World) -> Self {
        let keys = world.get_resource_or_init::<LightingKeys>();
        LightingState::clear_day(&keys.0)
    }
}

/// Works out [`LightingState`] when the sky has changed, which it does at
/// most once a game minute.
pub(crate) fn update_lighting_state(
    keys: Res<LightingKeys>,
    sky: Option<Res<SkyLight>>,
    mut state: ResMut<LightingState>,
) {
    let Some(sky) = sky else {
        return;
    };
    if sky.is_changed() || keys.is_changed() {
        state.set_if_neq(LightingState::of(&keys.0, &sky));
    }
}

/// Only light this bright blooms: past what the sky and a lit face reach.
/// PLACEHOLDER.
pub const BLOOM_THRESHOLD: f32 = 1.2;

/// How far below the threshold bloom begins, as a share of it.
pub const BLOOM_SOFTNESS: f32 = 0.2;

/// Where along its mips, 0 to 1, bloom begins to leave the wider halos out:
/// it has none left at twice this. Set by eye and by measure, so that the
/// campfire's halo is down to a tenth 2 m out, a third of its light's reach,
/// from the 7 m view (spec A3). PLACEHOLDER.
pub const BLOOM_TIGHTNESS: f32 = 0.45;

/// The one directional light: the sun, or the moon.
#[derive(Component)]
pub struct KeyLight;

fn colour(c: Vec3) -> Color {
    Color::linear_rgb(c.x, c.y, c.z)
}

/// How far from the camera the key light's shadows reach, in metres: to the
/// corners of the near terrain, which holds all that casts one. A shadow map
/// reaching farther is only coarser. The far terrain past it has baked shadows
/// (step 57).
pub const SHADOW_REACH: f32 = 320.0;

/// How many shadow maps share that reach.
pub const SHADOW_CASCADES: usize = 3;

/// Where the nearest and sharpest of them ends, in metres. PLACEHOLDER.
pub const NEAR_SHADOWS_END: f32 = 10.0;

/// The same three for [`Shadows::Near`]: the reach, the shadow maps and
/// the side of each, in texels. PLACEHOLDER.
pub const SHORT_SHADOW_REACH: f32 = 100.0;
pub const SHORT_SHADOW_CASCADES: usize = 3;
pub const SHORT_SHADOW_MAP: usize = 1024;

/// The key light's cascades. Bevy moves each one's centre by whole texels of
/// its shadow map, so shadows don't crawl as the camera moves.
fn shadow_cascades(shadows: Shadows) -> CascadeShadowConfig {
    let (num_cascades, maximum_distance) = match shadows {
        Shadows::Near => (SHORT_SHADOW_CASCADES, SHORT_SHADOW_REACH),
        Shadows::Full | Shadows::Off => (SHADOW_CASCADES, SHADOW_REACH),
    };
    CascadeShadowConfigBuilder {
        num_cascades,
        minimum_distance: 0.1,
        first_cascade_far_bound: NEAR_SHADOWS_END,
        maximum_distance,
        overlap_proportion: 0.2,
    }
    .build()
}

/// The side of each of the key light's shadow maps, in texels.
fn shadow_map(shadows: Shadows) -> DirectionalLightShadowMap {
    match shadows {
        Shadows::Near => DirectionalLightShadowMap {
            size: SHORT_SHADOW_MAP,
        },
        Shadows::Full | Shadows::Off => DirectionalLightShadowMap::default(),
    }
}

/// Fits the key light's shadow maps to the player's setting when it changes.
pub(crate) fn fit_the_shadows(
    mut commands: Commands,
    settings: Res<Settings>,
    lights: Query<Entity, With<KeyLight>>,
    mut fitted: Local<Shadows>,
) {
    let wanted = settings.graphics().shadows;
    if *fitted == wanted {
        return;
    }
    *fitted = wanted;
    for light in &lights {
        commands.entity(light).insert(shadow_cascades(wanted));
    }
    commands.insert_resource(shadow_map(wanted));
}

/// Bevy's bloom at `intensity`, from the brightest parts only, so the
/// pixels under it stay sharp.
fn bloom(intensity: f32) -> Bloom {
    Bloom {
        intensity,
        prefilter: BloomPrefilter {
            threshold: BLOOM_THRESHOLD,
            threshold_softness: BLOOM_SOFTNESS,
        },
        composite_mode: BloomCompositeMode::Additive,
        high_pass_frequency: BLOOM_TIGHTNESS,
        ..Bloom::NATURAL
    }
}

/// Spawns the key light and fits the world camera to be lit.
pub(crate) fn spawn_lights(mut commands: Commands, cameras: Query<Entity, With<WorldCamera>>) {
    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        shadow_cascades(Shadows::Full),
        Transform::default(),
        RenderLayers::layer(WORLD_LAYER),
        KeyLight,
        Name::new("Sun or moon"),
    ));
    for camera in &cameras {
        commands.entity(camera).insert((
            AmbientLight::default(),
            Exposure::default(),
            bloom(0.0),
            // A shadow's edge a few texels soft, so that the texels do not
            // show as steps along it.
            ShadowFilteringMethod::Gaussian,
        ));
    }
}

/// The dev menu's two lighting switches, and the player's settings.
#[derive(SystemParam)]
pub(crate) struct Switches<'w> {
    curve: Res<'w, ToneCurve>,
    debug: Res<'w, LightingDebug>,
    settings: Res<'w, Settings>,
}

/// What [`light_the_scene`] last set.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Lit {
    state: LightingState,
    on_map: bool,
    curve: ToneCurve,
    debug: LightingDebug,
    shadows: bool,
}

/// Sets the light, the ambient, the exposure, the bloom and the tone curve
/// from the [`LightingState`], when any has changed. The strategy map is lit
/// as on a clear day at any hour, so it can always be read, and nothing on it
/// casts a shadow.
pub(crate) fn light_the_scene(
    state: Res<LightingState>,
    keys: Res<LightingKeys>,
    strategy: Res<StrategyView>,
    switches: Switches,
    mut lights: Query<(&mut DirectionalLight, &mut Transform), With<KeyLight>>,
    mut cameras: Query<
        (
            &mut AmbientLight,
            &mut Exposure,
            &mut Bloom,
            &mut Tonemapping,
        ),
        With<WorldCamera>,
    >,
    mut last: Local<Option<Lit>>,
) {
    let on_map = strategy.active;
    let wanted = Lit {
        state: if on_map {
            LightingState::clear_day(&keys.0)
        } else {
            *state
        },
        on_map,
        curve: *switches.curve,
        debug: *switches.debug,
        shadows: switches.settings.graphics().shadows != Shadows::Off,
    };
    if *last == Some(wanted) {
        return;
    }
    let LightingState {
        look,
        illuminance,
        toward,
        ..
    } = wanted.state;
    for (mut light, mut transform) in &mut lights {
        light.color = colour(look.light);
        light.illuminance = illuminance;
        light.shadow_maps_enabled = illuminance > 0.0 && !on_map && wanted.shadows;
        let up = if toward.normalize_or(Vec3::Y).y.abs() > 0.99 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        *transform = Transform::default().looking_to(-toward, up);
    }
    for (mut ambient, mut exposure, mut glow, mut tonemapping) in &mut cameras {
        ambient.color = colour(look.ambient);
        ambient.brightness = look.ambient_brightness;
        exposure.ev100 = look.exposure_ev100;
        (glow.intensity, *tonemapping) = match wanted.debug {
            LightingDebug::Lit => (look.bloom, wanted.curve.tonemapping()),
            LightingDebug::Albedo => (0.0, Tonemapping::None),
        };
        *last = Some(wanted);
    }
}

#[cfg(test)]
mod tests;
