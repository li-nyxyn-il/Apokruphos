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
pub const LIGHTING_RON: &str = include_str!("../../../../../data/render/lighting/default.ron");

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
mod tests {
    use super::super::sky_light::{sun_vector, NIGHT_BELOW_MDEG};
    use super::super::strategy::StrategyView;
    use super::super::tests::view3d_app;
    use super::*;
    use varif_core::{
        Date, SkyState, Weather, WorldTime, DEFAULT_LATITUDE_MDEG, DEFAULT_SUN_COLOUR,
    };

    fn file() -> LightingFile {
        LightingKeys::default().0
    }

    /// The sky at `minute` of day `day` of a year at 45° north.
    fn sky(day: u32, minute: u32) -> SkyLight {
        let date = Date {
            year: 1,
            day_of_year: day,
        };
        SkyLight::at(
            WorldTime::new(date, 0, minute),
            DEFAULT_LATITUDE_MDEG,
            DEFAULT_SUN_COLOUR,
        )
    }

    fn state(day: u32, minute: u32) -> LightingState {
        LightingState::of(&file(), &sky(day, minute))
    }

    fn camera<T: Component + Clone>(app: &mut App) -> T {
        let world = app.world_mut();
        world
            .query_filtered::<&T, With<WorldCamera>>()
            .single(world)
            .expect("one world camera")
            .clone()
    }

    /// The key light, and where it shines from.
    fn key_light(app: &mut App) -> (DirectionalLight, Vec3) {
        let world = app.world_mut();
        let (light, transform) = world
            .query_filtered::<(&DirectionalLight, &Transform), With<KeyLight>>()
            .single(world)
            .expect("one key light");
        (*light, *transform.back())
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-5
    }

    /// The largest step between two states, each part as a share of the
    /// whole range it moves through.
    fn step(a: &LightingState, b: &LightingState) -> f32 {
        [
            (a.illuminance - b.illuminance).abs() / 10_000.0,
            (a.look.ambient_brightness - b.look.ambient_brightness).abs() / 1_500.0,
            (a.look.exposure_ev100 - b.look.exposure_ev100).abs() / 4.0,
            (a.look.fog - b.look.fog).length(),
            (a.look.sky_zenith - b.look.sky_zenith).length(),
            (a.look.sky_horizon - b.look.sky_horizon).length(),
            (a.sun_show - b.sun_show).abs(),
            (a.moon_show - b.moon_show).abs(),
            (a.star_show - b.star_show).abs(),
        ]
        .into_iter()
        .fold(0.0, f32::max)
    }

    /// Metal takes the sky's colours, so it is warm toward a low sun's
    /// horizon and bluer overhead, and never takes light away.
    #[test]
    fn metal_mirrors_the_sky_of_the_hour() {
        let golden = LightLook::of(file().key(TimeKey::Golden));
        let light = LightingState {
            look: golden,
            ..LightingState::clear_day(&file())
        };
        let [zenith, horizon, ground] = light.mirrored();
        assert!(horizon.x - horizon.z > 0.3, "{horizon}");
        assert!(zenith.z > zenith.x, "{zenith}");
        let exposure = (-golden.exposure_ev100).exp2() / 1.2;
        let ambient = golden.ambient * golden.ambient_brightness * exposure;
        assert!(close(zenith + ambient, golden.sky_zenith));
        for part in [zenith, horizon, ground] {
            assert!((part + ambient).min_element() >= 0.0, "{part}");
        }
    }

    /// The view's idea of night is the lighting file's.
    #[test]
    fn night_begins_where_the_file_says() {
        assert_eq!(file().night_below_mdeg, NIGHT_BELOW_MDEG);
    }

    /// Each key comes to its full look somewhere in its own band, on its own
    /// side of noon.
    #[test]
    fn each_key_has_its_full_look() {
        let file = file();
        for (elevation, morning, key) in [
            (-20_000, false, TimeKey::Night),
            (-6_000, true, TimeKey::Night),
            (-500, true, TimeKey::Dawn),
            (-500, false, TimeKey::Dusk),
            (10_000, true, TimeKey::Golden),
            (10_000, false, TimeKey::Golden),
            (15_000, false, TimeKey::Day),
            (60_000, true, TimeKey::Day),
        ] {
            assert_eq!(file.key_at(elevation.max(-6_001), morning), {
                // The night's top edge is where dawn begins.
                if elevation == -6_000 {
                    TimeKey::Dawn
                } else {
                    key
                }
            });
            assert_eq!(
                LightLook::at(&file, elevation, morning),
                LightLook::of(file.key(key)),
                "{key:?}"
            );
        }
    }

    /// Neighbouring keys meet without a jump, by the sun's height and
    /// through every minute of a day in each season.
    #[test]
    fn the_light_never_jumps() {
        let file = file();
        for morning in [true, false] {
            for elevation in -8_000..16_000 {
                let a = LightLook::at(&file, elevation, morning);
                let b = LightLook::at(&file, elevation + 1, morning);
                assert!((a.sunlight - b.sunlight).abs() < 2.0, "{elevation}");
                assert!((a.exposure_ev100 - b.exposure_ev100).abs() < 0.001);
                assert!((a.sky_horizon - b.sky_horizon).length() < 0.001);
            }
        }
        for day in [0, 100, 220, 300] {
            let mut last = state(day, 0);
            for minute in 1..24 * 60 {
                let now = state(day, minute);
                let jump = step(&last, &now);
                assert!(jump < 0.15, "day {day}, minute {minute}: {jump}");
                last = now;
            }
        }
    }

    /// Within a game minute nothing about the light changes, and the next
    /// minute it does.
    #[test]
    fn the_light_changes_once_a_game_minute() {
        let mut app = view3d_app(1280, 720);
        app.insert_resource(sky(100, 17 * 60));
        app.update();
        let (first, _) = key_light(&mut app);
        let was = *app.world().resource::<LightingState>();
        for _ in 0..3 {
            app.update();
            assert_eq!(*app.world().resource::<LightingState>(), was);
        }
        assert_eq!(key_light(&mut app).0.illuminance, first.illuminance);
        app.insert_resource(sky(100, 17 * 60 + 1));
        app.update();
        assert_ne!(*app.world().resource::<LightingState>(), was);
    }

    /// The sun lights the ground until the end of twilight; then a full moon
    /// does, in its copper; and there is one light throughout, the only one
    /// to cast shadows.
    #[test]
    fn the_sun_hands_over_to_the_moon() {
        let mut app = view3d_app(1280, 720);
        let night = file().key(TimeKey::Night).clone();
        // Day 20 of a 40-day cycle: full.
        for (minute, by_day) in [(12 * 60, true), (0, false)] {
            let sky = sky(20, minute);
            app.insert_resource(sky.clone());
            app.update();
            let (light, from) = key_light(&mut app);
            assert!(light.shadow_maps_enabled);
            let world = app.world_mut();
            let casting = world
                .query::<&DirectionalLight>()
                .iter(world)
                .filter(|light| light.shadow_maps_enabled)
                .count();
            assert_eq!(casting, 1);
            if by_day {
                assert_eq!(light.illuminance, 10_000.0);
                assert!(close(from, sun_vector(sky.sun)));
            } else {
                assert!(light.illuminance > 0.9 * night.illuminance);
                assert!(light.illuminance <= night.illuminance);
                assert_eq!(light.color, colour(linear(night.light_colour)));
                let moon = dome_vector(sky.moon.azimuth_mdeg, sky.moon.elevation_mdeg);
                assert!(close(from, moon), "{from} {moon}");
            }
            let look = app.world().resource::<LightingState>().look;
            assert_eq!(camera::<Exposure>(&mut app).ev100, look.exposure_ev100);
            assert_eq!(
                camera::<AmbientLight>(&mut app).brightness,
                look.ambient_brightness
            );
        }
    }

    /// A night with no moon up has no directional light at all.
    #[test]
    fn a_moonless_night_has_no_key_light() {
        let mut app = view3d_app(1280, 720);
        // The first moments of a cycle: the moon is with the sun.
        let sky = sky(0, 0);
        assert!(sky.moon.elevation_mdeg < 0 && sky.sun.elevation_mdeg < NIGHT_BELOW_MDEG);
        app.insert_resource(sky);
        app.update();
        let (light, _) = key_light(&mut app);
        assert_eq!(light.illuminance, 0.0);
        assert!(!light.shadow_maps_enabled);
    }

    /// A half moon gives less light than a full one, and cloud less again,
    /// with no stars or moon to be seen.
    #[test]
    fn the_moon_wanes_and_cloud_hides_it() {
        let file = file();
        let midnight = Sun {
            azimuth_mdeg: 0,
            elevation_mdeg: -40_000,
        };
        let moon = |phase_permille| Moon {
            azimuth_mdeg: 180_000,
            elevation_mdeg: 50_000,
            phase_permille,
        };
        let lux = |phase| moonlight(&file, midnight, moon(phase));
        assert_eq!(lux(500), file.key(TimeKey::Night).illuminance);
        assert!((lux(250) - lux(500) / 2.0).abs() < 0.01);
        assert!(lux(0) < 0.01);

        let clear = state(20, 0);
        assert_eq!((clear.moon_show, clear.star_show), (1.0, 1.0));
        let cloudy = sky(20, 0).with_weather(Some(Weather {
            sky: SkyState::Overcast,
            wind_from_deg: 0,
            wind_force: 0,
            visibility: SkyState::Overcast.visibility(),
        }));
        let cloudy = LightingState::of(&file, &cloudy);
        assert_eq!((cloudy.moon_show, cloudy.star_show), (0.0, 0.0));
        assert!(cloudy.illuminance < clear.illuminance / 3.0 && cloudy.illuminance > 0.0);
    }

    /// The night sky is Void Ink, with no more red than Ember Void near the
    /// horizon (spec A4).
    #[test]
    fn the_night_sky_is_black() {
        let look = state(20, 0).look;
        assert_eq!(look.sky_zenith, linear([0x07, 0x08, 0x0E]));
        assert_eq!(look.sky_horizon, linear([0x1C, 0x01, 0x01]));
    }

    /// By day a face turned from the sun still gets at least a quarter of
    /// what a face square to it does; at night it gets next to nothing
    /// (spec A4).
    #[test]
    fn shaded_sides_are_readable_by_day_and_dark_at_night() {
        // Bevy: a lit face returns lux / pi of its colour, the ambient its
        // own brightness, each tinted.
        let file = file();
        let luma = |c: Vec3| c.dot(Vec3::new(0.2126, 0.7152, 0.0722));
        let shade = |key: TimeKey| {
            let key = file.key(key);
            let lit = key.illuminance / std::f32::consts::PI * luma(linear(key.light_colour));
            let ambient = key.ambient_brightness * luma(linear(key.ambient_colour));
            ambient / (lit + ambient)
        };
        assert!(shade(TimeKey::Day) > 0.15, "{}", shade(TimeKey::Day));
        assert!(shade(TimeKey::Golden) > 0.05, "{}", shade(TimeKey::Golden));
        assert!(shade(TimeKey::Night) < 0.1, "{}", shade(TimeKey::Night));
    }

    /// The shadows reach past the near terrain in three cascades, and a cascade's centre moves
    /// by whole texels of its map as the camera does.
    #[test]
    fn the_shadows_cover_the_near_ground_in_steps_of_a_texel() {
        use bevy::light::{Cascades, DirectionalLightShadowMap};
        let bounds = shadow_cascades(Shadows::Full).bounds;
        assert_eq!(bounds.len(), SHADOW_CASCADES);
        assert!((bounds[SHADOW_CASCADES - 1] - SHADOW_REACH).abs() < 0.5);

        let mut app = view3d_app(1280, 720);
        app.init_resource::<DirectionalLightShadowMap>();
        app.insert_resource(sky(100, 15 * 60));
        app.update();
        let mut centres = |x: f32| -> Vec<Vec2> {
            let world = app.world_mut();
            let camera = world
                .query_filtered::<Entity, With<WorldCamera>>()
                .single(world)
                .unwrap();
            world
                .entity_mut(camera)
                .insert(GlobalTransform::from_xyz(x, 2.0, 0.3 * x));
            let (light, transform) = world
                .query_filtered::<(Entity, &Transform), With<KeyLight>>()
                .single(world)
                .map(|(e, t)| (e, *t))
                .unwrap();
            world
                .entity_mut(light)
                .insert(GlobalTransform::from(transform));
            world
                .run_system_cached(bevy::light::cascade::build_directional_light_cascades)
                .unwrap();
            let cascades = &world.get::<Cascades>(light).unwrap().cascades[&camera];
            assert_eq!(cascades.len(), SHADOW_CASCADES);
            cascades
                .iter()
                .map(|c| {
                    let from_light =
                        transform.rotation.inverse() * c.world_from_cascade.w_axis.truncate();
                    from_light.truncate() / c.texel_size
                })
                .collect()
        };
        let start = centres(0.0);
        for (a, b) in start.iter().zip(centres(37.31)) {
            let moved = b - *a;
            assert!((moved - moved.round()).length() < 0.02, "{moved}");
        }
    }

    /// The player's shadow setting takes hold while the game runs: near ones
    /// have fewer and smaller maps, off has none, and full has them back.
    #[test]
    fn the_shadow_setting_changes_the_shadow_maps() {
        use crate::settings::GraphicsChoice;
        let mut app = view3d_app(1280, 720);
        app.insert_resource(sky(100, 12 * 60));
        let near = (SHORT_SHADOW_CASCADES, SHORT_SHADOW_REACH, SHORT_SHADOW_MAP);
        let full_map = DirectionalLightShadowMap::default().size;
        let full = (SHADOW_CASCADES, SHADOW_REACH, full_map);
        for (shadows, wanted) in [
            (Shadows::Near, Some(near)),
            (Shadows::Off, None),
            (Shadows::Full, Some(full)),
        ] {
            app.world_mut()
                .resource_mut::<Settings>()
                .choose(GraphicsChoice::Shadows(shadows));
            app.update();
            let world = app.world_mut();
            let (light, cascades) = world
                .query_filtered::<(&DirectionalLight, &CascadeShadowConfig), With<KeyLight>>()
                .single(world)
                .unwrap();
            let bounds = &cascades.bounds;
            let drawn = light.shadow_maps_enabled.then(|| {
                let map = world.resource::<DirectionalLightShadowMap>().size;
                (bounds.len(), bounds[bounds.len() - 1].round(), map)
            });
            assert_eq!(drawn, wanted, "{shadows:?}");
        }
    }

    /// Stars and the moon stay under where bloom begins, so nothing about
    /// them glows into the pixels round them.
    #[test]
    fn stars_never_bloom() {
        let file = file();
        let starts = BLOOM_THRESHOLD * (1.0 - BLOOM_SOFTNESS);
        let moons = MoonMode::ALL.map(|mode| *file.moon.face(mode));
        let moons = moons.iter().flat_map(|moon| {
            let rest = [moon.shadow, moon.halo, moon.rim.unwrap_or_default()];
            moon.face.into_iter().chain(rest)
        });
        for rgb in moons.chain([file.stars.secondary.body]) {
            assert!(linear(rgb).max_element() < starts, "{rgb:?}");
        }
        // The main stars' white is only just on the soft edge.
        let main = linear(file.stars.primary.body).max_element();
        let (over, soft) = (main - starts, BLOOM_THRESHOLD * BLOOM_SOFTNESS);
        assert!(over * over / (4.0 * soft) < 0.005, "{main}");
    }

    /// The albedo view turns off the bloom and the tone curve, and the lit
    /// view brings back the chosen curve.
    #[test]
    fn the_albedo_view_has_no_bloom_or_tone_curve() {
        let mut app = view3d_app(1280, 720);
        app.update();
        assert_eq!(camera::<Tonemapping>(&mut app), Tonemapping::TonyMcMapface);
        assert!(camera::<Bloom>(&mut app).intensity > 0.0);
        // The halos stay tight (spec A3), rather than veil the whole view.
        assert_eq!(
            camera::<Bloom>(&mut app).high_pass_frequency,
            BLOOM_TIGHTNESS
        );

        app.insert_resource(LightingDebug::Albedo);
        app.update();
        assert_eq!(camera::<Tonemapping>(&mut app), Tonemapping::None);
        assert_eq!(camera::<Bloom>(&mut app).intensity, 0.0);

        app.insert_resource(LightingDebug::Lit);
        for curve in ToneCurve::ALL {
            app.insert_resource(curve);
            app.update();
            assert_eq!(camera::<Tonemapping>(&mut app), curve.tonemapping());
        }
    }

    /// The strategy map is lit as by day even on a moonless night, with no
    /// shadows cast.
    #[test]
    fn the_strategy_map_is_always_lit_by_day() {
        let mut app = view3d_app(1280, 720);
        app.insert_resource(sky(0, 0));
        app.update();
        assert_eq!(key_light(&mut app).0.illuminance, 0.0);
        // Set last of all, so the system that closes the map with no world
        // loaded doesn't get to.
        let world = app.world_mut();
        world.resource_mut::<StrategyView>().active = true;
        world
            .run_system_cached(light_the_scene)
            .expect("the system runs");
        let (light, _) = key_light(&mut app);
        assert_eq!(light.illuminance, 10_000.0);
        assert!(!light.shadow_maps_enabled);
    }
}
