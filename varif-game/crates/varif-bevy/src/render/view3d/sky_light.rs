//! Sky and light (Pixel Vista roadmap step 59, spec §4.1, §4.2 and the
//! day-and-night row of §6).
//!
//! Each frame the view reads the world's clock and the party's region and
//! works out [`SkyLight`]:
//!
//! - **The sun** from the core's [`sun_at`] at the region's latitude. The
//!   direction that lights surfaces steps every [`SUN_STEP_MINUTES`] game
//!   minutes (spec §2.4), so the far terrain's baked shadows rebuild only
//!   then. The sun disc and the haze follow the whole game minute.
//! - **The palette mode** from the sun's height: day, then golden below
//!   [`GOLDEN_BELOW_MDEG`], then night below [`NIGHT_BELOW_MDEG`]. One sun
//!   per region: the party's region owns the mode and the sun colour, and
//!   the mode changes only at a whole game minute. Overcast waits for the
//!   weather (step 60).
//! - **The sun colour**: the region's palette colour by name
//!   ([`Region::sun_colour`](varif_core::Region::sun_colour)), as a ramp
//!   and a step, for the sun disc and for the haze and fog tint (D19).
//! - **Stars**: at night, the core's [`Sky`] for the night (its four
//!   Akstada and ten minors), each a few fixed points on the celestial
//!   sphere, which turns with sidereal time ([`sky_turn`]). The field of
//!   stars behind them is [`background_stars`].
//! - **Torches** light below [`TORCHES_BELOW_MDEG`], from dusk to dawn.
//!
//! - **Weather** (step 60): the core's visual weather for the party's
//!   region and the clock's hour, from `data/world/weather.ron`. A cloudy,
//!   wet or foggy sky turns day and golden light overcast and hides the
//!   stars, and the visibility sets the haze bands ([`haze_bands`]).
//!
//! - **The moon** (Lighting System Spec, step A3) from the core's
//!   [`moon_at`]: once twilight ends, it is what lights the surfaces, while
//!   it is up. What the light looks like is [`super::lighting`]'s.

use bevy::prelude::*;
use varif_core::{
    absolute_hour, moon_at, sun_at, Akstada, Climates, Moon, Rng, Sky, SkyState, Sun, Visibility,
    Weather, World, WorldTime, DAYS_PER_YEAR, DEFAULT_LATITUDE_MDEG, DEFAULT_SUN_COLOUR,
    MINUTES_PER_DAY,
};

use super::clouds::{cloud_seed, wind_run};
use super::surface::SurfaceLighting;
use crate::game::GameWorld;
use crate::render::palette::{LightMode, Palette};

/// The climates of the visual weather, built into the program.
pub const WEATHER_RON: &str = include_str!("../../../../../data/world/weather.ron");

/// Haze band edges in metres for each visibility (spec §4.2: clear about
/// 8/25/80/200 km, fog 0.3/1/3/8 km; the three between are PLACEHOLDERs).
pub fn haze_bands(visibility: Visibility) -> [f32; 4] {
    match visibility {
        Visibility::Clear => [8_000.0, 25_000.0, 80_000.0, 200_000.0],
        Visibility::Hazy => [4_000.0, 12_000.0, 40_000.0, 100_000.0],
        Visibility::Reduced => [2_000.0, 6_000.0, 20_000.0, 50_000.0],
        Visibility::Poor => [800.0, 2_500.0, 8_000.0, 20_000.0],
        Visibility::Fog => [300.0, 1_000.0, 3_000.0, 8_000.0],
    }
}

/// True when `sky` hides the sun and stars: overcast light by day.
pub fn clouded(sky: SkyState) -> bool {
    !matches!(sky, SkyState::Clear | SkyState::Haze)
}

/// Game minutes between steps of the surface light (spec §2.4:
/// PLACEHOLDER).
pub const SUN_STEP_MINUTES: u32 = 10;

/// Below this sun height the palette mode is golden (PLACEHOLDER).
pub const GOLDEN_BELOW_MDEG: i32 = 8_000;

/// Below this sun height the palette mode is night, and the stars are out:
/// the end of civil twilight (PLACEHOLDER).
pub const NIGHT_BELOW_MDEG: i32 = -6_000;

/// The lowest the sun or the moon lights surfaces from. In twilight the
/// sun's last light comes from just over the horizon, so it catches peaks
/// and west faces and leaves the valleys dark. PLACEHOLDER.
pub const LOWEST_LIGHT_MDEG: i32 = 2_000;

/// Below this sun height torches and windows are lit (PLACEHOLDER).
pub const TORCHES_BELOW_MDEG: i32 = 3_000;

/// Points a major constellation (an Akstada) is drawn with (PLACEHOLDER).
pub const MAJOR_POINTS: u32 = 4;

/// Points a minor constellation is drawn with (PLACEHOLDER).
pub const MINOR_POINTS: u32 = 2;

/// Mixed into the game's seed, so the field is no other stream of its.
const FIELD_SALT: u64 = 0xF1E1_D57A_2500_0001;

/// How bright a star is, from the faintest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Brightness {
    /// One that belongs to no constellation.
    Field,
    Secondary,
    /// One of the main stars of an Akstada.
    Primary,
}

/// A star: its place on the celestial sphere ([`celestial`]), which
/// [`sky_turn`] brings into the view's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Star {
    pub dir: Vec3,
    pub brightness: Brightness,
    /// A number of its own, the same every night, for its twinkle and, in
    /// the field, its colour.
    pub seed: u32,
}

/// The light the view draws by, worked out from the world each frame.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct SkyLight {
    /// The world's clock, at its whole minute.
    pub time: WorldTime,
    /// The latitude of the party's region.
    pub latitude_mdeg: i32,
    /// The sun at [`SkyLight::time`].
    pub sun: Sun,
    /// The moon at [`SkyLight::time`].
    pub moon: Moon,
    pub mode: LightMode,
    /// Toward the sun, at the whole minute: the sun disc, glow and haze.
    pub sun_dir: Vec3,
    /// The direction the key light comes from, at the whole minute.
    pub key_dir: Vec3,
    /// The same, stepped every [`SUN_STEP_MINUTES`], for the far terrain's
    /// baked shadows and the water's glitter.
    pub light_dir: Vec3,
    /// The region's sun colour, by palette colour name.
    pub sun_colour: String,
    pub torches_lit: bool,
    /// The stars of the night's constellations; none by day or under cloud.
    pub stars: Vec<Star>,
    /// The turn of the celestial sphere, into the view's frame.
    pub sky_turn: Mat3,
    /// The hour's weather, when the climates are known.
    pub weather: Option<Weather>,
    /// The haze band edges for the weather's visibility, in metres.
    pub haze_bands: [f32; 4],
    /// The pattern of this weather epoch's clouds, and how far they have
    /// drifted since it began ([`super::clouds`]).
    pub cloud_seed: u32,
    pub wind_run: [f64; 2],
}

impl SkyLight {
    /// The light for `world`'s clock and the party's region.
    pub fn of(world: &World, climates: Option<&Climates>) -> SkyLight {
        let region = world.party_region();
        let latitude = region.map_or(DEFAULT_LATITUDE_MDEG, |r| r.latitude());
        let sun_colour = region.map_or(DEFAULT_SUN_COLOUR, |r| r.sun_colour());
        let time = world.world_time();
        let winds = climates.and_then(|c| world.party_weather_since_epoch(c));
        SkyLight {
            cloud_seed: cloud_seed(
                world.game_seed(),
                region.map_or("", |r| r.key.key()),
                absolute_hour(time),
            ),
            wind_run: wind_run(winds.as_deref().unwrap_or_default(), time),
            ..SkyLight::at(time, latitude, sun_colour, &world.sky)
                .with_weather(climates.and_then(|c| world.party_weather(c)))
        }
    }

    /// This light under `weather`: overcast by day under cloud, no stars
    /// under cloud, and the haze bands of its visibility.
    pub fn with_weather(mut self, weather: Option<Weather>) -> SkyLight {
        if let Some(w) = weather {
            if clouded(w.sky) {
                if self.mode != LightMode::Night {
                    self.mode = LightMode::Overcast;
                }
                self.stars.clear();
            }
            self.haze_bands = haze_bands(w.visibility);
        }
        self.weather = weather;
        self
    }

    /// The light at `time` and `latitude_mdeg`, with the region's
    /// `sun_colour` and the night's `sky`.
    pub fn at(time: WorldTime, latitude_mdeg: i32, sun_colour: &str, sky: &Sky) -> SkyLight {
        let sun = sun_at(time, latitude_mdeg);
        let moon = moon_at(time, latitude_mdeg);
        let step = stepped(time);
        let mode = light_mode(sun);
        let stars = if mode == LightMode::Night {
            stars(sky)
        } else {
            Vec::new()
        };
        SkyLight {
            time,
            latitude_mdeg,
            sun,
            moon,
            mode,
            sun_dir: sun_vector(sun),
            key_dir: light_dir(sun, moon),
            light_dir: light_dir(sun_at(step, latitude_mdeg), moon_at(step, latitude_mdeg)),
            sun_colour: sun_colour.to_string(),
            torches_lit: sun.elevation_mdeg < TORCHES_BELOW_MDEG,
            stars,
            sky_turn: sky_turn(sidereal_degrees(time), latitude_mdeg),
            weather: None,
            haze_bands: haze_bands(Visibility::Clear),
            cloud_seed: 0,
            wind_run: [0.0, 0.0],
        }
    }
}

/// `time` rounded down to its [`SUN_STEP_MINUTES`].
pub fn stepped(time: WorldTime) -> WorldTime {
    WorldTime {
        date: time.date,
        minute: time.minute / SUN_STEP_MINUTES * SUN_STEP_MINUTES,
    }
}

/// The palette mode under `sun` (spec §6: day → golden → night).
pub fn light_mode(sun: Sun) -> LightMode {
    if sun.elevation_mdeg < NIGHT_BELOW_MDEG {
        LightMode::Night
    } else if sun.elevation_mdeg < GOLDEN_BELOW_MDEG {
        LightMode::Golden
    } else {
        LightMode::Day
    }
}

/// A direction in the view's frame (x east, y up, z south) from an azimuth
/// clockwise from north and an elevation, in thousandths of a degree.
pub fn dome_vector(azimuth_mdeg: i32, elevation_mdeg: i32) -> Vec3 {
    let az = (azimuth_mdeg as f32 / 1000.0).to_radians();
    let el = (elevation_mdeg as f32 / 1000.0).to_radians();
    Vec3::new(az.sin() * el.cos(), el.sin(), -az.cos() * el.cos())
}

/// Toward `sun`.
pub fn sun_vector(sun: Sun) -> Vec3 {
    dome_vector(sun.azimuth_mdeg, sun.elevation_mdeg)
}

/// The direction surfaces are lit from: the sun until the end of twilight,
/// then the moon while it is up, neither from below [`LOWEST_LIGHT_MDEG`].
/// With no moon there is no such light, and this is straight up.
pub fn light_dir(sun: Sun, moon: Moon) -> Vec3 {
    let (azimuth, elevation) = if sun.elevation_mdeg >= NIGHT_BELOW_MDEG {
        (sun.azimuth_mdeg, sun.elevation_mdeg)
    } else if moon.elevation_mdeg > 0 {
        (moon.azimuth_mdeg, moon.elevation_mdeg)
    } else {
        return Vec3::Y;
    };
    dome_vector(azimuth, elevation.max(LOWEST_LIGHT_MDEG))
}

/// The sky's turn at `time`, in degrees: the hour angle of the point of
/// right ascension 0. It turns once a day and once more a year.
pub fn sidereal_degrees(time: WorldTime) -> f32 {
    let day = time.minute as f32 / MINUTES_PER_DAY as f32;
    let year = time.date.day_of_year as f32 / DAYS_PER_YEAR as f32;
    ((day + year) * 360.0).rem_euclid(360.0)
}

/// A constellation's points on the celestial sphere, as right ascension and
/// declination in degrees. PLACEHOLDER: hashed from the constellation's
/// number until the star chart is drawn: each is a cluster within about
/// 6° of a centre between declinations −20° and 70°.
pub fn constellation_points(id: u32, points: u32) -> Vec<(f32, f32)> {
    let hash = |v: u32| -> u32 {
        let mut x = v.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
        x ^= x >> 16;
        x = x.wrapping_mul(0x7feb_352d);
        x ^= x >> 15;
        x = x.wrapping_mul(0x846c_a68b);
        x ^ (x >> 16)
    };
    let unit = |v: u32| (hash(v) % 10_000) as f32 / 10_000.0;
    let ra = unit(id * 7 + 1) * 360.0;
    let dec = -20.0 + unit(id * 7 + 2) * 90.0;
    (0..points)
        .map(|p| {
            let key = id * 7 + 3 + p * 101;
            (
                ra + (unit(key) - 0.5) * 12.0,
                (dec + (unit(key + 50) - 0.5) * 12.0).min(89.0),
            )
        })
        .collect()
}

/// A point of the celestial sphere: `x` toward right ascension 0 on the
/// equator, `y` toward 90 and `z` toward the pole. Both in degrees.
pub fn celestial(ra: f32, dec: f32) -> Vec3 {
    let ((ra_sin, ra_cos), (sin, cos)) = (ra.to_radians().sin_cos(), dec.to_radians().sin_cos());
    Vec3::new(ra_cos * cos, ra_sin * cos, sin)
}

/// From the celestial sphere to the view's frame (x east, y up, z south),
/// with the sky turned to `sidereal` degrees at `latitude_mdeg`.
pub fn sky_turn(sidereal: f32, latitude_mdeg: i32) -> Mat3 {
    let lat = (latitude_mdeg as f32 / 1000.0).to_radians();
    let (east, north, up) = (Vec3::X, Vec3::NEG_Z, Vec3::Y);
    // The pole, and the equator's point on the meridian.
    let pole = north * lat.cos() + up * lat.sin();
    let meridian = -north * lat.sin() + up * lat.cos();
    let (sin, cos) = sidereal.to_radians().sin_cos();
    Mat3::from_cols(
        meridian * cos - east * sin,
        meridian * sin + east * cos,
        pole,
    )
}

/// The `count` stars behind the constellations, spread evenly over the whole
/// sphere: the same every night of a game.
pub fn background_stars(seed: u64, count: u32) -> Vec<Star> {
    let mut rng = Rng::new(seed ^ FIELD_SALT);
    // 0 to 1, and never 1.
    let mut unit = || (rng.next_u64() >> 40) as f32 / (1u32 << 24) as f32;
    (0..count)
        .map(|i| {
            // Even in height is even over a sphere.
            let (up, around) = (unit() * 2.0 - 1.0, unit() * std::f32::consts::TAU);
            let out = (1.0 - up * up).sqrt();
            Star {
                dir: Vec3::new(out * around.cos(), out * around.sin(), up),
                brightness: Brightness::Field,
                seed: i,
            }
        })
        .collect()
}

/// The stars of `sky`'s constellations: each Akstada as [`MAJOR_POINTS`]
/// points, the first of them a main star, and each minor as [`MINOR_POINTS`].
pub fn stars(sky: &Sky) -> Vec<Star> {
    let majors = sky.majors().iter().filter_map(|a| {
        Akstada::ALL
            .iter()
            .position(|b| b == a)
            .map(|i| (i as u32, MAJOR_POINTS, Brightness::Primary))
    });
    let minors = sky.minors().iter().map(|m| {
        let id = 100 + u32::from(m.0);
        (id, MINOR_POINTS, Brightness::Secondary)
    });
    majors
        .chain(minors)
        .flat_map(|(id, points, first)| {
            constellation_points(id, points)
                .into_iter()
                .zip(0..)
                .map(move |((ra, dec), point)| Star {
                    dir: celestial(ra, dec),
                    brightness: if point == 0 {
                        first
                    } else {
                        Brightness::Secondary
                    },
                    seed: id * MAJOR_POINTS + point,
                })
        })
        .collect()
}

/// A palette colour's ramp row and step, by name.
pub fn colour_on_ramp(palette: &Palette, name: &str) -> Option<(u32, u32)> {
    palette
        .swatches
        .iter()
        .find(|s| s.name == name)
        .map(|s| (s.ramp as u32, s.step as u32))
}

/// Works out [`SkyLight`] from the world, and sets the surfaces' palette
/// mode and light direction from it.
pub(crate) fn update_sky_light(
    mut commands: Commands,
    world: Option<Res<GameWorld>>,
    sky_light: Option<ResMut<SkyLight>>,
    mut lighting: ResMut<SurfaceLighting>,
    mut climates: Local<Option<Option<Climates>>>,
) {
    let Some(world) = world else {
        return;
    };
    let climates = climates.get_or_insert_with(|| match Climates::parse(WEATHER_RON) {
        Ok(climates) => Some(climates),
        Err(error) => {
            warn!("no visual weather: {error}");
            None
        }
    });
    let wanted = SkyLight::of(&world.0, climates.as_ref());
    let surfaces = SurfaceLighting {
        mode: wanted.mode,
        sun_dir: wanted.light_dir,
        ..*lighting
    };
    lighting.set_if_neq(surfaces);
    match sky_light {
        Some(mut light) => {
            light.set_if_neq(wanted);
        }
        None => commands.insert_resource(wanted),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use varif_core::{Date, SUNRISE_ELEVATION_MDEG};

    fn at(day: u32, hour: u32, minute: u32) -> WorldTime {
        WorldTime::new(
            Date {
                year: 1,
                day_of_year: day,
            },
            hour,
            minute,
        )
    }

    /// The sun's direction agrees with the core: up at noon in the south
    /// (from 45° north), east in the morning, west in the evening.
    #[test]
    fn the_sun_rises_east_and_stands_south_at_noon() {
        let lat = DEFAULT_LATITUDE_MDEG;
        let noon = sun_vector(sun_at(at(100, 12, 0), lat));
        assert!(
            noon.y > 0.5 && noon.z > 0.5 && noon.x.abs() < 0.05,
            "{noon}"
        );
        let morning = sun_vector(sun_at(at(100, 8, 0), lat));
        assert!(morning.x > 0.3, "{morning}");
        let evening = sun_vector(sun_at(at(100, 16, 0), lat));
        assert!(evening.x < -0.3, "{evening}");
        for v in [noon, morning, evening] {
            assert!((v.length() - 1.0).abs() < 1e-5);
        }
    }

    /// Day, then golden, then night, through an evening; the mode changes
    /// only at whole minutes, and the surface light only every ten.
    #[test]
    fn the_mode_goes_day_golden_night_and_the_light_steps() {
        let lat = DEFAULT_LATITUDE_MDEG;
        let sky = Sky::new(7);
        let mut modes = Vec::new();
        for minute in (12 * 60)..(24 * 60) {
            let light = SkyLight::at(at(100, 0, minute), lat, DEFAULT_SUN_COLOUR, &sky);
            if modes.last() != Some(&light.mode) {
                modes.push(light.mode);
            }
            let step = SkyLight::at(stepped(light.time), lat, DEFAULT_SUN_COLOUR, &sky);
            assert_eq!(light.light_dir, step.light_dir);
        }
        assert_eq!(modes, [LightMode::Day, LightMode::Golden, LightMode::Night]);
        assert_eq!(stepped(at(3, 7, 59)), at(3, 7, 50));
        assert_eq!(stepped(at(3, 7, 50)), at(3, 7, 50));
    }

    /// Surfaces are lit by the sun until the end of twilight, never from
    /// below the horizon, then by the moon while it is up, then by nothing.
    #[test]
    fn the_light_comes_from_the_sun_then_the_moon() {
        let sun = |elevation_mdeg| Sun {
            azimuth_mdeg: 270_000,
            elevation_mdeg,
        };
        let moon = |elevation_mdeg| Moon {
            azimuth_mdeg: 90_000,
            elevation_mdeg,
            phase_permille: 500,
        };
        let from_the_sun = light_dir(sun(30_000), moon(20_000));
        assert_eq!(from_the_sun, sun_vector(sun(30_000)));
        let twilight = light_dir(sun(NIGHT_BELOW_MDEG), moon(20_000));
        assert_eq!(twilight, sun_vector(sun(LOWEST_LIGHT_MDEG)));
        let moonlit = light_dir(sun(NIGHT_BELOW_MDEG - 1), moon(20_000));
        assert_eq!(moonlit, dome_vector(90_000, 20_000));
        assert_eq!(light_dir(sun(-30_000), moon(-1)), Vec3::Y);
    }

    /// Torches light at dusk and go out after dawn.
    #[test]
    fn torches_light_at_dusk() {
        let lat = DEFAULT_LATITUDE_MDEG;
        let sky = Sky::new(7);
        let noon = SkyLight::at(at(100, 12, 0), lat, DEFAULT_SUN_COLOUR, &sky);
        let midnight = SkyLight::at(at(100, 0, 0), lat, DEFAULT_SUN_COLOUR, &sky);
        assert!(!noon.torches_lit && midnight.torches_lit);
        assert!(noon.stars.is_empty());
        // Lit before the sun is down, as golden light begins.
        let dusk = (12 * 60..24 * 60)
            .map(|m| SkyLight::at(at(100, 0, m), lat, DEFAULT_SUN_COLOUR, &sky))
            .find(|l| l.torches_lit)
            .unwrap();
        assert!(dusk.sun.elevation_mdeg > SUNRISE_ELEVATION_MDEG);
        assert_eq!(dusk.mode, LightMode::Golden);
    }

    /// The night's stars are the sky's: four Akstada and ten minors, each
    /// a cluster of points, fixed for a moment and turning westward.
    #[test]
    fn the_nights_stars_turn_with_the_sky() {
        let lat = DEFAULT_LATITUDE_MDEG;
        let sky = Sky::new(7);
        let night = SkyLight::at(at(100, 0, 0), lat, DEFAULT_SUN_COLOUR, &sky);
        assert_eq!(night.stars.len(), 4 * 4 + 10 * 2);
        let main = |s: &&Star| s.brightness == Brightness::Primary;
        assert_eq!(night.stars.iter().filter(main).count(), 4);
        assert_eq!(
            night.stars,
            SkyLight::at(at(100, 0, 0), lat, DEFAULT_SUN_COLOUR, &sky).stars
        );
        // An hour on, a star on the meridian has moved west (toward -x).
        let at_sidereal = |ra, dec, sidereal| sky_turn(sidereal, lat) * celestial(ra, dec);
        let on_meridian = at_sidereal(30.0, 20.0, 30.0);
        let later = at_sidereal(30.0, 20.0, 45.0);
        assert!(on_meridian.x.abs() < 1e-5 && later.x < -0.1);
        // The pole star stays put.
        let pole = at_sidereal(0.0, 90.0, 0.0);
        assert!((pole - at_sidereal(0.0, 90.0, 200.0)).length() < 1e-5);
        assert!((pole.y - (45f32).to_radians().sin()).abs() < 1e-4 && pole.z < 0.0);
        // Another night shows another set.
        let mut next = sky.clone();
        next.turn();
        let other = SkyLight::at(at(101, 0, 0), lat, DEFAULT_SUN_COLOUR, &next);
        assert_ne!(night.stars, other.stars);
    }

    /// The field is the game's own, the same each time it is asked for, and
    /// as thick in one part of the sky as in another.
    #[test]
    fn the_field_of_stars_is_even_and_the_games_own() {
        let field = background_stars(7, 3_000);
        assert_eq!(field.len(), 3_000);
        assert_eq!(field, background_stars(7, 3_000));
        assert_ne!(field, background_stars(8, 3_000));
        for star in &field {
            assert!((star.dir.length() - 1.0).abs() < 1e-4);
            assert_eq!(star.brightness, Brightness::Field);
        }
        // Within 30 degrees of anywhere is 6.7% of the sphere: 201 stars.
        for ra in [0.0, 90.0, 180.0, 270.0] {
            for dec in [-90.0, -40.0, 0.0, 40.0, 90.0] {
                let near = 30f32.to_radians().cos();
                let here = celestial(ra, dec);
                let count = field.iter().filter(|s| s.dir.dot(here) > near).count();
                assert!((150..=255).contains(&count), "{ra} {dec}: {count}");
            }
        }
    }

    /// The world's clock sets the surfaces' mode and light: night at
    /// midnight, the day's sun at noon.
    #[test]
    fn the_clock_sets_the_surface_light() {
        use crate::InsertWorld;
        let mut app = App::new();
        app.init_resource::<SurfaceLighting>()
            .add_systems(Update, update_sky_light);
        let mut world = crate::load_built_in_world().unwrap();
        world.hour = 0;
        world.minute = 0;
        app.insert_world(world);
        app.update();
        let lighting = *app.world().resource::<SurfaceLighting>();
        let light = app.world().resource::<SkyLight>().clone();
        assert_eq!(lighting.mode, LightMode::Night);
        assert_eq!(lighting.sun_dir, light.light_dir);
        assert!(light.torches_lit);
        let clear = light.weather.is_none_or(|w| !clouded(w.sky));
        assert_eq!(light.stars.is_empty(), !clear);
        app.world_mut().resource_mut::<GameWorld>().0.hour = 12;
        app.update();
        let lighting = *app.world().resource::<SurfaceLighting>();
        let noon = app.world().resource::<SkyLight>().clone();
        let day = if noon.weather.is_some_and(|w| clouded(w.sky)) {
            LightMode::Overcast
        } else {
            LightMode::Day
        };
        assert_eq!(lighting.mode, day);
        assert!(lighting.sun_dir.y > 0.3);
        assert!(app.world().resource::<SkyLight>().stars.is_empty());
    }

    /// The bundled climates load, and under cloud the day is overcast and
    /// the night starless, with the haze closing in as visibility drops.
    #[test]
    fn the_weather_sets_overcast_and_the_haze() {
        let climates = Climates::parse(WEATHER_RON).unwrap();
        let world = crate::load_built_in_world().unwrap();
        assert_eq!(climates.check_regions(&world.regions), Ok(()));
        let light = SkyLight::of(&world, Some(&climates));
        assert_eq!(light.weather, world.party_weather(&climates));
        let lat = DEFAULT_LATITUDE_MDEG;
        let sky = Sky::new(7);
        let w = |sky: SkyState| Weather {
            sky,
            wind_from_deg: 270,
            wind_force: 2,
            visibility: sky.visibility(),
        };
        let noon = SkyLight::at(at(100, 12, 0), lat, DEFAULT_SUN_COLOUR, &sky);
        let night = SkyLight::at(at(100, 0, 0), lat, DEFAULT_SUN_COLOUR, &sky);
        assert_eq!(
            noon.clone().with_weather(Some(w(SkyState::Clear))).mode,
            LightMode::Day
        );
        assert_eq!(
            noon.clone().with_weather(Some(w(SkyState::Rain))).mode,
            LightMode::Overcast
        );
        let cloudy_night = night.clone().with_weather(Some(w(SkyState::Overcast)));
        assert_eq!(cloudy_night.mode, LightMode::Night);
        assert!(cloudy_night.stars.is_empty());
        assert!(!night
            .clone()
            .with_weather(Some(w(SkyState::Haze)))
            .stars
            .is_empty());
        let fog = noon.clone().with_weather(Some(w(SkyState::Fog)));
        assert_eq!(fog.haze_bands, [300.0, 1_000.0, 3_000.0, 8_000.0]);
        assert_eq!(
            noon.with_weather(None).haze_bands,
            haze_bands(Visibility::Clear)
        );
        // The bands close in as visibility drops.
        let order = [
            Visibility::Clear,
            Visibility::Hazy,
            Visibility::Reduced,
            Visibility::Poor,
            Visibility::Fog,
        ];
        for pair in order.windows(2) {
            let (a, b) = (haze_bands(pair[0]), haze_bands(pair[1]));
            assert!((0..4).all(|i| b[i] < a[i]));
        }
    }

    /// Every bundled region's sun colour is a palette colour, and the
    /// default is the sun disc's old colour.
    #[test]
    fn region_sun_colours_are_palette_colours() {
        let palette = Palette::bundled();
        let world = crate::load_built_in_world().unwrap();
        for region in &world.regions {
            assert!(
                colour_on_ramp(&palette, region.sun_colour()).is_some(),
                "{}: {}",
                region.key.key(),
                region.sun_colour()
            );
        }
        let (row, step) = colour_on_ramp(&palette, DEFAULT_SUN_COLOUR).unwrap();
        let ramp = &palette.ramps.ramps[row as usize];
        assert_eq!(ramp.name, "Gold / bronze");
        assert_eq!(step as usize, ramp.steps.len() - 1);
        assert_eq!(colour_on_ramp(&palette, "No Such Colour"), None);
    }
}
