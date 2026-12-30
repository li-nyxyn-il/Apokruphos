//! Clouds (implementation plan of 21 Dec 2026, step H1; volumes, 30 Dec 2026):
//! how much of the sky each weather covers, where its clouds stand, how they
//! drift, and their shadows on the sunlit ground. [`super::volumes`] draws the
//! clouds themselves, as deep as they are.
//!
//! - **One cover, two readers.** [`cloud_noise`] is how thick the clouds are
//!   over each place, on a grid of quarter-metre texels. The volumes are
//!   thickest where it is, and the surface pass reads it where the light
//!   reaching a ground texel came through them. So the ground is in a cloud's
//!   shadow when that cloud covers the sun.
//! - **Whole texels.** The wind and the sun's angle move the shadows by a
//!   whole number of ground texels, so a texel is in shadow or out of it.
//! - **The same sky for the same seed and hour.** The clouds' pattern comes
//!   from the seed, the place and the weather epoch ([`cloud_seed`]); how far
//!   it has drifted is the sum of the epoch's winds ([`wind_run`]). Between
//!   clock steps the view glides to the new place ([`Clouds::glide`]).
//! - **And they go on by themselves.** The clock may stand still while the
//!   player looks about, and the sky should not: the wind carries the clouds
//!   on in real time as well ([`Clouds::blow`]), for the eye alone.
//! - Their foot is so far above the lowlands, wherever the party is: a
//!   mountain stands up through them.
//!
//! Nothing here writes to the world (D4).

use bevy::prelude::*;
use varif_core::{derive, SkyState, Weather, WorldTime, EPOCH_HOURS, MINUTES_PER_HOUR};

use super::ground::GroundOrigin;
use super::lighting::LightingState;
use super::sky_light::{clouded, SkyLight};
use super::strategy::StrategyView;
use super::surface::{hash_u32, origin_texels, TERRAIN_TEXELS_PER_METRE};
use super::volumes::AirWorks;
use crate::game::Mode;

/// How much of the sun or moon comes through the deck: past its edge,
/// through its thin edge, and through the rest. PLACEHOLDER.
pub const CLOUD_LETS_THROUGH: [f32; 4] = [1.0, 0.65, 0.35, 0.35];

/// The least sine of the light's elevation, and the least height over the
/// ground, that the shadows are thrown by, so they stay near the clouds.
/// PLACEHOLDER.
pub const LOWEST_LIGHT: f32 = 0.15;
pub const LOWEST_FOOT: f32 = 200.0;

/// How much faster than the wind the clouds are carried by real time, so that
/// they are seen to move, how many times a second, and how soon their height
/// over the ground follows the party up a slope, in seconds. PLACEHOLDER.
pub const CLOUDS_HURRY: f64 = 5.0;
pub const CLOUD_TICKS: f64 = 12.0;
const HEIGHT_SECONDS: f64 = 4.0;

/// Seconds the view takes to cover about two thirds of the way to where the
/// clock says the clouds are. PLACEHOLDER.
pub const CLOUD_GLIDE_SECONDS: f64 = 60.0;

/// Further than this from where they should be, in metres, the clouds are
/// put there at once: the clock has jumped. PLACEHOLDER.
pub const CLOUD_JUMP: f64 = 3_000.0;

/// What clouds a sky has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Deck {
    /// The noise at which a cloud's thin edge, its body and its thick middle
    /// begin, 0 to 1: how its shadow is cast.
    pub edges: [f32; 3],
    /// The noise at which the clouds begin and at which they are thickest, and
    /// how thick they are everywhere, 0 to 1.
    pub cover: [f32; 3],
    /// How high their foot is above the lowlands and how high the tallest
    /// stand, in metres.
    pub base: f32,
    pub depth: f32,
    /// How much the thick of them hides, and the rain or snow under them, by
    /// the metre.
    pub thick: f32,
    pub rains: f32,
    /// How bright they are beside the sky's own light.
    pub bright: f32,
}

/// The clouds of `sky`: none when it is clear; scattered fair-weather clouds
/// in haze; a closed deck in the rest, low in rain and snow and towering in a
/// storm. Fog hides the sky, so it has none either. PLACEHOLDER numbers.
pub fn deck(sky: SkyState) -> Option<Deck> {
    let closed = |thickest, everywhere| Deck {
        edges: [0.0, 0.0, thickest],
        cover: [0.3, thickest + 0.12, everywhere],
        base: 1_300.0,
        depth: 900.0,
        thick: 0.006,
        rains: 0.0,
        bright: 1.0,
    };
    Some(match sky {
        SkyState::Clear | SkyState::Fog => return None,
        SkyState::Haze => Deck {
            edges: [0.54, 0.58, 0.68],
            cover: [0.5, 0.66, 0.0],
            base: 1_500.0,
            depth: 1_300.0,
            ..closed(0.0, 0.0)
        },
        SkyState::Overcast => closed(0.52, 0.5),
        SkyState::Snow => Deck {
            base: 900.0,
            rains: 0.0005,
            ..closed(0.56, 0.6)
        },
        SkyState::Rain => Deck {
            base: 900.0,
            depth: 1_400.0,
            rains: 0.0005,
            bright: 0.65,
            ..closed(0.46, 0.6)
        },
        SkyState::Storm => Deck {
            base: 800.0,
            depth: 4_500.0,
            rains: 0.0009,
            bright: 0.3,
            ..closed(0.42, 0.55)
        },
    })
}

/// The clouds' three colours in `light`, linear: in shadow, between, and lit
/// by the sun or the moon. With no deck, a mountain's own cloud has them.
/// PLACEHOLDER mix.
pub fn cloud_tones(light: &LightingState, deck: Option<Deck>) -> [Vec3; 3] {
    let look = &light.look;
    let level = look.sky_horizon.dot(Vec3::new(0.2126, 0.7152, 0.0722));
    let grey = look.sky_horizon.lerp(Vec3::splat(level), 0.6);
    let bright = deck.map_or(1.0, |deck| deck.bright);
    let sunlit = look.light * (0.5 * light.sun_show);
    [0.62, 1.0, 1.25].map(|tone| {
        let lit = sunlit * ((tone - 0.62) / 0.63);
        ((grey * tone + lit) * bright).min(Vec3::ONE)
    })
}

/// Metres a second of a wind of `force` on the Beaufort scale. The deck
/// always moves a little: a calm on the ground is force 1 up there.
pub fn cloud_speed(force: u8) -> f64 {
    0.836 * f64::from(force.max(1)).powf(1.5)
}

/// The wind of `weather` where the clouds are, in metres a second (x east, z
/// south).
pub fn wind_metres(weather: Option<Weather>) -> [f64; 2] {
    let Some(weather) = weather else {
        return [0.0; 2];
    };
    let speed = cloud_speed(weather.wind_force);
    // It blows toward the opposite of where it comes from.
    let toward = (f64::from(weather.wind_from_deg) + 180.0).to_radians();
    [toward.sin() * speed, -toward.cos() * speed]
}

/// How far the clouds have drifted since the weather epoch began, in metres
/// (x east, z south), at `time`: the whole hours of `winds` before the
/// clock's hour, and the minutes of the last.
pub fn wind_run(winds: &[Weather], time: WorldTime) -> [f64; 2] {
    let last = winds.len().saturating_sub(1);
    winds.iter().enumerate().fold([0.0, 0.0], |[x, z], (i, w)| {
        let minutes = if i < last {
            MINUTES_PER_HOUR
        } else {
            time.minute % MINUTES_PER_HOUR
        };
        let [east, south] = wind_metres(Some(*w));
        let seconds = f64::from(minutes) * 60.0;
        [x + east * seconds, z + south * seconds]
    })
}

/// The pattern of the deck over `place` in the weather epoch of absolute
/// hour `hour`, in the game of `seed`. It has a domain of its own, so it
/// moves no other draw.
pub fn cloud_seed(seed: u64, place: &str, hour: u64) -> u32 {
    const DOMAIN_CLOUDS: u64 = 0x434c_4f55_4453_0001;
    let place = place.bytes().fold(0_u64, |h, b| {
        h.wrapping_mul(0x0000_0100_0000_01B3) ^ u64::from(b)
    });
    derive(seed, DOMAIN_CLOUDS, &[place, hour / EPOCH_HOURS]) as u32
}

/// The clouds over the 3D view now.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct Clouds {
    /// `None` when the sky draws no clouds.
    pub deck: Option<Deck>,
    pub seed: u32,
    /// How far they have drifted, in metres (x east, z south).
    pub drift: [f64; 2],
    /// How much of that is by real time, not by the clock's.
    pub blown: [f64; 2],
    /// Seconds since real time last moved them.
    waited: f64,
    /// How high their foot is over the ground the party is on, in metres.
    pub height: f32,
    /// From a ground texel to where its light comes through the deck, in
    /// metres.
    pub toward_light: Vec2,
    /// True when the deck lets the sun or moon through its gaps, and so
    /// casts shadows. A closed deck dims all the light alike
    /// ([`under_cloud`](super::lighting::LightLook::under_cloud)).
    pub casts: bool,
}

/// How far across from the ground the light from direction `dir` comes through
/// clouds whose foot is `height` over it, in metres.
pub fn cloud_reach(dir: Vec3, height: f32) -> Vec2 {
    Vec2::new(dir.x, dir.z) * (height.max(LOWEST_FOOT) / dir.y.max(LOWEST_LIGHT))
}

fn texels(metres: f64) -> i32 {
    (metres * f64::from(TERRAIN_TEXELS_PER_METRE)).round() as i32
}

impl Clouds {
    /// The clouds of `sky`, where the clock has them.
    pub fn of(sky: &SkyLight) -> Clouds {
        let state = sky.weather.map(|w| w.sky);
        let deck_of = state.and_then(deck);
        let height = deck_of.map_or(0.0, |deck| deck.base);
        Clouds {
            deck: deck_of,
            blown: [0.0; 2],
            waited: 0.0,
            height,
            seed: sky.cloud_seed,
            drift: sky.wind_run,
            toward_light: cloud_reach(sky.key_dir, height),
            casts: state.is_some_and(|s| deck(s).is_some() && !clouded(s)),
        }
    }

    /// These clouds, `seconds` after `before` was drawn: on their way from
    /// there to where the clock has them.
    pub fn glide(self, before: &Clouds, seconds: f64) -> Clouds {
        let by_the_clock = |i: usize| before.drift[i] - before.blown[i];
        let [dx, dz] = [
            self.drift[0] - by_the_clock(0),
            self.drift[1] - by_the_clock(1),
        ];
        if self.seed != before.seed || before.deck.is_none() || dx.hypot(dz) > CLOUD_JUMP {
            return self;
        }
        let left = (-seconds / CLOUD_GLIDE_SECONDS).exp();
        Clouds {
            drift: [self.drift[0] - dx * left, self.drift[1] - dz * left],
            ..self
        }
    }

    /// These clouds, whose `drift` is the clock's alone, carried on from
    /// `before` by a wind of `metres` a second for `seconds` of real time.
    fn blow(self, before: &Clouds, metres: [f64; 2], seconds: f64) -> Clouds {
        let waited = before.waited + seconds;
        let ticks = (waited * CLOUD_TICKS).floor() / CLOUD_TICKS;
        let blown = [0, 1].map(|i| before.blown[i] + metres[i] * CLOUDS_HURRY * ticks);
        Clouds {
            drift: [self.drift[0] + blown[0], self.drift[1] + blown[1]],
            blown,
            waited: waited - ticks,
            ..self
        }
    }

    /// These clouds with their foot `height` over the party's ground, coming
    /// to it little by little from where it was `before`.
    fn over(self, before: &Clouds, height: f32, key_dir: Vec3, seconds: f64) -> Clouds {
        let left = (-seconds / HEIGHT_SECONDS).exp() as f32;
        let was = if before.deck.is_some() {
            before.height
        } else {
            height
        };
        // Whole metres, so that standing still leaves the shadows still.
        let near = height + (was - height) * left;
        let height = if (near - height).abs() < 1.0 {
            height
        } else {
            near
        };
        Clouds {
            height,
            toward_light: cloud_reach(key_dir, height),
            ..self
        }
    }

    /// Added to a texel counted from `origin`'s corner, gives the deck's
    /// texel over it.
    pub fn overhead(&self, origin: GroundOrigin) -> IVec2 {
        let corner = origin_texels(origin.0);
        IVec2::new(
            corner.x.wrapping_sub(texels(self.drift[0])),
            corner.y.wrapping_sub(texels(self.drift[1])),
        )
    }

    /// The same for the deck's texel the light reaching it comes through.
    pub fn shading(&self, origin: GroundOrigin) -> IVec2 {
        let shift = self.toward_light;
        self.overhead(origin).wrapping_add(IVec2::new(
            texels(f64::from(shift.x)),
            texels(f64::from(shift.y)),
        ))
    }

    /// The deck's edges as the shaders take them: w is 1 when there is one
    /// to draw.
    pub fn edges(deck: Option<Deck>) -> Vec4 {
        deck.map_or(Vec4::ZERO, |d| Vec3::from_array(d.edges).extend(1.0))
    }
}

/// Moves the clouds on. The strategy map, the title screen and the editor
/// show none.
pub(crate) fn drift_clouds(
    sky: Option<Res<SkyLight>>,
    mode: Option<Res<State<Mode>>>,
    strategy: Option<Res<StrategyView>>,
    time: Res<Time>,
    air: Option<Res<AirWorks>>,
    mut clouds: ResMut<Clouds>,
) {
    let hidden = strategy.is_some_and(|s| s.active)
        || mode.is_some_and(|m| matches!(m.get(), Mode::Title | Mode::Editor));
    let wanted = match sky {
        Some(sky) if !hidden => {
            let seconds = time.delta_secs_f64();
            let wanted = Clouds::of(&sky);
            // How far the party's ground is over the lowlands.
            let up = air.map_or(0.0, |air| air.party_above_lowland());
            let height = wanted.height - up;
            wanted
                .glide(&clouds, seconds)
                .blow(&clouds, wind_metres(sky.weather), seconds)
                .over(&clouds, height, sky.key_dir, seconds)
        }
        _ => Clouds::default(),
    };
    clouds.set_if_neq(wanted);
}

// --- CPU reference functions, as in surface.wesl ----------------------------

fn cloud_corner(x: i32, z: i32, seed: u32) -> f32 {
    let h = hash_u32(
        (x as u32).wrapping_mul(0x9e37_79b1) ^ (z as u32).wrapping_mul(0xc2b2_ae3d) ^ seed,
    );
    (h & 0xffff) as f32 / 65535.0
}

/// One octave of the deck's noise at texel `at`: smooth between the corners
/// of cells `1 << shift` texels wide.
fn cloud_octave(at: IVec2, shift: u32, seed: u32) -> f32 {
    let cell = at >> IVec2::splat(shift as i32);
    let part = (at - (cell << IVec2::splat(shift as i32))).as_vec2() / (1u32 << shift) as f32;
    let t = part * part * (Vec2::splat(3.0) - 2.0 * part);
    let row = |z: i32| {
        let a = cloud_corner(cell.x, z, seed);
        a + (cloud_corner(cell.x + 1, z, seed) - a) * t.x
    };
    let a = row(cell.y);
    a + (row(cell.y + 1) - a) * t.y
}

/// How thick the deck is at its texel `at`, 0 to 1: four octaves, cells of
/// 1024 m down to 128 m. PLACEHOLDER.
pub fn cloud_noise(at: IVec2, seed: u32) -> f32 {
    cloud_octave(at, 12, seed) * 0.45
        + cloud_octave(at, 11, seed ^ 0x51) * 0.3
        + cloud_octave(at, 10, seed ^ 0xa2) * 0.15
        + cloud_octave(at, 9, seed ^ 0xf3) * 0.1
}

/// How many of `edges` the deck is past at `at`: 0 is open sky.
pub fn cloud_level(at: IVec2, seed: u32, edges: Vec3) -> usize {
    let n = cloud_noise(at, seed);
    edges.to_array().iter().filter(|&&edge| n >= edge).count()
}

#[cfg(test)]
mod tests {
    use super::super::sky_light::WEATHER_RON;
    use super::super::surface::{
        PixelBaseUniform, SurfaceFinishes, SurfaceLighting, SURFACE_SHADER_SOURCE,
    };
    use super::super::tests::view3d_app;
    use super::super::volumes::AirFrame;
    use super::*;
    use crate::game::clock::ClockHeld;
    use crate::game::GameWorld;
    use varif_core::{ChunkCoord, Climates, World};

    const ORIGIN: GroundOrigin = GroundOrigin(ChunkCoord { x: 3, y: -2 });

    /// The built-in world under `sky` at noon of day 150.
    fn world(sky: SkyState) -> World {
        let mut world = crate::load_built_in_world().unwrap();
        world.date.day_of_year = 150;
        world.hour = 12;
        world.weather_override = Some(sky);
        world
    }

    fn clouds(world: &World) -> Clouds {
        let climates = Climates::parse(WEATHER_RON).unwrap();
        Clouds::of(&SkyLight::of(world, Some(&climates)))
    }

    /// How much of the light reaches the ground texel `at` metres from the
    /// origin, as the surface shader reads its uniform.
    fn light_on(clouds: &Clouds) -> impl Fn(Vec2) -> f32 {
        let u = PixelBaseUniform::from_lighting(
            &SurfaceLighting::default(),
            ORIGIN.0,
            &SurfaceFinishes::default(),
        )
        .with_clouds(clouds, ORIGIN.0);
        move |at| {
            if u.cloud_edges.w < 0.5 {
                return 1.0;
            }
            let texel = (at * TERRAIN_TEXELS_PER_METRE).floor().as_ivec2();
            let deck = texel + IVec2::new(u.cloud_at.x, u.cloud_at.y);
            CLOUD_LETS_THROUGH[cloud_level(deck, u.cloud_at.z as u32, u.cloud_edges.truncate())]
        }
    }

    /// Ground points a texel apart along `metres` of a line.
    fn line(metres: i32) -> impl Iterator<Item = Vec2> {
        (0..metres * 4).map(|i| Vec2::new(i as f32 * 0.25 + 0.1, 40.1))
    }

    #[test]
    fn the_same_seed_and_hour_draw_the_same_sky() {
        let now = world(SkyState::Haze);
        assert_eq!(clouds(&now), clouds(&now.clone()));
        let mut later = now.clone();
        later.hour = 13;
        let (a, b) = (clouds(&now), clouds(&later));
        assert_eq!(a.seed, b.seed, "one epoch, one pattern");
        assert_ne!(a.drift, b.drift, "an hour's wind moves it");
        let next_epoch = varif_core::absolute_hour(now.world_time()) + EPOCH_HOURS;
        let place = "maphlia";
        assert_ne!(cloud_seed(7, place, 0), cloud_seed(8, place, 0));
        assert_ne!(cloud_seed(7, place, 0), cloud_seed(7, "aphlora", 0));
        assert_ne!(cloud_seed(7, place, 0), cloud_seed(7, place, next_epoch));
    }

    /// Clear skies and fog draw no clouds, haze has gaps between them, and
    /// the rest a closed deck.
    #[test]
    fn each_sky_has_its_clouds() {
        for sky in SkyState::ALL {
            let clouds = clouds(&world(sky));
            let Some(deck) = clouds.deck else {
                assert!(matches!(sky, SkyState::Clear | SkyState::Fog), "{sky:?}");
                continue;
            };
            assert!(!matches!(sky, SkyState::Clear | SkyState::Fog), "{sky:?}");
            let mut seen = [0; 4];
            for (x, z) in (0..100).flat_map(|x| (0..100).map(move |z| (x, z))) {
                let at = IVec2::new(x * 317, z * 317);
                seen[cloud_level(at, clouds.seed, Vec3::from_array(deck.edges))] += 1;
            }
            assert!(seen[3] > 0, "{sky:?} has dark middles: {seen:?}");
            let open = seen[0] as f32 / 10_000.0;
            if sky == SkyState::Haze {
                assert!((0.3..0.8).contains(&open), "{open}");
            } else {
                assert_eq!(open, 0.0, "{sky:?}");
                assert!(seen[2] > 0, "{sky:?} is not one flat tone: {seen:?}");
            }
        }
    }

    /// Only a sky with gaps casts cloud shadows, and part of the ground is
    /// always left in the sun.
    #[test]
    fn haze_shades_part_of_the_ground() {
        for sky in SkyState::ALL {
            let clouds = clouds(&world(sky));
            let light = light_on(&clouds);
            let shaded = line(20_000).filter(|&p| light(p) < 1.0).count();
            if sky == SkyState::Haze {
                assert!((8_000..72_000).contains(&shaded), "{shaded}");
            } else {
                assert_eq!(shaded, 0, "{sky:?}");
            }
        }
    }

    /// Whatever the drift and the sun, a shadow's move is a whole number of
    /// texels: the pattern after it is the pattern before, shifted.
    #[test]
    fn the_shadows_move_in_whole_texels() {
        let before = clouds(&world(SkyState::Haze));
        for metres in [0.05, 0.3, 7.77, 1_234.567] {
            let after = Clouds {
                drift: [before.drift[0] + metres, before.drift[1]],
                ..before
            };
            let moved = before.shading(ORIGIN).x - after.shading(ORIGIN).x;
            assert!((f64::from(moved) - metres * 4.0).abs() <= 1.0, "{moved}");
            let (light, light_before) = (light_on(&after), light_on(&before));
            for p in line(600) {
                let from = p - Vec2::X * (moved as f32 * 0.25);
                assert_eq!(light(p), light_before(from));
            }
        }
    }

    /// The ground is in shadow exactly where the cloud drawn over the sun
    /// is, from where it stands.
    #[test]
    fn the_cloud_over_the_sun_is_the_one_that_shades() {
        let world = world(SkyState::Haze);
        let clouds = clouds(&world);
        let key_dir = SkyLight::of(&world, None).key_dir;
        let edges = Clouds::edges(clouds.deck).truncate();
        // The sky's sample along the key light from a point on a texel's
        // corner, against the ground's there; rounding may part them by a
        // texel, so points beside an edge are left out.
        let light = light_on(&clouds);
        let mut both = [0, 0];
        for p in line(4_000).map(|p| p * 4.0).step_by(16) {
            let sky = ((p + cloud_reach(key_dir, clouds.height)) * 4.0)
                .floor()
                .as_ivec2()
                + clouds.overhead(ORIGIN);
            let near = [IVec2::ZERO, IVec2::splat(-2), IVec2::splat(2)]
                .map(|d| cloud_level(sky + d, clouds.seed, edges));
            if near[0] != near[1] || near[0] != near[2] {
                continue;
            }
            assert_eq!(light(p), CLOUD_LETS_THROUGH[near[0]]);
            both[usize::from(near[0] > 0)] += 1;
        }
        assert!(both[0] > 0 && both[1] > 0, "{both:?}");
    }

    /// The clouds go where the wind blows, faster in a stronger wind.
    #[test]
    fn the_clouds_drift_downwind() {
        let wind = |from, force| Weather {
            sky: SkyState::Haze,
            wind_from_deg: from,
            wind_force: force,
            visibility: SkyState::Haze.visibility(),
        };
        let at = |minute| {
            let mut world = world(SkyState::Haze);
            world.minute = minute;
            world.world_time()
        };
        let [x, z] = wind_run(&[wind(270, 4)], at(30));
        assert!(x > 1_000.0 && z.abs() < 1.0, "a west wind blows east");
        let [_, south] = wind_run(&[wind(0, 4)], at(30));
        assert!(south > 1_000.0, "a north wind blows south");
        assert!(wind_run(&[wind(270, 8)], at(30))[0] > x * 2.0);
        assert_eq!(wind_run(&[wind(270, 4)], at(0)), [0.0, 0.0]);
        // The hour's turn carries on from the hour before.
        let whole = wind_run(&[wind(270, 4), wind(90, 1)], at(0));
        assert!((whole[0] - 2.0 * x).abs() < 1.0);
        assert_eq!(wind_run(&[], at(30)), [0.0, 0.0]);
    }

    /// A clock step moves the clouds little by little, and a jump at once.
    #[test]
    fn the_clouds_glide_after_the_clock() {
        let before = clouds(&world(SkyState::Haze));
        let to = |metres: f64| Clouds {
            drift: [before.drift[0] + metres, before.drift[1]],
            ..before
        };
        let moved = |c: Clouds| c.drift[0] - before.drift[0];
        let step = moved(to(400.0).glide(&before, 1.0 / 60.0));
        assert!(step > 0.0 && step < 0.25, "{step}: under a texel a frame");
        assert!((moved(to(400.0).glide(&before, 600.0)) - 400.0).abs() < 0.1);
        assert_eq!(to(5_000.0).glide(&before, 0.01), to(5_000.0));
        let other = Clouds {
            seed: before.seed ^ 1,
            ..to(10.0)
        };
        assert_eq!(other.glide(&before, 0.01), other);
    }

    /// Over the 3D view the clouds are drawn; the map and the title screen
    /// show none, and cast none.
    #[test]
    fn the_map_and_the_title_show_no_clouds() {
        let mut app = view3d_app(1280, 720);
        app.insert_resource(GameWorld(world(SkyState::Haze)));
        app.insert_resource(ORIGIN);
        app.update();
        assert!(app.world().resource::<Clouds>().deck.is_some());
        // The air over the party's ground is ready soon after.
        app.insert_resource(ClockHeld);
        app.world_mut().resource_mut::<AirWorks>().is_drawn = true;
        for _ in 0..3 {
            app.update();
        }
        assert!(app.world().resource::<AirFrame>().look.is_some());
        app.insert_resource(State::new(Mode::Title));
        app.update();
        assert_eq!(*app.world().resource::<Clouds>(), Clouds::default());
        assert!(app.world().resource::<AirFrame>().look.is_none());
        // Out of the title with the party not on the ground, the map opens.
        app.insert_resource(State::new(Mode::Strategic));
        app.update();
        assert!(app.world().resource::<StrategyView>().active);
        assert_eq!(*app.world().resource::<Clouds>(), Clouds::default());
        assert!(app.world().resource::<AirFrame>().look.is_none());
    }

    /// The clouds move while the clock stands still, by whole twelfths of a
    /// second, and the clock's own drift is not lost in it.
    #[test]
    fn the_wind_carries_the_clouds_on_by_real_time() {
        let still = clouds(&world(SkyState::Haze));
        let blow =
            |from: &Clouds, seconds| still.glide(from, seconds).blow(from, [6.0, 0.0], seconds);
        let mut now = still;
        for _ in 0..60 {
            now = blow(&now, 1.0 / 60.0);
        }
        let far = now.drift[0] - still.drift[0];
        assert!((far - 6.0 * CLOUDS_HURRY).abs() < 6.0, "{far}");
        assert_eq!(now.drift[0] - now.blown[0], still.drift[0]);
        assert_eq!(blow(&now, 1e-4).drift, now.drift, "between two ticks");
    }

    /// A mountain is nearer the clouds: their shadows fall less far from them.
    #[test]
    fn the_shadows_fall_by_the_clouds_true_height() {
        let clouds = clouds(&world(SkyState::Haze));
        let dir = Vec3::new(1.0, 1.0, 0.0).normalize();
        let low = clouds.over(&clouds, 1_500.0, dir, 1e6);
        assert!((low.toward_light.x - 1_500.0).abs() < 1.0);
        let high = clouds.over(&low, 600.0, dir, 1e6);
        assert!((high.toward_light.x - 600.0).abs() < 1.0);
        let soon = clouds.over(&low, 600.0, dir, 0.1);
        assert!(soon.height > 1_400.0, "little by little: {}", soon.height);
    }

    /// The surface shader has the numbers this file has.
    #[test]
    fn the_shader_has_the_same_clouds() {
        let [a, b, c, d] = CLOUD_LETS_THROUGH;
        let line = format!("array<f32, 4>({a:?}, {b:?}, {c:?}, {d:?})");
        assert!(SURFACE_SHADER_SOURCE.contains(&line), "{line}");
    }
}
