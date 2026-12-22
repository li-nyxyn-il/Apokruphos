//! Small life (Pixel Vista roadmap step 61, spec §4.2 and the wind and
//! smoke rows of §6): chimney smoke at meal hours, bent by the wind, and
//! glints on the water. Foliage and cloth sway wait on the CC0 models.
//!
//! Everything here only reads the world: the clock, the party's region and
//! the visual weather (step 60). Nothing writes back (D4, D11), so dropping
//! in and pulling out are unchanged.
//!
//! - **Smoke** rises from a chimney over each hearth near the view's start
//!   ([`town_chimneys`]) while a meal is being cooked ([`MEAL_HOURS`]),
//!   leaning downwind by the wind's force ([`smoke_lean`]). The effects pass
//!   draws it ([`super::effects`]).
//! - **Glints** light single water texels to the top of the "Water" ramp,
//!   at a 12 fps step, most on the sun's glitter path. How many depends on
//!   the light and the wind ([`glint_chance`]); the surface pass draws them
//!   ([`super::surface::water_albedo`]).

use bevy::prelude::*;
use varif_core::{SiteKind, Weather, World, WorldCell, WorldGen, MINUTES_PER_HOUR};

use super::sky_light::{clouded, SkyLight};
use super::surface::WaterGlints;
use crate::render::palette::LightMode;

/// The water glints' steps a second, as the fire flicker and the stepped
/// animation (spec §5.2, §6).
pub const GLINT_STEPS_PER_SECOND: f32 = 12.0;

/// A water texel's chance in 256 to glint at a step in a calm. PLACEHOLDER.
pub const GLINT_CALM_CHANCE: u32 = 2;
/// How much more chance each Beaufort force adds, up to
/// [`GLINT_MAX_FORCE`]. PLACEHOLDER.
pub const GLINT_CHANCE_PER_FORCE: u32 = 2;
/// Past this force the water is no busier. PLACEHOLDER.
pub const GLINT_MAX_FORCE: u8 = 7;
/// The wind's force when the weather is not known.
pub const DEFAULT_WIND_FORCE: u8 = 2;

/// A water texel's chance in 256 to glint at each step, in `mode` light
/// under `weather`: none at night or under cloud, a few in a calm, more in
/// a wind.
pub fn glint_chance(mode: LightMode, weather: Option<Weather>) -> u32 {
    if mode == LightMode::Night || mode == LightMode::Overcast {
        return 0;
    }
    if weather.is_some_and(|w| clouded(w.sky)) {
        return 0;
    }
    let force = weather.map_or(DEFAULT_WIND_FORCE, |w| w.wind_force);
    GLINT_CALM_CHANCE + GLINT_CHANCE_PER_FORCE * u32::from(force.min(GLINT_MAX_FORCE))
}

/// The site kinds that have a hearth, and so a chimney. PLACEHOLDER until
/// the town kit (step 63) gives houses roofs and chimneys.
pub const HEARTH_KINDS: [SiteKind; 3] = [SiteKind::Inn, SiteKind::Residence, SiteKind::Palace];

/// How high above the ground a chimney's top stands, in metres. PLACEHOLDER.
pub const CHIMNEY_LIFT: f32 = 4.0;

/// How far from the view's start a chimney smokes, at most, in cells (600 m).
/// PLACEHOLDER.
pub const CHIMNEY_REACH: i32 = 300;

/// The most chimneys that smoke at once.
pub const MAX_SMOKES: usize = 3;

/// Meals, as the hours a hearth is lit for them: from the first hour to
/// the second. PLACEHOLDER (no schedule in the core says when Varif eats).
pub const MEAL_HOURS: [(u32, u32); 3] = [(6, 8), (11, 13), (17, 20)];

/// The latest a chimney lights after a meal's hour, in minutes, so the
/// town's chimneys do not all start on the same minute. PLACEHOLDER.
pub const LATEST_LIGHTING: u32 = 30;

/// A chimney over a hearth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chimney {
    /// The cell it stands over.
    pub cell: WorldCell,
    /// How many minutes after each meal's hour it lights and goes out.
    pub late: u32,
}

impl Chimney {
    /// A chimney over `cell`, lighting late by a hash of the cell.
    pub fn at(cell: WorldCell) -> Chimney {
        let h = super::surface::hash_u32(
            (cell.x as u32).wrapping_mul(0x9e37_79b1) ^ (cell.y as u32).wrapping_mul(0x85eb_ca77),
        );
        Chimney {
            cell,
            late: h % (LATEST_LIGHTING + 1),
        }
    }

    /// True when the chimney smokes at `minute` of the day.
    pub fn smoking(&self, minute: u32) -> bool {
        MEAL_HOURS.iter().any(|&(from, to)| {
            let from = from * MINUTES_PER_HOUR + self.late;
            let to = to * MINUTES_PER_HOUR + self.late;
            (from..to).contains(&minute)
        })
    }
}

/// The chimneys near `start`: one over each hearth site
/// ([`HEARTH_KINDS`]) of the town stamps, the [`MAX_SMOKES`] nearest within
/// [`CHIMNEY_REACH`]. PLACEHOLDER until the town kit (step 63).
pub fn town_chimneys(world: &World, gen: &WorldGen, start: WorldCell) -> Vec<Chimney> {
    let mut hearths: Vec<(i64, WorldCell)> = gen
        .stamps
        .stamps
        .iter()
        .flat_map(|stamp| {
            let place = world
                .find_place(&stamp.place)
                .and_then(|id| world.place(id));
            stamp.sites.iter().filter_map(move |(key, &(x, y))| {
                let site = place?.sites.iter().find(|site| &site.key == key)?;
                HEARTH_KINDS.contains(&site.kind).then_some({
                    WorldCell::new(stamp.origin.x + x as i32, stamp.origin.y + y as i32)
                })
            })
        })
        .map(|cell| {
            let (dx, dy) = (i64::from(cell.x - start.x), i64::from(cell.y - start.y));
            (dx * dx + dy * dy, cell)
        })
        .filter(|&(d2, _)| d2 <= i64::from(CHIMNEY_REACH).pow(2))
        .collect();
    hearths.sort_by_key(|&(d2, cell)| (d2, cell.x, cell.y));
    hearths
        .into_iter()
        .take(MAX_SMOKES)
        .map(|(_, cell)| Chimney::at(cell))
        .collect()
}

/// How far smoke leans downwind for each metre it rises, for each Beaufort
/// force. PLACEHOLDER.
pub const SMOKE_LEAN_PER_FORCE: f32 = 0.15;
/// The most it leans, in metres across a metre up. PLACEHOLDER.
pub const SMOKE_LEAN_MAX: f32 = 1.5;

/// Where smoke drifts under `weather`, in metres across (x east, z south)
/// for each metre up: downwind, more with a stronger wind, straight up in
/// a calm or when the weather is not known.
pub fn smoke_lean(weather: Option<Weather>) -> Vec3 {
    let Some(w) = weather else {
        return Vec3::ZERO;
    };
    let lean = (SMOKE_LEAN_PER_FORCE * f32::from(w.wind_force)).min(SMOKE_LEAN_MAX);
    // The wind blows toward the opposite of where it comes from.
    let toward = (f32::from(w.wind_from_deg) + 180.0).to_radians();
    Vec3::new(toward.sin(), 0.0, -toward.cos()) * lean
}

/// Sets this frame's [`WaterGlints`] from the light, the weather and the
/// real clock's 12 fps step.
pub(crate) fn update_small_life(
    mut commands: Commands,
    sky: Option<Res<SkyLight>>,
    time: Res<Time>,
    glints: Option<ResMut<WaterGlints>>,
) {
    let wanted = WaterGlints {
        chance: sky
            .as_ref()
            .map_or(0, |sky| glint_chance(sky.mode, sky.weather)),
        step: (time.elapsed_secs() * GLINT_STEPS_PER_SECOND) as u32,
    };
    match glints {
        Some(mut glints) => {
            glints.set_if_neq(wanted);
        }
        None => commands.insert_resource(wanted),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::first_leg;
    use varif_core::{SkyState, Visibility};

    fn weather(sky: SkyState, wind_from_deg: u16, wind_force: u8) -> Weather {
        Weather {
            sky,
            wind_from_deg,
            wind_force,
            visibility: Visibility::Clear,
        }
    }

    /// No glints at night or under cloud; a few in a calm, more in a wind,
    /// and no more past a strong breeze.
    #[test]
    fn the_water_glints_by_day_and_more_in_a_wind() {
        let calm = Some(weather(SkyState::Clear, 270, 0));
        let breeze = Some(weather(SkyState::Clear, 270, 4));
        let gale = Some(weather(SkyState::Haze, 270, 9));
        assert_eq!(glint_chance(LightMode::Night, calm), 0);
        assert_eq!(glint_chance(LightMode::Overcast, calm), 0);
        for sky in [
            SkyState::Overcast,
            SkyState::Rain,
            SkyState::Snow,
            SkyState::Fog,
        ] {
            assert_eq!(glint_chance(LightMode::Day, Some(weather(sky, 0, 3))), 0);
        }
        let (calm, breeze, gale) = (
            glint_chance(LightMode::Day, calm),
            glint_chance(LightMode::Golden, breeze),
            glint_chance(LightMode::Day, gale),
        );
        assert!(
            0 < calm && calm < breeze && breeze < gale,
            "{calm} {breeze} {gale}"
        );
        assert_eq!(
            gale,
            glint_chance(LightMode::Day, Some(weather(SkyState::Clear, 0, 12)))
        );
        assert!(gale <= 32, "glints stay sparse: {gale} in 256");
        assert!(glint_chance(LightMode::Day, None) > 0);
    }

    /// A chimney smokes only at meal hours, lighting at most
    /// [`LATEST_LIGHTING`] minutes late, and chimneys do not all light on
    /// the same minute.
    #[test]
    fn chimneys_smoke_at_meal_hours() {
        let hour = |h: u32, m: u32| h * MINUTES_PER_HOUR + m;
        let mut lates = Vec::new();
        for x in 0..40 {
            let chimney = Chimney::at(WorldCell::new(1000 + x * 7, 2000 - x * 3));
            assert!(chimney.late <= LATEST_LIGHTING);
            lates.push(chimney.late);
            for (from, to) in MEAL_HOURS {
                assert!(chimney.smoking(hour(from, LATEST_LIGHTING)), "{from}h");
                assert!(chimney.smoking(hour(to - 1, 59)), "{to}h");
                assert!(!chimney.smoking(hour(from, 0) - 1));
                assert!(!chimney.smoking(hour(to, LATEST_LIGHTING)));
            }
            assert!(!chimney.smoking(hour(3, 0)), "not at night");
            assert!(!chimney.smoking(hour(15, 0)), "not between meals");
        }
        lates.sort_unstable();
        lates.dedup();
        assert!(lates.len() > 5, "{lates:?}");
    }

    /// Chimneys stand over the hearth sites nearest the start: the inn
    /// and the palace of the slice's Sthepenhall, never a gate or a market.
    #[test]
    fn chimneys_stand_over_the_nearest_hearths() {
        let world = first_leg();
        let gen = super::super::ground::tests::slice_ground();
        let stamp = gen
            .stamps
            .stamps
            .iter()
            .find(|s| s.place == "sthepenhall")
            .unwrap();
        let site = |key: &str| {
            let (x, y) = stamp.sites[key];
            WorldCell::new(stamp.origin.x + x as i32, stamp.origin.y + y as i32)
        };
        let chimneys = town_chimneys(&world, &gen, site("gate"));
        let cells: Vec<WorldCell> = chimneys.iter().map(|c| c.cell).collect();
        assert!(!cells.is_empty() && cells.len() <= MAX_SMOKES);
        assert!(cells.contains(&site("inn")), "{cells:?}");
        assert!(cells.contains(&site("palace")), "{cells:?}");
        for key in ["gate", "market", "forum", "dock"] {
            assert!(!cells.contains(&site(key)), "no chimney at the {key}");
        }
        let far = WorldCell::new(stamp.origin.x + 10 * CHIMNEY_REACH, stamp.origin.y);
        assert!(town_chimneys(&world, &gen, far).iter().all(|c| {
            let (dx, dy) = (c.cell.x - far.x, c.cell.y - far.y);
            dx * dx + dy * dy <= CHIMNEY_REACH * CHIMNEY_REACH
        }));
    }

    /// Smoke drifts the way the wind blows, more in a stronger wind up to a
    /// cap, and stands straight in a calm.
    #[test]
    fn smoke_drifts_downwind() {
        assert_eq!(smoke_lean(None), Vec3::ZERO);
        assert_eq!(
            smoke_lean(Some(weather(SkyState::Clear, 90, 0))),
            Vec3::ZERO
        );
        // From the north, toward the south (+z); from the east, toward the
        // west (-x).
        let south = smoke_lean(Some(weather(SkyState::Clear, 0, 3)));
        assert!(south.z > 0.4 && south.x.abs() < 1e-5, "{south}");
        let west = smoke_lean(Some(weather(SkyState::Clear, 90, 3)));
        assert!(west.x < -0.4 && west.z.abs() < 1e-5, "{west}");
        let light = smoke_lean(Some(weather(SkyState::Clear, 90, 1))).length();
        assert!(light < west.length());
        let storm = smoke_lean(Some(weather(SkyState::Storm, 90, 12))).length();
        assert!((storm - SMOKE_LEAN_MAX).abs() < 1e-5);
    }
}
