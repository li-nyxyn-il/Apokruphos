//! Where the night's constellations are (night sky plan, step U3): Iyve's
//! figures ([`varif_core::Constellations`]), set on the celestial sphere so
//! that all four of the night's Akstada can be found.
//!
//! - **When.** A night is laid out once, for its midnight, and holds from the
//!   noon the sky turned to the next ([`varif_core::Sky`]). After that only
//!   the sphere turns ([`super::sky_light::sky_turn`]).
//! - **From what.** The game's seed, the night's number and the date, so a
//!   loaded game has the same sky and nothing is saved. It is worked out for
//!   [`LAYOUT_LATITUDE_MDEG`] wherever the party is, so travel never moves
//!   one star against another.
//! - **Akstada** stand across the sky at midnight, well up, apart from each
//!   other and clear of the moon.
//! - **Minor constellations** fill the gaps. One with no figure drawn yet has
//!   a stand-in, the same every night it is up.
//! - **Which way up.** Each is upright at midnight, as it is seen from the
//!   ground, and tilts as it wheels.
//!
//! None of it is a rule: which constellations are up is the core's business.

use bevy::prelude::*;
use varif_core::{
    mix, moon_at, parse_constellations, Akstada, Constellations, Figure, Minor, Rng, Sky, Tier,
    World, WorldTime, MINUTES_PER_DAY, SKY_TURNS_AT_HOUR,
};

use super::sky_light::{dome_vector, height, sidereal_degrees, sky_turn, Brightness, Star};
use crate::game::GameWorld;

/// The constellations file, built into the program.
pub const CONSTELLATIONS_RON: &str = include_str!("../../../../../data/render/constellations.ron");

/// The latitude every night is laid out for: the middle of the map.
pub const LAYOUT_LATITUDE_MDEG: i32 = 40_000;

/// Where the four Akstada stand at midnight, in degrees west of the meridian,
/// and how far each may be moved from there. PLACEHOLDER.
pub const MAJOR_HOUR_ANGLES: [f32; varif_core::MAJORS_PER_NIGHT] = [-75.0, -25.0, 25.0, 75.0];
pub const MAJOR_JITTER: f32 = 5.0;
/// The declinations an Akstada may have. PLACEHOLDER.
pub const MAJOR_DECLINATIONS: [f32; 2] = [15.0, 75.0];
/// The least height of an Akstada's middle at midnight, the least distance
/// between two, and from one to the moon, in degrees. PLACEHOLDER.
pub const MAJOR_HEIGHT: f32 = 25.0;
pub const MAJOR_GAP: f32 = 22.0;
pub const MOON_GAP: f32 = 12.0;
/// The least height of a minor constellation's middle at midnight, and its
/// least distance from an Akstada and from another. PLACEHOLDER.
pub const MINOR_HEIGHT: f32 = 10.0;
pub const MINOR_TO_MAJOR_GAP: f32 = 16.0;
pub const MINOR_GAP: f32 = 10.0;
/// How far a stand-in figure reaches from its middle, in degrees.
/// PLACEHOLDER.
pub const STAND_IN_RADIUS: f32 = 4.5;

/// Tries at a place before the best of them is taken.
const TRIES: u32 = 64;
/// Mixed into the game's seed, so a layout is no other stream of its.
const LAYOUT_SALT: u64 = 0x57A2_1A10_0000_0003;
/// The same, for the minor constellations' stand-ins.
const STAND_IN_SALT: u64 = 0x57A2_1A10_0000_0004;

/// The constellations file, read.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct StarFigures(pub Constellations);

impl Default for StarFigures {
    fn default() -> Self {
        let read = parse_constellations(CONSTELLATIONS_RON);
        StarFigures(read.expect("the built-in constellations file reads"))
    }
}

/// Which constellation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StarSign {
    Major(Akstada),
    Minor(Minor),
}

/// A constellation in its place on the celestial sphere.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub sign: StarSign,
    /// What the constellations file calls it.
    pub title: String,
    pub centre: Vec3,
    /// How far it reaches from its middle, in degrees.
    pub radius: f32,
    pub stars: Vec<Star>,
    /// Lines between stars, by their places in `stars`.
    pub edges: Vec<(usize, usize)>,
}

/// The night's constellations in their places.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct NightLayout {
    /// The Akstada, then the minor constellations, in the sky's order.
    pub placed: Vec<Placed>,
    from: LaidFrom,
}

/// What a layout was worked out from.
#[derive(Clone, Debug, PartialEq)]
struct LaidFrom {
    sky: Sky,
    seed: u64,
    midnight: WorldTime,
}

impl NightLayout {
    pub fn stars(&self) -> impl Iterator<Item = &Star> {
        self.placed.iter().flat_map(|placed| &placed.stars)
    }

    /// The place in [`NightLayout::placed`] of the constellation that `toward`,
    /// a direction on the celestial sphere, points at: the nearest of those
    /// that reach that far from their middles.
    pub fn aimed_at(&self, toward: Vec3) -> Option<usize> {
        let away = |placed: &Placed| degrees_between(placed.centre, toward);
        let placed = self.placed.iter().enumerate();
        placed
            .map(|(i, placed)| (i, away(placed), placed.radius))
            .filter(|(_, away, radius)| away <= radius)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, ..)| i)
    }
}

/// The midnight of the night whose sky is up at `time`: the one after the
/// noon the sky last turned.
pub fn midnight_of(time: WorldTime) -> WorldTime {
    let date = if time.minute >= SKY_TURNS_AT_HOUR * 60 {
        time.date.next_day()
    } else {
        time.date
    };
    WorldTime::new(date, 0, 0)
}

/// Draws places for a constellation's middle until `slack` finds one with
/// nothing wanting, or takes the one that wants least.
fn best_of<T>(mut draw: impl FnMut() -> T, slack: impl Fn(&T) -> f32) -> T {
    let mut best = draw();
    let mut most = slack(&best);
    for _ in 1..TRIES {
        if most >= 0.0 {
            break;
        }
        let next = draw();
        let has = slack(&next);
        if has > most {
            (best, most) = (next, has);
        }
    }
    best
}

fn degrees_between(a: Vec3, b: Vec3) -> f32 {
    a.dot(b).clamp(-1.0, 1.0).acos().to_degrees()
}

/// The night of `sky` laid out for `midnight`, in a game of `seed`.
pub fn lay_out(data: &Constellations, sky: &Sky, seed: u64, midnight: WorldTime) -> NightLayout {
    let mut rng = Rng::new(mix(seed ^ LAYOUT_SALT) ^ mix(u64::from(sky.night())));
    // Even from 0 to 1.
    let mut unit = move || (rng.next_u64() >> 40) as f32 / (1u32 << 24) as f32;
    // All of it is worked out as it is seen at midnight, then put on the
    // celestial sphere.
    let turn = sky_turn(sidereal_degrees(midnight), LAYOUT_LATITUDE_MDEG);
    // The same, but by hour angle west of the meridian.
    let by_hour = sky_turn(0.0, LAYOUT_LATITUDE_MDEG);
    let moon = moon_at(midnight, LAYOUT_LATITUDE_MDEG);
    let moon = dome_vector(moon.azimuth_mdeg, moon.elevation_mdeg);

    let majors = best_of(
        || {
            MAJOR_HOUR_ANGLES.map(|hour| {
                let hour = hour + (unit() * 2.0 - 1.0) * MAJOR_JITTER;
                let [low, high] = MAJOR_DECLINATIONS;
                by_hour * super::sky_light::celestial(-hour, low + unit() * (high - low))
            })
        },
        |at| {
            let mut slack = f32::INFINITY;
            for (i, &a) in at.iter().enumerate() {
                slack = slack
                    .min(height(a) - MAJOR_HEIGHT)
                    .min(degrees_between(a, moon) - MOON_GAP);
                for &b in &at[..i] {
                    slack = slack.min(degrees_between(a, b) - MAJOR_GAP);
                }
            }
            slack
        },
    );
    let mut minors: Vec<Vec3> = Vec::new();
    for _ in sky.minors() {
        let low = MINOR_HEIGHT.to_radians().sin();
        let next = best_of(
            || {
                // Even in height is even over a sphere.
                let (up, around) = (low + unit() * (1.0 - low), unit() * std::f32::consts::TAU);
                let out = (1.0 - up * up).sqrt();
                Vec3::new(out * around.cos(), up, out * around.sin())
            },
            |&at| {
                let from_majors = majors
                    .iter()
                    .map(|&major| degrees_between(at, major) - MINOR_TO_MAJOR_GAP);
                let from_minors = minors
                    .iter()
                    .map(|&minor| degrees_between(at, minor) - MINOR_GAP);
                let from_moon = degrees_between(at, moon) - MOON_GAP;
                from_majors.chain(from_minors).fold(from_moon, f32::min)
            },
        );
        minors.push(next);
    }

    let majors = sky.majors().iter().zip(majors).map(|(&akstada, at)| {
        let number = Akstada::ALL.iter().position(|&a| a == akstada);
        let number = number.unwrap_or_default() as u32;
        place(
            StarSign::Major(akstada),
            number,
            data.major(akstada),
            at,
            turn,
        )
    });
    let minors = sky.minors().iter().zip(minors).map(|(&minor, at)| {
        let stand_in;
        let figure = match data.minor(minor) {
            Some(figure) => figure,
            None => {
                stand_in = stand_in_for(minor);
                &stand_in
            }
        };
        let number = Akstada::ALL.len() as u32 + u32::from(minor.0);
        place(StarSign::Minor(minor), number, figure, at, turn)
    });
    NightLayout {
        placed: majors.chain(minors).collect(),
        from: LaidFrom {
            sky: sky.clone(),
            seed,
            midnight,
        },
    }
}

/// `figure` with its middle toward `at`, as it is seen at midnight, put on
/// the celestial sphere that `turn` brings into view. `number` is the
/// constellation's own.
fn place(sign: StarSign, number: u32, figure: &Figure, at: Vec3, turn: Mat3) -> Placed {
    // The flat page the figure is drawn on, facing whoever looks at it.
    let right = at.cross(Vec3::Y).normalize_or(Vec3::X);
    let up = right.cross(at);
    let reach = figure.angular_radius_deg.to_radians().tan();
    let hang = Vec2::from_angle(figure.rest_deg.to_radians());
    let to_sphere = turn.transpose();
    let stars = figure.stars.iter().zip(0..).map(|(star, i)| {
        let on_page = hang.rotate(Vec2::new(star.u, star.v)) * reach;
        let dir = (at + right * on_page.x + up * on_page.y).normalize();
        Star {
            dir: to_sphere * dir,
            brightness: match star.tier {
                Tier::Primary => Brightness::Primary,
                Tier::Secondary => Brightness::Secondary,
            },
            seed: number << 8 | i,
        }
    });
    Placed {
        sign,
        title: figure.title.clone(),
        centre: to_sphere * at,
        radius: figure.angular_radius_deg,
        stars: stars.collect(),
        edges: figure.edges.clone(),
    }
}

/// Three to five stars in a crooked line, for a minor constellation that is
/// not drawn yet. PLACEHOLDER until it is.
fn stand_in_for(minor: Minor) -> Figure {
    let mut rng = Rng::new(mix(STAND_IN_SALT ^ u64::from(minor.0)));
    let mut unit = move || (rng.next_u64() >> 40) as f32 / (1u32 << 24) as f32;
    let count = 3 + (unit() * 3.0) as usize;
    let lean = unit() * std::f32::consts::TAU;
    let stars = (0..count).map(|i| {
        let along = i as f32 / (count - 1) as f32 * 1.8 - 0.9;
        let aside = (unit() - 0.5) * 0.8;
        let at = Vec2::from_angle(lean).rotate(Vec2::new(along, aside));
        varif_core::FigureStar {
            u: at.x.clamp(-1.0, 1.0),
            v: at.y.clamp(-1.0, 1.0),
            tier: Tier::Secondary,
        }
    });
    Figure {
        // "the Lantern", with a capital as the drawn figures have.
        title: minor.name().replacen("the ", "The ", 1),
        note: String::new(),
        angular_radius_deg: STAND_IN_RADIUS,
        stars: stars.collect(),
        edges: (1..count).map(|i| (i - 1, i)).collect(),
        rest_deg: 0.0,
        variants: Default::default(),
    }
}

/// Lays the night out when a new one begins, or another game is loaded.
pub(crate) fn update_night_layout(
    mut commands: Commands,
    world: Option<Res<GameWorld>>,
    figures: Res<StarFigures>,
    layout: Option<Res<NightLayout>>,
) {
    let Some(world) = world else {
        return;
    };
    let world: &World = &world.0;
    let (sky, seed) = (&world.sky, world.game_seed());
    let midnight = midnight_of(world.world_time());
    let is_laid = layout.is_some_and(|layout| {
        let from = &layout.from;
        from.seed == seed && from.midnight == midnight && from.sky == *sky
    });
    if !is_laid {
        commands.insert_resource(lay_out(&figures.0, sky, seed, midnight));
    }
}

// The clock's minutes start at midnight, and noon is one of them.
const _: () = assert!(SKY_TURNS_AT_HOUR * 60 < MINUTES_PER_DAY);

#[cfg(test)]
mod tests {
    use super::*;
    use varif_core::{Date, DAYS_PER_YEAR};

    fn figures() -> Constellations {
        StarFigures::default().0
    }

    /// `count` nights of a game of `seed`, each with its midnight.
    fn nights(seed: u64, count: u32) -> impl Iterator<Item = (NightLayout, WorldTime)> {
        let data = figures();
        let mut sky = Sky::new(seed);
        let mut date = Date {
            year: 1,
            day_of_year: 0,
        };
        (0..count).map(move |_| {
            let midnight = WorldTime::new(date, 0, 0);
            let laid = lay_out(&data, &sky, seed, midnight);
            sky.turn();
            date = date.next_day();
            (laid, midnight)
        })
    }

    fn is_major(placed: &&Placed) -> bool {
        matches!(placed.sign, StarSign::Major(_))
    }

    /// Every night, all four Akstada are well up at midnight wherever the
    /// party is, and none is over another or by the moon.
    #[test]
    fn the_akstada_are_up_apart_and_clear_of_the_moon() {
        for (laid, midnight) in nights(7, 4_000) {
            let majors: Vec<_> = laid.placed.iter().filter(is_major).collect();
            assert_eq!(majors.len(), 4);
            for (latitude, spare) in [(33_000, 7.0), (40_000, 0.01), (46_000, 7.0)] {
                let turn = sky_turn(sidereal_degrees(midnight), latitude);
                let moon = moon_at(midnight, latitude);
                let moon = dome_vector(moon.azimuth_mdeg, moon.elevation_mdeg);
                for major in &majors {
                    let at = turn * major.centre;
                    assert!(height(at) >= MAJOR_HEIGHT - spare, "{midnight:?} {major:?}");
                    assert!(degrees_between(at, moon) >= MOON_GAP - 0.1, "{midnight:?}");
                }
            }
            for (i, a) in majors.iter().enumerate() {
                for b in &majors[..i] {
                    let gap = degrees_between(a.centre, b.centre);
                    assert!(gap >= MAJOR_GAP - 0.01, "{midnight:?}: {gap}");
                }
            }
        }
    }

    /// The ten minor constellations are up and keep to the gaps.
    #[test]
    fn the_minor_constellations_fill_the_gaps() {
        for (laid, midnight) in nights(11, 1_000) {
            let turn = sky_turn(sidereal_degrees(midnight), LAYOUT_LATITUDE_MDEG);
            let moon = moon_at(midnight, LAYOUT_LATITUDE_MDEG);
            let moon = dome_vector(moon.azimuth_mdeg, moon.elevation_mdeg);
            assert_eq!(laid.placed.len(), 14);
            for (i, minor) in laid.placed.iter().enumerate().skip(4) {
                assert!(matches!(minor.sign, StarSign::Minor(_)));
                assert!((3..=5).contains(&minor.stars.len()));
                assert!(height(turn * minor.centre) >= MINOR_HEIGHT - 0.01);
                assert!(degrees_between(turn * minor.centre, moon) >= MOON_GAP - 0.01);
                for other in &laid.placed[..i] {
                    let least = if is_major(&other) {
                        MINOR_TO_MAJOR_GAP
                    } else {
                        MINOR_GAP
                    };
                    assert!(degrees_between(minor.centre, other.centre) >= least - 0.01);
                }
            }
        }
    }

    /// Looked straight at in the middle of the night, a figure is as Iyve
    /// drew it: upright, not mirrored, and as wide as the file says, in the
    /// north and in the south. The Chisel hangs blade down.
    #[test]
    fn figures_are_seen_as_they_are_drawn() {
        let data = figures();
        let (mut north, mut south, mut chisels) = (0, 0, 0);
        for (laid, midnight) in nights(3, 200) {
            let turn = sky_turn(sidereal_degrees(midnight), LAYOUT_LATITUDE_MDEG);
            for placed in laid.placed.iter().filter(is_major) {
                let StarSign::Major(akstada) = placed.sign else {
                    unreachable!()
                };
                let figure = data.major(akstada);
                let centre = turn * placed.centre;
                let eye = Transform::default().looking_to(centre, Vec3::Y);
                let view = eye.to_matrix().inverse();
                let hung = if akstada == Akstada::Chisel {
                    -1.0
                } else {
                    1.0
                };
                for (star, drawn) in placed.stars.iter().zip(&figure.stars) {
                    let seen = view.transform_vector3(turn * star.dir);
                    let seen = seen.truncate() / -seen.z;
                    let reach = figure.angular_radius_deg.to_radians().tan();
                    let drawn = Vec2::new(drawn.u, drawn.v) * reach * hung;
                    assert!((seen - drawn).length() < 1e-4, "{akstada:?}");
                }
                assert_eq!(placed.edges, figure.edges);
                *(if centre.z < 0.0 {
                    &mut north
                } else {
                    &mut south
                }) += 1;
                chisels += u32::from(akstada == Akstada::Chisel);
            }
        }
        assert!(north > 50 && south > 50 && chisels > 5, "{north} {south}");
    }

    /// A minor constellation with no figure looks the same each night it is
    /// up, and like no other.
    #[test]
    fn a_stand_in_is_always_the_same() {
        let all: Vec<Figure> = Minor::all().map(stand_in_for).collect();
        for (i, (figure, minor)) in all.iter().zip(Minor::all()).enumerate() {
            assert_eq!(*figure, stand_in_for(minor));
            assert!(all[..i].iter().all(|other| other.stars != figure.stars));
        }
    }

    /// The layout the game draws, by the world's own clock.
    fn laid_for(world: &World) -> NightLayout {
        let mut app = App::new();
        app.init_resource::<StarFigures>()
            .insert_resource(GameWorld(world.clone()))
            .add_systems(Update, update_night_layout);
        app.update();
        app.world().resource::<NightLayout>().clone()
    }

    /// The figures keep their places from noon to noon, over midnight and
    /// over New Year, and in a game saved and loaded; then the next night's
    /// come.
    #[test]
    fn a_night_keeps_its_layout() {
        let mut world = crate::load_built_in_world().unwrap();
        for day in [100, DAYS_PER_YEAR - 1] {
            world.date.day_of_year = day;
            (world.hour, world.minute) = (12, 0);
            let evening = laid_for(&world);
            let saved = ron::to_string(&world.sky).unwrap();
            let mut after = world.clone();
            after.date = world.date.next_day();
            (after.hour, after.minute) = (11, 59);
            after.sky = ron::from_str(&saved).unwrap();
            assert_eq!(laid_for(&after), evening);
            after.sky.turn();
            (after.hour, after.minute) = (12, 0);
            assert_ne!(laid_for(&after).placed, evening.placed);
        }
    }

    /// It is laid out once, and not again as the minutes pass.
    #[test]
    fn a_night_is_laid_out_once() {
        #[derive(Resource, Default)]
        struct Times(u32);
        let mut app = App::new();
        let mut world = crate::load_built_in_world().unwrap();
        (world.hour, world.minute) = (22, 0);
        app.init_resource::<StarFigures>()
            .init_resource::<Times>()
            .insert_resource(GameWorld(world))
            .add_systems(Update, update_night_layout)
            .add_systems(
                PostUpdate,
                |layout: Res<NightLayout>, mut times: ResMut<Times>| {
                    times.0 += u32::from(layout.is_changed());
                },
            );
        for minute in 0..10 {
            app.world_mut().resource_mut::<GameWorld>().0.minute = minute;
            app.update();
        }
        assert_eq!(app.world().resource::<Times>().0, 1);
    }
}
