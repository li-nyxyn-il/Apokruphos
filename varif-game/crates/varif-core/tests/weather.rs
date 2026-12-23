//! Visual weather (Pixel Vista roadmap step 60): a pure function of the
//! seed, the place and the game hour, on its own random domain.

mod common;
use common::FIRST_LEG;
use varif_core::{
    absolute_hour, load_world, weather_at, weather_since_epoch, Climate, Climates, Date, Season,
    SkyState, Weather, WeatherError, WorldTime, DEFAULT_CLIMATE, EPOCH_HOURS,
};

const FILE: &str = include_str!("../../../data/world/weather.ron");

fn climates() -> Climates {
    Climates::parse(FILE).unwrap()
}

fn temperate() -> Climate {
    climates().climate(DEFAULT_CLIMATE).unwrap().clone()
}

/// The first hour of `day` in year 1.
fn hour_of(day: u32) -> u64 {
    absolute_hour(WorldTime::new(
        Date {
            year: 1,
            day_of_year: day,
        },
        0,
        0,
    ))
}

/// Done when (roadmap step 60): the same seed and time give the same
/// weather, whatever was asked before and in whatever order.
#[test]
fn the_same_seed_and_time_give_the_same_weather() {
    let climate = temperate();
    let hours: Vec<u64> = (0..24 * 30).map(|h| hour_of(150) + h).collect();
    let forward: Vec<Weather> = hours
        .iter()
        .map(|&h| weather_at(7, &climate, "maphlia", h))
        .collect();
    let backward: Vec<Weather> = hours
        .iter()
        .rev()
        .map(|&h| weather_at(7, &climate, "maphlia", h))
        .collect();
    assert_eq!(forward, backward.into_iter().rev().collect::<Vec<_>>());
    // Another seed, or another place, has other weather.
    let other_seed: Vec<Weather> = hours
        .iter()
        .map(|&h| weather_at(8, &climate, "maphlia", h))
        .collect();
    let other_place: Vec<Weather> = hours
        .iter()
        .map(|&h| weather_at(7, &climate, "aphlora", h))
        .collect();
    assert_ne!(forward, other_seed);
    assert_ne!(forward, other_place);
}

/// Through a year: snow only in winter, rain and storms only out of it,
/// every state of the file seen, and the sky keeps its state for hours.
#[test]
fn the_weather_keeps_to_its_seasons_and_lingers() {
    let climate = temperate();
    let mut seen = std::collections::BTreeSet::new();
    let mut changes = 0;
    let mut last = None;
    let year = hour_of(0)..hour_of(0) + 24 * 400;
    for hour in year.clone() {
        let w = weather_at(3, &climate, "shentzlia", hour);
        let season = Season::of_day(((hour / 24) % 400) as u32);
        match w.sky {
            SkyState::Snow => assert_eq!(season, Season::Winter, "snow at hour {hour}"),
            SkyState::Rain | SkyState::Storm => {
                assert_ne!(season, Season::Winter, "{:?} at hour {hour}", w.sky)
            }
            _ => {}
        }
        assert_eq!(w.visibility, w.sky.visibility());
        let (low, high) = w.sky.wind_force();
        assert!((low..=high).contains(&u32::from(w.wind_force)));
        let off = (i32::from(w.wind_from_deg) - 270).rem_euclid(360);
        assert!(off <= 60 || off >= 300, "wind from {}", w.wind_from_deg);
        seen.insert(w.sky);
        if last.is_some_and(|l| l != w.sky) {
            changes += 1;
        }
        last = Some(w.sky);
    }
    assert_eq!(seen.len(), SkyState::ALL.len(), "{seen:?}");
    let hours = (year.end - year.start) as usize;
    assert!(
        hours / changes.max(1) >= 4,
        "{changes} changes in {hours} hours"
    );
}

/// The weather reads the world but never draws from its generator: the
/// world's next random number is the same after asking.
#[test]
fn asking_the_weather_changes_nothing_in_the_world() {
    let world = load_world(FIRST_LEG).unwrap();
    let before = world.rng.clone();
    let weather = world.party_weather(&climates()).unwrap();
    assert_eq!(world.rng, before);
    // The party starts at Sthepenhall, in Maphlia, of the default climate.
    let region = world.party_region().unwrap();
    assert_eq!(region.climate(), DEFAULT_CLIMATE);
    assert_eq!(
        weather,
        weather_at(
            world.game_seed(),
            &temperate(),
            region.key.key(),
            absolute_hour(world.world_time())
        )
    );
    // A climate the file lacks gives none.
    let empty = Climates {
        climates: vec![Climate {
            key: "arid".to_string(),
            ..temperate()
        }],
    };
    assert_eq!(world.party_weather(&empty), None);
}

/// The real file loads and every region has its climate; broken climate
/// files are refused.
#[test]
fn broken_climate_files_are_refused() {
    let base = climates();
    assert!(base.climate(DEFAULT_CLIMATE).is_some());
    let mut world = load_world(FIRST_LEG).unwrap();
    assert_eq!(base.check_regions(&world.regions), Ok(()));
    let refused = |edit: &dyn Fn(&mut Climates)| {
        let mut climates = base.clone();
        edit(&mut climates);
        climates.check().unwrap_err()
    };
    assert_eq!(refused(&|c| c.climates.clear()), WeatherError::NoClimates);
    assert!(matches!(
        refused(&|c| c.climates.push(c.climates[0].clone())),
        WeatherError::DuplicateClimate(_)
    ));
    assert!(matches!(
        refused(&|c| c.climates[0].tables[0].seasons.push(Season::Summer)),
        WeatherError::Season {
            season: Season::Summer,
            tables: 2,
            ..
        }
    ));
    assert!(matches!(
        refused(&|c| c.climates[0].tables[0].seasons.clear()),
        WeatherError::Season {
            season: Season::Winter,
            tables: 0,
            ..
        }
    ));
    assert!(matches!(
        refused(&|c| c.climates[0].tables[0]
            .hourly
            .retain(|r| r.from != SkyState::Snow)),
        WeatherError::NoRow {
            state: SkyState::Snow,
            ..
        }
    ));
    assert!(matches!(
        refused(&|c| {
            let row = c.climates[0].tables[0].hourly[0].clone();
            c.climates[0].tables[0].hourly.push(row);
        }),
        WeatherError::DuplicateRow { .. }
    ));
    assert!(matches!(
        refused(&|c| {
            for (_, w) in &mut c.climates[0].tables[0].hourly[0].to {
                *w = 0;
            }
        }),
        WeatherError::EmptyRow { .. }
    ));
    assert!(matches!(
        refused(&|c| c.climates[0].prevailing_wind_deg = 360),
        WeatherError::Wind { degrees: 360, .. }
    ));
    assert!(matches!(
        Climates::parse("(climates: [(key: 1)])"),
        Err(WeatherError::Parse(_))
    ));
    // A region naming a climate the file lacks.
    world.regions[0].climate = Some("tundra".to_string());
    assert!(matches!(
        base.check_regions(&world.regions),
        Err(WeatherError::UnknownClimate { .. })
    ));
}

/// A climate of its own for the pin, so editing `weather.ron` never moves
/// it.
const PIN_CLIMATES: &str = r#"(climates: [(key: "pin", name: "Pin", prevailing_wind_deg: 200, tables: [
    (seasons: [Winter, Autumn], hourly: [
        (from: Clear, to: [(Clear, 90), (Overcast, 6), (Fog, 4)]),
        (from: Overcast, to: [(Overcast, 80), (Snow, 10), (Clear, 10)]),
        (from: Snow, to: [(Snow, 85), (Overcast, 15)]),
        (from: Fog, to: [(Fog, 70), (Clear, 30)]),
    ]),
    (seasons: [Spring, Summer], hourly: [
        (from: Clear, to: [(Clear, 88), (Haze, 6), (Overcast, 6)]),
        (from: Haze, to: [(Haze, 80), (Clear, 20)]),
        (from: Overcast, to: [(Overcast, 80), (Rain, 12), (Clear, 8)]),
        (from: Rain, to: [(Rain, 80), (Storm, 5), (Overcast, 15)]),
        (from: Storm, to: [(Storm, 60), (Rain, 40)]),
    ]),
])])"#;

/// Pinned, so the desktop and `wasm32` are seen to agree: a year of hourly
/// weather at two places for two seeds.
#[test]
fn the_weather_is_pinned() {
    let climate = Climates::parse(PIN_CLIMATES).unwrap().climates[0].clone();
    let mut bytes = Vec::new();
    for seed in [1, 0xDEAD_BEEF] {
        for place in ["maphlia", "ptormia"] {
            for hour in (hour_of(0)..hour_of(0) + 24 * 400).step_by(5) {
                let w = weather_at(seed, &climate, place, hour);
                bytes.push(w.sky as u8);
                bytes.extend_from_slice(&w.wind_from_deg.to_le_bytes());
                bytes.push(w.wind_force);
            }
        }
    }
    assert_eq!(fnv1a(&bytes), PINNED, "got {}", fnv1a(&bytes));
}

const PINNED: u64 = 6_194_550_130_407_017_911;

/// FNV-1a, as the chunk digests use it.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

/// The hours since an epoch began are the hours asked for one by one, and
/// begin afresh with each epoch.
#[test]
fn the_epochs_hours_are_each_hours_weather() {
    let climate = temperate();
    let start = hour_of(150) / EPOCH_HOURS * EPOCH_HOURS;
    let last = start + EPOCH_HOURS - 1;
    let hours = weather_since_epoch(7, &climate, "maphlia", last);
    let each: Vec<Weather> = (start..=last)
        .map(|h| weather_at(7, &climate, "maphlia", h))
        .collect();
    assert_eq!(hours, each);
    let next = weather_since_epoch(7, &climate, "maphlia", last + 1);
    assert_eq!(next.len(), 1);
}
