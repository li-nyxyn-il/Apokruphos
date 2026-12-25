//! The lighting files, `data/render/lighting/*.ron` (Lighting System Spec
//! B7): what the sun, the moon, the sky and the air look like at each time
//! of day. Only the view reads them; the rules never do.
//!
//! A file holds five keys (day, golden hour, dusk, night and dawn) and the
//! sun heights at which each holds. `default.ron` serves every region with
//! no file of its own.
//!
//! Four things differ from the spec's sketch of the format. Every key names
//! its sky's two colours, so that any two keys can be blended, and the
//! camera's exposure, which the spec says a key drives. The stars'
//! and the moon's colours stand beside the keys rather than inside the night
//! one. And the moon's cycle isn't in the file: it is
//! [`MOON_CYCLE_DAYS`](crate::MOON_CYCLE_DAYS), so nothing can disagree.

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;

/// The folder the lighting files are read from, in `data/`.
pub const LIGHTING_DIR: &str = "render/lighting";

/// The stem of the file for regions with none of their own.
pub const DEFAULT_LIGHTING: &str = "default";

/// The version of the format this reads.
pub const LIGHTING_FORMAT: u32 = 2;

/// An sRGB colour, a byte a channel.
pub type Rgb = [u8; 3];

/// A time of day with a look of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TimeKey {
    Night,
    Dawn,
    Dusk,
    Golden,
    Day,
}

impl TimeKey {
    pub const ALL: [TimeKey; 5] = [
        TimeKey::Night,
        TimeKey::Dawn,
        TimeKey::Dusk,
        TimeKey::Golden,
        TimeKey::Day,
    ];

    /// Its name in the files.
    pub fn name(self) -> &'static str {
        match self {
            TimeKey::Night => "night",
            TimeKey::Dawn => "dawn",
            TimeKey::Dusk => "dusk",
            TimeKey::Golden => "golden",
            TimeKey::Day => "day",
        }
    }

    fn from_name(name: &str) -> Option<TimeKey> {
        TimeKey::ALL.into_iter().find(|key| key.name() == name)
    }
}

/// Which body lights the ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum KeyLight {
    Sun,
    Moon,
}

/// The look of one time of day.
#[derive(Clone, Debug, PartialEq)]
pub struct LightingKey {
    pub key_light: KeyLight,
    /// The colour of the sun's light, or the moon's.
    pub light_colour: Rgb,
    /// How bright that light is, in lux.
    pub illuminance: f32,
    pub ambient_colour: Rgb,
    pub ambient_brightness: f32,
    pub fog_colour: Rgb,
    /// Fog per metre.
    pub fog_density: f32,
    /// How strongly bright things bloom, 0 to 1.
    pub bloom: f32,
    /// The camera's exposure, as EV at ISO 100: a step up halves how bright
    /// everything looks.
    pub exposure_ev100: f32,
    pub sky_zenith: Rgb,
    pub sky_horizon: Rgb,
}

/// A star's colours: its body, and the halo round it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StarTone {
    pub body: Rgb,
    pub halo: Rgb,
}

/// The stars' colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarLook {
    /// A figure's main stars.
    pub primary: StarTone,
    /// The rest of a figure's stars.
    pub secondary: StarTone,
    /// The stars that belong to no figure, from the commonest to the rarest.
    pub field: [StarTone; 3],
    /// The outer edge of the halo of a figure's stars.
    pub fringe: Rgb,
    /// The colour a twinkling star's body turns to and from.
    pub twinkle_colour: Rgb,
    /// How many of the secondary stars twinkle, 0 to 1.
    pub twinkle_share: f32,
    /// A star chart's lines between the stars of a figure, and those of the
    /// figure the player looks at.
    pub chart_line: Rgb,
    pub chart_aimed: Rgb,
}

/// Which moon hangs in the sky. No rule sets the omens yet: what they do in
/// play has no design.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MoonMode {
    #[default]
    Ordinary,
    Blood,
    Dead,
}

impl MoonMode {
    pub const ALL: [MoonMode; 3] = [MoonMode::Ordinary, MoonMode::Blood, MoonMode::Dead];
}

/// The moon's look, ordinary and as an omen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoonLook {
    pub ordinary: MoonFace,
    pub blood: MoonFace,
    pub dead: MoonFace,
}

impl MoonLook {
    pub fn face(&self, mode: MoonMode) -> &MoonFace {
        match mode {
            MoonMode::Ordinary => &self.ordinary,
            MoonMode::Blood => &self.blood,
            MoonMode::Dead => &self.dead,
        }
    }
}

/// The colours of one moon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoonFace {
    /// The lit part, from where the sun lights it most to the edge of the
    /// dark.
    pub face: [Rgb; 4],
    /// The dark part.
    pub shadow: Rgb,
    pub halo: Rgb,
    /// The halo's strength at the edge of a full moon, 0 to 1.
    pub halo_strength: f32,
    /// A line round the edge, one pixel wide.
    pub rim: Option<Rgb>,
}

/// A lighting file, read and checked.
#[derive(Clone, Debug, PartialEq)]
pub struct LightingFile {
    /// The region it is for; `None` for the default.
    pub region: Option<String>,
    /// Where each key gives way to the next as the sun climbs, in
    /// thousandths of a degree: below the first is night, below the second
    /// dawn or dusk, below the third golden hour, and above it day.
    pub night_below_mdeg: i32,
    pub twilight_below_mdeg: i32,
    pub golden_below_mdeg: i32,
    keys: BTreeMap<TimeKey, LightingKey>,
    /// The key light on a night with no moon up, in lux.
    pub moonless_illuminance: f32,
    pub stars: StarLook,
    pub moon: MoonLook,
}

impl LightingFile {
    /// The look of `key`.
    pub fn key(&self, key: TimeKey) -> &LightingKey {
        // `parse_lighting` lets no file through without all five.
        &self.keys[&key]
    }

    /// The key that holds with the sun at `elevation_mdeg`, before noon or
    /// after it.
    pub fn key_at(&self, elevation_mdeg: i32, morning: bool) -> TimeKey {
        if elevation_mdeg < self.night_below_mdeg {
            TimeKey::Night
        } else if elevation_mdeg < self.twilight_below_mdeg {
            if morning {
                TimeKey::Dawn
            } else {
                TimeKey::Dusk
            }
        } else if elevation_mdeg < self.golden_below_mdeg {
            TimeKey::Golden
        } else {
            TimeKey::Day
        }
    }
}

/// What is wrong with a lighting file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LightingError {
    Parse(String),
    Format(u32),
    /// A key the format doesn't have.
    UnknownKey(String),
    /// One of the five keys has no look.
    MissingKey(TimeKey),
    /// The sun heights don't give each key one band, in order.
    Bands(String),
    /// A colour that isn't `#RRGGBB`.
    Colour {
        field: String,
        text: String,
    },
    /// A number outside its range.
    Number {
        field: String,
        range: &'static str,
    },
}

impl fmt::Display for LightingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LightingError::Parse(e) => write!(f, "{e}"),
            LightingError::Format(n) => {
                write!(f, "format {n}, but this reads format {LIGHTING_FORMAT}")
            }
            LightingError::UnknownKey(name) => write!(f, "no time of day is called {name:?}"),
            LightingError::MissingKey(key) => write!(f, "no look for {:?}", key.name()),
            LightingError::Bands(what) => write!(f, "sun_elevation_keys: {what}"),
            LightingError::Colour { field, text } => {
                write!(f, "{field}: {text:?} is not a colour like \"#BE8B54\"")
            }
            LightingError::Number { field, range } => write!(f, "{field} must be {range}"),
        }
    }
}

impl std::error::Error for LightingError {}

// The file as written, before it is checked.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    format: u32,
    #[serde(default)]
    region: Option<String>,
    sun_elevation_keys: Vec<RawBand>,
    keys: BTreeMap<String, RawKey>,
    moonless: RawMoonless,
    stars: RawStars,
    moon: RawMoon,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBand {
    key: String,
    /// Degrees.
    below: f32,
    #[serde(default)]
    side: Option<RawSide>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
enum RawSide {
    Morning,
    Evening,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawKey {
    key_light: KeyLight,
    sun_color: String,
    sun_illuminance: f32,
    ambient_color: String,
    ambient_brightness: f32,
    fog_color: String,
    fog_density: f32,
    bloom: f32,
    exposure_ev100: f32,
    sky: RawSky,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSky {
    zenith: String,
    horizon: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMoonless {
    sun_illuminance: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTone {
    body: String,
    halo: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStars {
    primary: RawTone,
    secondary: RawTone,
    field: [RawTone; 3],
    fringe: String,
    twinkle_color: String,
    twinkle_share: f32,
    chart_line: String,
    chart_aimed: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMoon {
    ordinary: RawMoonFace,
    blood: RawMoonFace,
    dead: RawMoonFace,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMoonFace {
    face: [String; 4],
    shadow: String,
    halo: String,
    halo_strength: f32,
    #[serde(default)]
    rim: Option<String>,
}

fn moon_face(name: &str, raw: &RawMoonFace) -> Result<MoonFace, LightingError> {
    let field = |part: &str| format!("moon.{name}.{part}");
    let [a, b, c, d] = &raw.face;
    let step = |text| colour(&field("face"), text);
    Ok(MoonFace {
        face: [step(a)?, step(b)?, step(c)?, step(d)?],
        shadow: colour(&field("shadow"), &raw.shadow)?,
        halo: colour(&field("halo"), &raw.halo)?,
        halo_strength: share(&field("halo_strength"), raw.halo_strength)?,
        rim: match &raw.rim {
            Some(rim) => Some(colour(&field("rim"), rim)?),
            None => None,
        },
    })
}

fn star_tone(field: &'static str, tone: &RawTone) -> Result<StarTone, LightingError> {
    Ok(StarTone {
        body: colour(field, &tone.body)?,
        halo: colour(field, &tone.halo)?,
    })
}

/// Reads and checks the text of a lighting file.
pub fn parse_lighting(text: &str) -> Result<LightingFile, LightingError> {
    let raw: RawFile = ron::from_str(text).map_err(|e| LightingError::Parse(e.to_string()))?;
    if raw.format != LIGHTING_FORMAT {
        return Err(LightingError::Format(raw.format));
    }
    let [night_below_mdeg, twilight_below_mdeg, golden_below_mdeg] =
        bands(&raw.sun_elevation_keys)?;
    let mut keys = BTreeMap::new();
    for (name, look) in &raw.keys {
        let key =
            TimeKey::from_name(name).ok_or_else(|| LightingError::UnknownKey(name.clone()))?;
        keys.insert(key, checked_key(name, look)?);
    }
    if let Some(missing) = TimeKey::ALL.into_iter().find(|k| !keys.contains_key(k)) {
        return Err(LightingError::MissingKey(missing));
    }
    Ok(LightingFile {
        region: raw.region,
        night_below_mdeg,
        twilight_below_mdeg,
        golden_below_mdeg,
        keys,
        moonless_illuminance: at_least_0("moonless.sun_illuminance", raw.moonless.sun_illuminance)?,
        stars: StarLook {
            primary: star_tone("stars.primary", &raw.stars.primary)?,
            secondary: star_tone("stars.secondary", &raw.stars.secondary)?,
            field: {
                let [common, some, rare] = &raw.stars.field;
                let field = |tone| star_tone("stars.field", tone);
                [field(common)?, field(some)?, field(rare)?]
            },
            fringe: colour("stars.fringe", &raw.stars.fringe)?,
            twinkle_colour: colour("stars.twinkle_color", &raw.stars.twinkle_color)?,
            twinkle_share: share("stars.twinkle_share", raw.stars.twinkle_share)?,
            chart_line: colour("stars.chart_line", &raw.stars.chart_line)?,
            chart_aimed: colour("stars.chart_aimed", &raw.stars.chart_aimed)?,
        },
        moon: MoonLook {
            ordinary: moon_face("ordinary", &raw.moon.ordinary)?,
            blood: moon_face("blood", &raw.moon.blood)?,
            dead: moon_face("dead", &raw.moon.dead)?,
        },
    })
}

fn checked_key(name: &str, look: &RawKey) -> Result<LightingKey, LightingError> {
    let field = |part: &str| format!("{name}.{part}");
    Ok(LightingKey {
        key_light: look.key_light,
        light_colour: colour(&field("sun_color"), &look.sun_color)?,
        illuminance: at_least_0(&field("sun_illuminance"), look.sun_illuminance)?,
        ambient_colour: colour(&field("ambient_color"), &look.ambient_color)?,
        ambient_brightness: at_least_0(&field("ambient_brightness"), look.ambient_brightness)?,
        fog_colour: colour(&field("fog_color"), &look.fog_color)?,
        fog_density: at_least_0(&field("fog_density"), look.fog_density)?,
        bloom: share(&field("bloom"), look.bloom)?,
        exposure_ev100: exposure(&field("exposure_ev100"), look.exposure_ev100)?,
        sky_zenith: colour(&field("sky.zenith"), &look.sky.zenith)?,
        sky_horizon: colour(&field("sky.horizon"), &look.sky.horizon)?,
    })
}

/// The tops of the night, twilight and golden bands, in thousandths of a
/// degree. Each key must be listed once, dawn and dusk under one height on
/// their own sides of noon, and the heights must climb.
fn bands(listed: &[RawBand]) -> Result<[i32; 3], LightingError> {
    let wrong = |what: String| Err(LightingError::Bands(what));
    let mut tops: BTreeMap<TimeKey, i32> = BTreeMap::new();
    for band in listed {
        let Some(key) = TimeKey::from_name(&band.key) else {
            return Err(LightingError::UnknownKey(band.key.clone()));
        };
        let side = match key {
            TimeKey::Dawn => Some(RawSide::Morning),
            TimeKey::Dusk => Some(RawSide::Evening),
            _ => None,
        };
        if band.side != side {
            return wrong(match side {
                Some(side) => format!("{} needs side: {side:?}", key.name()),
                None => format!("{} holds morning and evening, so takes no side", key.name()),
            });
        }
        if !(-90.0..=90.0).contains(&band.below) {
            return wrong(format!(
                "{} must end between -90 and 90 degrees",
                key.name()
            ));
        }
        let top = (band.below * 1000.0).round() as i32;
        if tops.insert(key, top).is_some() {
            return wrong(format!("{} is listed twice", key.name()));
        }
    }
    let top = |key: TimeKey| {
        tops.get(&key)
            .copied()
            .ok_or_else(|| LightingError::Bands(format!("{} is not listed", key.name())))
    };
    let (night, dawn, dusk) = (
        top(TimeKey::Night)?,
        top(TimeKey::Dawn)?,
        top(TimeKey::Dusk)?,
    );
    let (golden, day) = (top(TimeKey::Golden)?, top(TimeKey::Day)?);
    if dawn != dusk {
        return wrong("dawn and dusk must end at the same height".to_string());
    }
    if !(night < dawn && dawn < golden && golden < day) {
        return wrong("the heights must climb: night, dawn and dusk, golden, then day".to_string());
    }
    if day != 90_000 {
        return wrong("day must reach 90 degrees".to_string());
    }
    Ok([night, dawn, golden])
}

/// A colour written `#RRGGBB`.
fn colour(field: &str, text: &str) -> Result<Rgb, LightingError> {
    let parsed = text
        .strip_prefix('#')
        .filter(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|hex| u32::from_str_radix(hex, 16).ok());
    match parsed {
        Some(rgb) => Ok([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8]),
        None => Err(LightingError::Colour {
            field: field.to_string(),
            text: text.to_string(),
        }),
    }
}

fn at_least_0(field: &str, value: f32) -> Result<f32, LightingError> {
    if value.is_finite() && value >= 0.0 {
        Ok(value)
    } else {
        Err(LightingError::Number {
            field: field.to_string(),
            range: "0 or more",
        })
    }
}

fn exposure(field: &str, value: f32) -> Result<f32, LightingError> {
    if (-10.0..=20.0).contains(&value) {
        Ok(value)
    } else {
        Err(LightingError::Number {
            field: field.to_string(),
            range: "from -10 to 20",
        })
    }
}

fn share(field: &str, value: f32) -> Result<f32, LightingError> {
    if (0.0..=1.0).contains(&value) {
        Ok(value)
    } else {
        Err(LightingError::Number {
            field: field.to_string(),
            range: "from 0 to 1",
        })
    }
}
