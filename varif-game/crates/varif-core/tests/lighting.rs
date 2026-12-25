//! The lighting files (Lighting System Spec B7).

use varif_core::{parse_lighting, KeyLight, LightingError, MoonMode, TimeKey};

const DEFAULT: &str = include_str!("../../../data/render/lighting/default.ron");

/// The default file with `from` turned to `to`, which must be there.
fn with(from: &str, to: &str) -> Result<varif_core::LightingFile, LightingError> {
    assert!(DEFAULT.contains(from), "{from}");
    parse_lighting(&DEFAULT.replacen(from, to, 1))
}

#[test]
fn the_default_file_keeps_the_night_casimir_chose() {
    let file = parse_lighting(DEFAULT).unwrap();
    assert_eq!(file.region, None);
    let night = file.key(TimeKey::Night);
    assert_eq!(night.key_light, KeyLight::Moon);
    assert_eq!(night.light_colour, [0xBE, 0x8B, 0x54]);
    assert_eq!(night.sky_zenith, [0x07, 0x08, 0x0E]);
    assert_eq!(night.sky_horizon, [0x1C, 0x01, 0x01]);
    assert_eq!(file.moonless_illuminance, 0.0);
    assert_eq!(file.stars.primary.body, [0xFE, 0xFE, 0xFD]);
    assert_eq!(file.stars.secondary.halo, [0xE8, 0x1F, 0x1F]);
    assert_eq!(file.stars.field[0].halo, [0x3A, 0x05, 0x04]);
    assert_eq!(file.stars.twinkle_colour, [0xE8, 0x1F, 0x1F]);
    let ilys = file.moon.face(MoonMode::Ordinary);
    assert_eq!(ilys.face[0], [0xEF, 0xD7, 0xA5]);
    assert_eq!(ilys.face[3], [0x64, 0x43, 0x29]);
    // Only the Dead Moon has a rim, and it has no halo.
    let rims = MoonMode::ALL.map(|mode| file.moon.face(mode).rim);
    assert_eq!(rims, [None, None, Some([0x64, 0x43, 0x29])]);
    assert_eq!(file.moon.dead.halo_strength, 0.0);
}

#[test]
fn the_sun_s_height_and_side_of_noon_pick_the_key() {
    let file = parse_lighting(DEFAULT).unwrap();
    for (elevation, morning, key) in [
        (-90_000, true, TimeKey::Night),
        (-6_001, false, TimeKey::Night),
        (-6_000, false, TimeKey::Dusk),
        (-6_000, true, TimeKey::Dawn),
        (4_999, false, TimeKey::Dusk),
        (5_000, true, TimeKey::Golden),
        (14_999, false, TimeKey::Golden),
        (15_000, true, TimeKey::Day),
        (90_000, false, TimeKey::Day),
    ] {
        assert_eq!(file.key_at(elevation, morning), key, "{elevation}");
    }
}

#[test]
fn a_broken_file_is_refused_and_says_why() {
    let error = |from: &str, to: &str| with(from, to).unwrap_err().to_string();
    assert_eq!(
        with("format: 2", "format: 1"),
        Err(LightingError::Format(1))
    );
    assert_eq!(
        with("\"#EFD7A5\"", "\"gold\""),
        Err(LightingError::Colour {
            field: "golden.sun_color".to_string(),
            text: "gold".to_string()
        })
    );
    assert_eq!(
        error("\"golden\": (", "\"gloaming\": ("),
        "no time of day is called \"gloaming\""
    );
    assert_eq!(
        error("sun_illuminance: 150.0", "sun_illuminance: -1.0"),
        "night.sun_illuminance must be 0 or more"
    );
    assert_eq!(
        error("twinkle_share: 0.1", "twinkle_share: 10.0"),
        "stars.twinkle_share must be from 0 to 1"
    );
    assert_eq!(
        error("exposure_ev100: 10.8", "exposure_ev100: 113.0"),
        "day.exposure_ev100 must be from -10 to 20"
    );
    // A misspelt field is not passed over.
    assert!(matches!(
        with("fog_density: 0.002", "fog_densty: 0.002"),
        Err(LightingError::Parse(_))
    ));
}

#[test]
fn a_missing_key_is_named() {
    let start = DEFAULT.find("        \"dusk\": (").unwrap();
    let end = DEFAULT.find("        \"night\": (").unwrap();
    let text = format!("{}{}", &DEFAULT[..start], &DEFAULT[end..]);
    assert_eq!(
        parse_lighting(&text),
        Err(LightingError::MissingKey(TimeKey::Dusk))
    );
}

#[test]
fn the_sun_heights_must_give_each_key_one_band() {
    for (from, to) in [
        // Not climbing.
        ("\"golden\", below: 15.0", "\"golden\", below: 4.0"),
        // Dawn and dusk apart.
        ("\"dawn\", below: 5.0", "\"dawn\", below: 6.0"),
        // Dusk in the morning.
        ("Some(Evening)", "Some(Morning)"),
        // A band missing, twice over.
        ("(key: \"night\", below: -6.0),", ""),
        (
            "(key: \"night\", below: -6.0),",
            "(key: \"night\", below: -6.0), (key: \"night\", below: -7.0),",
        ),
        // The top of the sky with no key.
        ("\"day\", below: 90.0", "\"day\", below: 60.0"),
    ] {
        assert!(
            matches!(with(from, to), Err(LightingError::Bands(_))),
            "{to}"
        );
    }
}
