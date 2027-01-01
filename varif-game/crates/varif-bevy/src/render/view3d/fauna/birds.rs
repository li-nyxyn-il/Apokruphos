//! The birds in the air (Casimir, 30 Dec 2026: birds in the air, and
//! migratory flocks of grackles).
//!
//! - **Grackles.** By the hundred, black, in flocks that swell and fold as they
//!   go. Where they are goes by the date and the place
//!   ([`varif_core::migration`]): in autumn they pass over on their way south
//!   and in spring on their way north, for a few weeks at any one place; in
//!   winter great flocks roam the south, and wheel over their roosts before
//!   dark; in summer there are a few here and there. Ducks go with them.
//! - **The others** are the country's own (Fauna sections 4 and 5): eagles and
//!   the white falcon over Shentz, the red falcon over Ptormia, ravens nearly
//!   everywhere, ducks where it is wet, songbirds low about the party, and an
//!   owl by night in the woods. The high country keeps only an eagle and a few
//!   ravens.
//! - **When.** By day, and not in a storm.
//!
//! They only look alive: no rule knows of them. All are drawn as one mesh, and
//! none smaller than a canvas pixel or two, which would only flicker.
//!
//! PLACEHOLDER: every number, until there are bird models.

use std::f32::consts::{PI, TAU};

use bevy::light::NotShadowCaster;
use bevy::math::DVec2;
use bevy::prelude::*;
use varif_core::migration::{grackles, grackles_roost, Grackles};
use varif_core::{Season, SkyState};

use super::shapes::Drove;
use super::{cell_at, chance, in_scene, place_of, way_of, Living, Stage};
use crate::game::GameWorld;
use crate::render::palette::{LightMode, Palette};
use crate::render::view3d::far::FarTerrain;
use crate::render::view3d::ground::Ground;
use crate::render::view3d::params::{GroundView, ViewHolders};
use crate::render::view3d::sky_light::SkyLight;
use crate::render::view3d::surface::{pack_surface_vertex, SURFACE_ID_GROUND};
use crate::render::view3d::time_lapse::drawn_height;

/// How often the birds are posed, a second.
const POSED_A_SECOND: f32 = 30.0;
/// How far from the party a flock comes into sight and is let go, in metres.
const COMES_AT: f32 = 620.0;
const GONE_AT: f32 = 800.0;
/// The least span a bird is drawn with, for each metre it is off.
const LEAST_SPAN: f32 = 0.0045;
/// Half the least height of its body for each metre it is off: a canvas pixel.
const LEAST_BODY: f32 = 0.0019;
/// The hours in which grackles wheel over their roost.
const ROOST_HOURS: std::ops::Range<u32> = 15..19;

/// A kind of bird.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Bird {
    Grackle,
    Raven,
    Eagle,
    WhiteFalcon,
    RedFalcon,
    Duck,
    Songbird,
    Owl,
}

/// How a kind looks and flies.
struct Look {
    /// From wing tip to wing tip and from beak to tail, in metres.
    span: f32,
    long: f32,
    body: &'static str,
    wing: &'static str,
    /// Wing beats a second, and the share of the time it beats them at all.
    beats: f32,
    beating: f32,
    /// Metres a second.
    pace: f32,
}

impl Bird {
    fn look(self) -> Look {
        let look = |span, long, body, wing, beats, beating, pace| Look {
            span,
            long,
            body,
            wing,
            beats,
            beating,
            pace,
        };
        match self {
            Bird::Grackle => look(0.42, 0.32, "Void Ink", "Warm Black", 4.5, 0.85, 12.0),
            Bird::Raven => look(1.3, 0.65, "Warm Black", "Void Ink", 2.2, 0.55, 9.0),
            Bird::Eagle => look(2.2, 0.9, "Bronze Dark", "Antique Bronze", 1.2, 0.12, 11.0),
            Bird::WhiteFalcon => look(1.2, 0.55, "Ivory", "Pale Silver", 3.0, 0.4, 14.0),
            Bird::RedFalcon => look(1.1, 0.5, "Cloak Mid", "Cloak Shade", 3.0, 0.4, 14.0),
            Bird::Duck => look(0.9, 0.55, "Granite Shade", "Granite Lit", 5.0, 1.0, 16.0),
            Bird::Songbird => look(0.25, 0.16, "Straw Mid", "Bronze Dark", 7.0, 0.6, 7.0),
            Bird::Owl => look(1.4, 0.5, "Silver Mid", "Hair Mid", 1.6, 0.35, 6.0),
        }
    }
}

/// How a flock goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    /// Straight over, on this heading.
    Over(f32),
    /// Round one place, this far from its middle.
    Round(f32),
}

/// A flock wanted: what, how many, how high above the ground, and how it goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wanted {
    pub bird: Bird,
    pub count: (u32, u32),
    pub high: (f32, f32),
    pub way: Way,
    /// How many such flocks at once.
    pub flocks: u32,
}

/// The birds over `biome` in `season` at `hour`, where `grackles` says what the
/// grackles do, and whether they roost near by. `night` is when the stars are
/// out.
pub fn birds_of(
    biome: Option<&str>,
    season: Season,
    (hour, night): (u32, bool),
    (grackles, roost): (Grackles, bool),
) -> Vec<Wanted> {
    let biome = biome.unwrap_or("");
    let is = |names: &[&str]| names.contains(&biome);
    let wanted = |bird, count, high, way, flocks| Wanted {
        bird,
        count,
        high,
        way,
        flocks,
    };
    if biome.is_empty() {
        return Vec::new();
    }
    let wooded = is(&[
        "greenwood",
        "yhlvyn_gorge",
        "yhlgrym_valley",
        "shentz_ptormia_belt",
        "vin_vonelhyl",
    ]);
    if night {
        let owl = wanted(Bird::Owl, (1, 1), (6.0, 12.0), Way::Round(30.0), 1);
        return if wooded { vec![owl] } else { Vec::new() };
    }
    let ravens = |flocks| wanted(Bird::Raven, (2, 5), (18.0, 45.0), Way::Round(26.0), flocks);
    let eagle = wanted(Bird::Eagle, (1, 2), (60.0, 130.0), Way::Round(55.0), 1);
    // The high road stays all but empty, so that what walks there is felt.
    if is(&["upper_shentz", "vin_vonelhyl", "kamlor", "yhlmahn"]) {
        return vec![ravens(1), eagle];
    }
    if is(&["koloudian_desert"]) {
        return vec![ravens(1)];
    }
    let mut birds = vec![ravens(1)];
    if is(&[
        "shentzlia",
        "shentz_ptormia_belt",
        "yhlvyn_gorge",
        "yhlgrym_valley",
    ]) {
        birds.push(eagle);
    }
    let falcon = |bird| wanted(bird, (1, 1), (35.0, 70.0), Way::Round(40.0), 1);
    if is(&["shentzlia"]) {
        birds.push(falcon(Bird::WhiteFalcon));
    }
    if is(&["ptormyk_valley", "shentz_ptormia_belt"]) {
        birds.push(falcon(Bird::RedFalcon));
    }
    if is(&["shentz_ptormia_belt"]) {
        return birds;
    }
    let songs = if season == Season::Winter { 1 } else { 3 };
    birds.push(wanted(
        Bird::Songbird,
        (5, 14),
        (3.0, 9.0),
        Way::Round(14.0),
        songs,
    ));
    match grackles {
        Grackles::None => {}
        Grackles::Passing { north, flocks } => {
            let way = Way::Over(if north { 0.0 } else { PI });
            birds.push(wanted(Bird::Grackle, (400, 900), (32.0, 75.0), way, flocks));
            birds.push(wanted(Bird::Duck, (9, 21), (60.0, 110.0), way, 1));
        }
        Grackles::Roaming { flocks, heading } => {
            let way = Way::Over((heading as f32).to_radians());
            birds.push(wanted(Bird::Grackle, (250, 600), (22.0, 50.0), way, flocks));
        }
        Grackles::Breeding => {
            let way = Way::Round(35.0);
            birds.push(wanted(Bird::Grackle, (12, 40), (12.0, 24.0), way, 1));
        }
    }
    if ROOST_HOURS.contains(&hour) && roost {
        birds.push(wanted(
            Bird::Grackle,
            (700, 1_100),
            (34.0, 48.0),
            Way::Round(60.0),
            1,
        ));
    }
    birds
}

/// A flock in the air.
#[derive(Clone, Debug)]
struct Flock {
    wanted: Wanted,
    seed: u32,
    count: u32,
    /// Where it set out, or the middle of its round.
    from: DVec2,
    heading: f32,
    high: f32,
    /// The ground under it, as it follows it.
    ground: f32,
    age: f32,
}

impl Flock {
    /// The `n`th flock of the watch, for a party at `party`. The first ones are
    /// already on their way when the watch begins.
    fn new(wanted: Wanted, seed: u32, party: DVec2, under_way: bool) -> Flock {
        let draw = |n: u32, (low, high): (f32, f32)| low + chance(seed, n) * (high - low);
        let count = draw(1, (wanted.count.0 as f32, wanted.count.1 as f32 + 0.99)) as u32;
        let (from, heading) = match wanted.way {
            Way::Over(heading) => {
                let heading = heading + draw(2, (-0.18, 0.18));
                let ahead = way_of(heading);
                let back = if under_way {
                    draw(3, (-300.0, COMES_AT))
                } else {
                    COMES_AT
                };
                let aside = draw(4, (-280.0, 280.0));
                (-ahead * back + ahead.perp() * aside, heading)
            }
            Way::Round(radius) => {
                // Not right over the party's head, where nobody looks.
                let near = radius + wanted.high.0 * 0.8;
                let off = draw(3, (near + 12.0, near * 2.0 + 40.0));
                (way_of(draw(4, (0.0, TAU))) * off, 0.0)
            }
        };
        Flock {
            wanted,
            seed,
            count,
            from: party + from.as_dvec2(),
            heading,
            high: draw(5, wanted.high),
            ground: f32::NAN,
            age: 0.0,
        }
    }

    /// The flock's middle.
    fn middle(&self) -> DVec2 {
        match self.wanted.way {
            Way::Over(_) => {
                let gone = self.wanted.bird.look().pace * self.age;
                self.from + (way_of(self.heading) * gone).as_dvec2()
            }
            Way::Round(_) => self.from,
        }
    }

    /// Where bird `n` is from the flock's middle at `age`, y up.
    fn place(&self, n: u32, age: f32) -> Vec3 {
        let seed = self.seed ^ n.wrapping_mul(0xc2b2_ae3d);
        let of = |i: u32| chance(seed, i) * 2.0 - 1.0;
        let look = self.wanted.bird.look();
        match (self.wanted.bird, self.wanted.way) {
            (Bird::Grackle, way) => {
                // A loose cloud, longer than wide and flat, whose thick and
                // thin parts run through it like swells.
                let size = (self.count as f32 / 300.0).cbrt();
                let cloud = Vec3::new(of(1) + of(2), of(3) + of(4) * 0.5, of(5) + of(6)) * 0.5;
                let round = matches!(way, Way::Round(_));
                let mut at = cloud * Vec3::new(26.0, 9.0, 46.0) * size;
                let swell = age * if round { 0.9 } else { 0.55 };
                let wave = |along: f32, across: f32, n: u32| {
                    (along * 0.07 + across * 0.11 + swell + chance(self.seed, n) * TAU).sin()
                };
                at.y += (wave(at.z, at.x, 20) * 5.0 + wave(at.x, at.z, 21) * 3.0) * size;
                at.x += wave(at.z, 0.0, 22) * 8.0 * size;
                at.z += wave(at.x, at.y, 23) * 7.0 * size;
                at += Vec3::new(
                    (age * 1.7 + of(7) * PI).sin(),
                    (age * 2.1 + of(8) * PI).sin(),
                    (age * 1.3 + of(9) * PI).sin(),
                ) * 0.7;
                match way {
                    Way::Over(_) => Quat::from_rotation_y(-self.heading) * at,
                    Way::Round(radius) => {
                        // The cloud is drawn out and pressed together as it
                        // wheels.
                        let turn = age * look.pace / radius + chance(self.seed, 24) * TAU;
                        let breath = 1.0 + (age * 0.37).sin() * 0.35;
                        at *= Vec3::new(breath, 1.6 / breath, 1.0);
                        let out = way_of(turn) * radius * (0.8 + (age * 0.21).sin() * 0.3);
                        let along = Quat::from_rotation_y(-(turn + PI / 2.0));
                        Vec3::new(out.x, (age * 0.31).sin() * 9.0, out.y) + along * at
                    }
                }
            }
            (_, Way::Over(_)) => {
                // Two lines behind a leader.
                let rank = n.div_ceil(2) as f32;
                let side = if n.is_multiple_of(2) { 1.0 } else { -1.0 };
                let sway = (age * 0.6 + n as f32).sin() * 0.3;
                let at = Vec3::new(side * rank * 1.5, sway, rank * 1.9 + sway);
                Quat::from_rotation_y(-self.heading) * at
            }
            (_, Way::Round(radius)) => {
                let way = if chance(self.seed, 25) < 0.5 {
                    1.0
                } else {
                    -1.0
                };
                let own = radius * (0.7 + chance(seed, 1) * 0.6);
                let turn = way * age * look.pace / own + chance(seed, 2) * TAU;
                let out = way_of(turn) * own;
                let rise = (age * 0.23 + chance(seed, 3) * TAU).sin();
                // A songbird flies in bounds.
                let bound = if self.wanted.bird == Bird::Songbird {
                    (age * 5.0 + chance(seed, 4) * TAU).sin().abs() * 0.8
                } else {
                    0.0
                };
                let high = (self.wanted.high.1 - self.wanted.high.0) * 0.25;
                let layer = (chance(seed, 5) - 0.5) * high;
                Vec3::new(out.x, rise * high + layer + bound, out.y)
            }
        }
    }

    /// Adds its birds to `drove`, from the party, seen from there.
    fn draw(&self, drove: &mut Drove, party: DVec2, palette: &Palette) {
        let look = self.wanted.bird.look();
        let paint = |name| pack_surface_vertex(palette, palette.swatch(name), SURFACE_ID_GROUND, 0);
        let (body, wing) = (paint(look.body), paint(look.wing));
        let middle = (self.middle() - party).as_vec2();
        let middle = Vec3::new(middle.x, self.ground + self.high, middle.y);
        // Every bird of a big flock is about as far off.
        let onward = match self.wanted.way {
            Way::Over(_) => way_of(self.heading) * look.pace,
            Way::Round(_) => Vec2::ZERO,
        };
        for n in 0..self.count {
            let here = self.place(n, self.age);
            let at = middle + here;
            let going =
                (self.place(n, self.age + 0.15) - here) / 0.15 + Vec3::new(onward.x, 0.0, onward.y);
            let ahead = going.normalize_or(Vec3::NEG_Z);
            let ahead = Vec3::new(ahead.x, ahead.y * 0.5, ahead.z).normalize_or(Vec3::NEG_Z);
            let side = ahead.cross(Vec3::Y).normalize_or(Vec3::X);
            let up = side.cross(ahead);
            let off = Vec2::new(at.x, at.z).length().max(at.y - self.ground);
            let size = (off * LEAST_SPAN / look.span).max(1.0);
            let (half, long) = (look.span * 0.5 * size, look.long * 0.5 * size);
            let own = chance(self.seed ^ n, 30);
            let beating = (self.age * 0.35 + own * 9.0).fract() < look.beating;
            let lift = if beating {
                ((self.age * look.beats + own) * TAU).sin() * 0.55
            } else {
                0.18
            };
            let tip = |way: f32| {
                at + side * way * half * (1.0 - lift.abs() * 0.25) + up * lift * half
                    - ahead * long * 0.25
            };
            let (nose, tail) = (at + ahead * long, at - ahead * long);
            let (fore, aft) = (at + ahead * long * 0.45, at - ahead * long * 0.35);
            for way in [-1.0, 1.0] {
                drove.flat([fore, tip(way), aft], up, wing);
            }
            // The body stands on edge, so that a bird seen level is not a line.
            // Far off it is a diamond that faces the party and always covers a
            // canvas pixel, so that no bird blinks as it goes.
            let least = Vec2::new(off, at.y - self.ground).length() * LEAST_BODY;
            let deep = up * (long * 0.3).max(least);
            let (nose, tail) = if long < least * 2.5 {
                let across = Vec3::new(-at.z, 0.0, at.x).normalize_or(Vec3::X) * least;
                (at + across, at - across)
            } else {
                (nose, tail)
            };
            drove.flat([nose, at - deep, tail], side, body);
            drove.flat([nose, at + deep, tail], side, body);
        }
    }
}

/// The birds in the air.
#[derive(Resource, Default)]
pub struct Birds {
    flocks: Vec<Flock>,
    /// How many flocks there have been.
    seen: u32,
    posed: f32,
    drawn: Living,
}

/// What the birds have to do with the sky.
fn grounded(sky: Option<&SkyLight>) -> bool {
    let weather = sky.and_then(|sky| sky.weather);
    weather.is_some_and(|weather| matches!(weather.sky, SkyState::Storm | SkyState::Fog))
}

/// Sends flocks over the party and draws them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_birds(
    mut commands: Commands,
    stage: Stage,
    view: GroundView,
    holders: ViewHolders,
    game: Option<Res<GameWorld>>,
    (sky, far): (Option<Res<SkyLight>>, Option<Res<FarTerrain>>),
    mut birds: ResMut<Birds>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let (Some(ground), Some(material), Some(origin), Some(focus), Some(game), Some(far)) = (
        view.ground,
        view.material,
        view.origin,
        view.focus,
        game,
        far,
    ) else {
        return;
    };
    let birds = &mut *birds;
    let on_map = holders.strategy.is_some_and(|s| s.active);
    if on_map || stage.is_aloft() || stage.is_held() {
        birds.flocks.clear();
        let none = || NotShadowCaster;
        birds.drawn.show(
            &mut commands,
            &mut meshes,
            &material,
            None,
            Vec3::ZERO,
            none,
        );
        return;
    }
    let party = place_of(&focus);
    let seconds = stage.seconds();
    let night = sky.as_ref().is_some_and(|sky| sky.mode == LightMode::Night);
    let wanted = if grounded(sky.as_deref()) {
        Vec::new()
    } else {
        let (seed, day_of_year) = (ground.gen.seed, game.0.date.day_of_year);
        let day = game.0.absolute_minute() / (24 * 60);
        birds_of(
            ground.gen.maps.biome_at(focus.cell),
            Season::of_day(day_of_year),
            (game.0.hour, night),
            (
                grackles(seed, day, day_of_year, focus.cell),
                grackles_roost(seed, day, day_of_year, focus.cell),
            ),
        )
    };
    // The birds here now, and those that fly off or settle out of sight. A
    // flock on its way goes on, though no other comes after it.
    birds.flocks.retain(|flock| {
        let off = flock.middle().distance(party) as f32;
        off < match flock.wanted.way {
            Way::Over(_) => GONE_AT,
            Way::Round(radius) => 220.0 + radius * 2.0,
        } && (wanted.contains(&flock.wanted)
            || matches!(flock.wanted.way, Way::Over(_)) && !night && !wanted.is_empty())
    });
    let first = birds.flocks.is_empty();
    for want in &wanted {
        let have = birds.flocks.iter().filter(|f| f.wanted == *want).count();
        for _ in have..want.flocks as usize {
            birds.seen = birds.seen.wrapping_add(1);
            let seed = (ground.gen.seed as u32) ^ birds.seen.wrapping_mul(0x9e37_79b1);
            birds.flocks.push(Flock::new(*want, seed, party, first));
        }
    }
    for flock in &mut birds.flocks {
        flock.age += seconds;
        let under = height_under(&ground, &far, flock.middle());
        // They ride over the land's shape and not along it.
        let quick = 1.0 - (-seconds * 0.5).exp();
        flock.ground = if flock.ground.is_nan() {
            under
        } else {
            flock.ground + (under - flock.ground) * quick
        };
    }
    birds.posed += seconds;
    if birds.posed < 1.0 / POSED_A_SECOND && !first {
        return;
    }
    birds.posed = 0.0;
    let mut drove = Drove::default();
    for flock in &birds.flocks {
        flock.draw(&mut drove, party, &ground.palette);
    }
    let mesh = (!drove.is_empty()).then(|| drove.mesh());
    let at = in_scene(party, 0.0, *origin);
    birds
        .drawn
        .show(&mut commands, &mut meshes, &material, mesh, at, || {
            (NotShadowCaster, Name::new("Birds"))
        });
}

/// The height of the land under a flock, in metres.
fn height_under(ground: &Ground, far: &FarTerrain, place: DVec2) -> f32 {
    drawn_height(&ground.gen, far, cell_at(place))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSING: Grackles = Grackles::Passing {
        north: false,
        flocks: 3,
    };
    const ROAMING: Grackles = Grackles::Roaming {
        flocks: 2,
        heading: 120,
    };

    fn flocks(biome: &str, does: Grackles, hour: u32, roost: bool) -> Vec<Wanted> {
        let when = (hour, false);
        let mut birds = birds_of(Some(biome), Season::Winter, when, (does, roost));
        birds.retain(|want| want.bird == Bird::Grackle);
        birds
    }

    /// Grackles go the way their migration says, wheel over their roost before
    /// dark, are not there when they are elsewhere, and keep off the high
    /// road, where little lives.
    #[test]
    fn grackles_go_where_their_migration_says() {
        for (north, south) in [(true, -1.0), (false, 1.0)] {
            let passing = Grackles::Passing { north, flocks: 3 };
            for want in flocks("shentzlia", passing, 10, false) {
                let flock = Flock::new(want, 7, DVec2::ZERO, false);
                let later = Flock {
                    age: 40.0,
                    ..flock.clone()
                };
                let gone = later.middle() - flock.middle();
                assert!(gone.y * south > 300.0, "{north}: {gone}");
                assert!(want.count.0 > 200);
            }
        }
        let roosting = |hour| {
            let flocks = flocks("shentzlia", Grackles::None, hour, true);
            flocks.iter().any(|want| matches!(want.way, Way::Round(_)))
        };
        assert!(roosting(17) && !roosting(10));
        assert!(flocks("shentzlia", Grackles::None, 17, false).is_empty());
        assert!(flocks("upper_shentz", PASSING, 10, false).is_empty());
        let nowhere = birds_of(None, Season::Autumn, (10, false), (PASSING, true));
        assert!(nowhere.is_empty());
    }

    /// No bird jumps: each is where its pace could have brought it.
    #[test]
    fn birds_fly_without_a_jump() {
        for (season, does) in [
            (Season::Winter, ROAMING),
            (Season::Autumn, PASSING),
            (Season::Summer, Grackles::Breeding),
        ] {
            for want in birds_of(Some("shentzlia"), season, (17, false), (does, true)) {
                let flock = Flock::new(want, 11, DVec2::ZERO, false);
                for n in 0..flock.count.min(40) {
                    for step in 0..200 {
                        let age = step as f32 * 0.5;
                        let moved = flock.place(n, age + 0.05).distance(flock.place(n, age));
                        assert!(moved < 2.5, "{:?} moved {moved} m", want.bird);
                    }
                }
            }
        }
    }
}
