//! The lights on the pixel base (Lighting System Spec B1, step A2).
//!
//! Bevy's own lighting shades the world: one directional light for the sun,
//! or the moon by night, and a flat ambient light. The frame goes: lit
//! surfaces in HDR, outlines ([`super::post`]), effects and sky
//! ([`super::effects`]), bloom, then the tone curve.
//!
//! What the light looks like at each time of day is [`LightLook::of`], a
//! stand-in until the lighting files are read (step A3).
//!
//! Two switches, both on the dev menu: the [`ToneCurve`], and
//! [`LightingDebug::Albedo`], which shows the palette colours alone.

use bevy::camera::visibility::RenderLayers;
use bevy::camera::Exposure;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::light::{AmbientLight, CascadeShadowConfigBuilder, DirectionalLight};
use bevy::post_process::bloom::{Bloom, BloomCompositeMode, BloomPrefilter};
use bevy::prelude::*;
use bevy::render::extract_resource::ExtractResource;

use super::strategy::StrategyView;
use super::surface::{SurfaceLighting, PLACEHOLDER_SUN_DIR};
use crate::render::camera::{WorldCamera, WORLD_LAYER};
use crate::render::palette::LightMode;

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

/// The look of the light at one time of day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightLook {
    /// The sun's colour, or the moon's.
    pub light: [u8; 3],
    /// In lux.
    pub illuminance: f32,
    pub ambient: [u8; 3],
    /// In cd/m². This is all that reaches a face turned from the light.
    pub ambient_brightness: f32,
    pub exposure_ev100: f32,
    pub bloom: f32,
    /// How bright lit air is beside its colour by day: the haze, the fog and
    /// the smoke, which no light reaches yet.
    pub air: f32,
}

impl LightLook {
    /// The look under `mode`. PLACEHOLDER: the colours and the light
    /// are `data/render/lighting/default.ron`'s; by day and at golden hour
    /// the ambient and the exposure are raised so that shaded sides, and the
    /// ground under a low winter sun, stay readable.
    pub fn of(mode: LightMode) -> LightLook {
        match mode {
            LightMode::Day => LightLook {
                light: [0xFF, 0xF4, 0xE0],
                illuminance: 10_000.0,
                ambient: [0x9F, 0xB6, 0xC9],
                ambient_brightness: 1_500.0,
                exposure_ev100: 10.8,
                bloom: 0.10,
                air: 1.0,
            },
            LightMode::Golden => LightLook {
                light: [0xEF, 0xD7, 0xA5],
                illuminance: 6_000.0,
                ambient: [0x9F, 0xB6, 0xC9],
                ambient_brightness: 800.0,
                exposure_ev100: 10.0,
                bloom: 0.12,
                air: 0.7,
            },
            // Cloud scatters the sun: less of it, and more from all round.
            LightMode::Overcast => LightLook {
                light: [0xE6, 0xEA, 0xEE],
                illuminance: 4_000.0,
                ambient: [0xB8, 0xC4, 0xCC],
                ambient_brightness: 2_500.0,
                exposure_ev100: 10.6,
                bloom: 0.08,
                air: 0.8,
            },
            LightMode::Night => LightLook {
                light: [0xBE, 0x8B, 0x54],
                illuminance: 150.0,
                ambient: [0x9F, 0xB6, 0xC9],
                ambient_brightness: 4.0,
                exposure_ev100: 6.5,
                bloom: 0.15,
                air: 0.03,
            },
        }
    }
}

/// Only light this bright blooms: past what the sky and a lit face reach.
/// PLACEHOLDER.
pub const BLOOM_THRESHOLD: f32 = 1.2;

/// The one directional light: the sun, or the moon.
#[derive(Component)]
pub struct KeyLight;

fn colour([r, g, b]: [u8; 3]) -> Color {
    Color::srgb_u8(r, g, b)
}

/// Bevy's bloom at `intensity`, from the brightest parts only, so the
/// pixels under it stay sharp.
fn bloom(intensity: f32) -> Bloom {
    Bloom {
        intensity,
        prefilter: BloomPrefilter {
            threshold: BLOOM_THRESHOLD,
            threshold_softness: 0.2,
        },
        composite_mode: BloomCompositeMode::Additive,
        ..Bloom::NATURAL
    }
}

/// Spawns the key light and fits the world camera to be lit.
pub(crate) fn spawn_lights(mut commands: Commands, cameras: Query<Entity, With<WorldCamera>>) {
    commands.spawn((
        DirectionalLight {
            // The far terrain's baked shadows (step 57) only reach a light
            // with shadow maps. Its one cascade ends at the lens, so nothing
            // casts yet: step A3 gives it cascades to 1 km.
            shadow_maps_enabled: true,
            ..default()
        },
        CascadeShadowConfigBuilder {
            num_cascades: 1,
            minimum_distance: 0.1,
            maximum_distance: 0.2,
            ..default()
        }
        .build(),
        Transform::default(),
        RenderLayers::layer(WORLD_LAYER),
        KeyLight,
        Name::new("Sun or moon"),
    ));
    for camera in &cameras {
        commands
            .entity(camera)
            .insert((AmbientLight::default(), Exposure::default(), bloom(0.0)));
    }
}

/// What [`light_the_scene`] last set.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Lit {
    look: LightLook,
    toward: Vec3,
    curve: ToneCurve,
    debug: LightingDebug,
}

/// Sets the light, the ambient, the exposure, the bloom and the tone curve
/// for the time of day, when any has changed. The strategy map is lit as on a
/// clear day at any hour, so it can always be read.
pub(crate) fn light_the_scene(
    lighting: Res<SurfaceLighting>,
    strategy: Res<StrategyView>,
    curve: Res<ToneCurve>,
    debug: Res<LightingDebug>,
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
    let (mode, toward) = if strategy.active {
        (LightMode::Day, PLACEHOLDER_SUN_DIR)
    } else {
        (lighting.mode, lighting.sun_dir)
    };
    let wanted = Lit {
        look: LightLook::of(mode),
        toward,
        curve: *curve,
        debug: *debug,
    };
    if *last == Some(wanted) {
        return;
    }
    let look = wanted.look;
    for (mut light, mut transform) in &mut lights {
        light.color = colour(look.light);
        light.illuminance = look.illuminance;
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
        (glow.intensity, *tonemapping) = match *debug {
            LightingDebug::Lit => (look.bloom, curve.tonemapping()),
            LightingDebug::Albedo => (0.0, Tonemapping::None),
        };
        *last = Some(wanted);
    }
}

#[cfg(test)]
mod tests {
    use super::super::strategy::StrategyView;
    use super::super::tests::view3d_app;
    use super::*;

    fn camera<T: Component + Clone>(app: &mut App) -> T {
        let world = app.world_mut();
        world
            .query_filtered::<&T, With<WorldCamera>>()
            .single(world)
            .expect("one world camera")
            .clone()
    }

    fn key_light(app: &mut App) -> (f32, Vec3) {
        let world = app.world_mut();
        let (light, transform) = world
            .query_filtered::<(&DirectionalLight, &Transform), With<KeyLight>>()
            .single(world)
            .expect("one key light");
        (light.illuminance, *transform.back())
    }

    fn set_light(app: &mut App, mode: LightMode, sun_dir: Vec3) {
        let mut lighting = app.world_mut().resource_mut::<SurfaceLighting>();
        lighting.mode = mode;
        lighting.sun_dir = sun_dir;
        app.update();
    }

    /// The one light shines from where the sky says the sun or moon is, and
    /// the camera's exposure follows it, so night isn't just a black day.
    #[test]
    fn the_key_light_follows_the_sky() {
        let mut app = view3d_app(1280, 720);
        let west = Vec3::new(-0.8, 0.6, 0.0);
        for (mode, toward) in [
            (LightMode::Day, Vec3::Y),
            (LightMode::Golden, west),
            (LightMode::Night, -west),
        ] {
            set_light(&mut app, mode, toward);
            let (lux, from) = key_light(&mut app);
            let look = LightLook::of(mode);
            assert_eq!(lux, look.illuminance);
            assert!((from - toward).length() < 1e-5, "{mode:?}: {from}");
            assert_eq!(
                camera::<Exposure>(&mut app).ev100,
                look.exposure_ev100,
                "{mode:?}"
            );
            assert_eq!(
                camera::<AmbientLight>(&mut app).brightness,
                look.ambient_brightness
            );
        }
    }

    /// By day a face turned from the sun still gets at least a quarter of
    /// what a face square to it does; at night it gets next to nothing
    /// (spec A4).
    #[test]
    fn shaded_sides_are_readable_by_day_and_dark_at_night() {
        // Bevy: a lit face returns lux / pi of its colour, the ambient its
        // own brightness.
        let shade = |mode: LightMode| {
            let look = LightLook::of(mode);
            let lit = look.illuminance / std::f32::consts::PI;
            look.ambient_brightness / (lit + look.ambient_brightness)
        };
        for mode in [LightMode::Day, LightMode::Golden, LightMode::Overcast] {
            assert!(shade(mode) > 0.25, "{mode:?}: {}", shade(mode));
        }
        assert!(shade(LightMode::Night) < 0.1);
    }

    /// The albedo view turns off the bloom and the tone curve, and the lit
    /// view brings back the chosen curve.
    #[test]
    fn the_albedo_view_has_no_bloom_or_tone_curve() {
        let mut app = view3d_app(1280, 720);
        app.update();
        assert_eq!(camera::<Tonemapping>(&mut app), Tonemapping::TonyMcMapface);
        assert!(camera::<Bloom>(&mut app).intensity > 0.0);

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

    /// The strategy map is lit as by day even at night.
    #[test]
    fn the_strategy_map_is_always_lit_by_day() {
        let mut app = view3d_app(1280, 720);
        set_light(&mut app, LightMode::Night, Vec3::X);
        assert_eq!(key_light(&mut app).0, 150.0);
        // Set last of all, so the system that closes the map with no world
        // loaded doesn't get to.
        let world = app.world_mut();
        world.resource_mut::<StrategyView>().active = true;
        world
            .run_system_cached(light_the_scene)
            .expect("the system runs");
        assert_eq!(key_light(&mut app).0, 10_000.0);
    }
}
