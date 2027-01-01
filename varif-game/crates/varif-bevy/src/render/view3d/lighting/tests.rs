use super::super::sky_light::{sun_vector, NIGHT_BELOW_MDEG};
use super::super::strategy::StrategyView;
use super::super::tests::view3d_app;
use super::*;
use varif_core::{Date, SkyState, Weather, WorldTime, DEFAULT_LATITUDE_MDEG, DEFAULT_SUN_COLOUR};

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
