//! The constellations file, `data/render/constellations.ron`: the stars of
//! each figure in the night sky, and the lines a star chart draws between
//! them. Only the view reads it. Which constellations are up on a night is
//! the rules' business, in [`crate::sky`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Deserialize;

use crate::character::Akstada;
use crate::sky::{akstada_index, Minor};

/// The constellations file, in `data/`.
pub const CONSTELLATIONS_FILE: &str = "render/constellations.ron";

/// The version of the format this reads.
pub const CONSTELLATIONS_FORMAT: u32 = 1;

/// The widest a figure may be, from its middle to its edge.
const MAX_RADIUS_DEG: f32 = 20.0;

/// How bright a figure's star is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    /// `tier: 1` in the file.
    Secondary,
    /// One of the stars a figure is found by: `tier: 2` in the file.
    Primary,
}

/// A star in its figure, as seen from the ground: `u` to the right and `v`
/// up, each -1 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FigureStar {
    pub u: f32,
    pub v: f32,
    pub tier: Tier,
}

/// A constellation as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub title: String,
    /// What the artist drew.
    pub note: String,
    /// How far 1 in `u` or `v` is in the sky.
    pub angular_radius_deg: f32,
    pub stars: Vec<FigureStar>,
    /// Lines between stars, by their places in `stars`.
    pub edges: Vec<(usize, usize)>,
    /// The turn from how it is drawn to how it hangs on an ordinary night.
    pub rest_deg: f32,
    /// Other ways it can hang, by name, each a turn from how it is drawn.
    pub variants: BTreeMap<String, f32>,
}

/// The constellations file, read and checked: every Akstada, and the minor
/// constellations drawn so far.
#[derive(Clone, Debug, PartialEq)]
pub struct Constellations {
    /// Faint stars that belong to no figure, over the whole sky.
    pub background_stars: u32,
    /// In the order of [`Akstada::ALL`].
    majors: Vec<Figure>,
    minors: BTreeMap<Minor, Figure>,
}

impl Constellations {
    pub fn major(&self, akstada: Akstada) -> &Figure {
        // `parse_constellations` lets no file through without all of them.
        &self.majors[akstada_index(akstada)]
    }

    /// `None` for one that is not drawn yet.
    pub fn minor(&self, minor: Minor) -> Option<&Figure> {
        self.minors.get(&minor)
    }
}

/// What is wrong with a constellations file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConstellationsError {
    Parse(String),
    Format(u32),
    UnknownMajor(String),
    MissingMajor(Akstada),
    UnknownMinor(String),
    /// A figure that cannot be drawn, by its name in the file.
    Figure {
        name: String,
        problem: String,
    },
}

impl fmt::Display for ConstellationsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConstellationsError::Parse(e) => write!(f, "{e}"),
            ConstellationsError::Format(n) => {
                write!(
                    f,
                    "format {n}, but this reads format {CONSTELLATIONS_FORMAT}"
                )
            }
            ConstellationsError::UnknownMajor(name) => write!(f, "no Akstada is called {name:?}"),
            ConstellationsError::MissingMajor(akstada) => write!(f, "no figure for {akstada:?}"),
            ConstellationsError::UnknownMinor(name) => {
                write!(f, "no minor constellation is called {name:?}")
            }
            ConstellationsError::Figure { name, problem } => write!(f, "{name}: {problem}"),
        }
    }
}

impl std::error::Error for ConstellationsError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    format: u32,
    background_stars: u32,
    majors: BTreeMap<String, RawFigure>,
    minors: BTreeMap<String, RawFigure>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFigure {
    title: String,
    note: String,
    angular_radius_deg: f32,
    stars: Vec<RawStar>,
    edges: Vec<(usize, usize)>,
    #[serde(default)]
    rest_deg: f32,
    #[serde(default)]
    variants: BTreeMap<String, f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStar {
    u: f32,
    v: f32,
    tier: u8,
}

impl RawFigure {
    /// The figure, or what is wrong with it.
    fn checked(self) -> Result<Figure, String> {
        if !(self.angular_radius_deg > 0.0 && self.angular_radius_deg <= MAX_RADIUS_DEG) {
            return Err(format!(
                "angular_radius_deg must be more than 0 and at most {MAX_RADIUS_DEG}"
            ));
        }
        let variants = self.variants.iter().map(|(name, &turn)| (&**name, turn));
        for (name, turn) in variants.chain([("rest_deg", self.rest_deg)]) {
            if !(-360.0..=360.0).contains(&turn) {
                return Err(format!("{name} must be a turn from -360 to 360 degrees"));
            }
        }
        if self.stars.is_empty() {
            return Err("has no stars".to_string());
        }
        let mut stars = Vec::with_capacity(self.stars.len());
        for (i, star) in self.stars.iter().enumerate() {
            let on_figure = -1.0..=1.0;
            if !on_figure.contains(&star.u) || !on_figure.contains(&star.v) {
                return Err(format!("star {i} must have u and v from -1 to 1"));
            }
            let tier = match star.tier {
                1 => Tier::Secondary,
                2 => Tier::Primary,
                tier => return Err(format!("star {i} has tier {tier}, but a tier is 1 or 2")),
            };
            let (u, v) = (star.u, star.v);
            stars.push(FigureStar { u, v, tier });
        }
        let mut joined = BTreeSet::new();
        for &(a, b) in &self.edges {
            if a >= stars.len() || b >= stars.len() {
                return Err(format!("edge ({a}, {b}) needs a star it does not have"));
            }
            if a == b {
                return Err(format!("edge ({a}, {b}) joins a star to itself"));
            }
            if !joined.insert((a.min(b), a.max(b))) {
                return Err(format!("edge ({a}, {b}) joins two stars already joined"));
            }
        }
        Ok(Figure {
            title: self.title,
            note: self.note,
            angular_radius_deg: self.angular_radius_deg,
            stars,
            edges: self.edges,
            rest_deg: self.rest_deg,
            variants: self.variants,
        })
    }
}

/// Reads and checks the text of a constellations file.
pub fn parse_constellations(text: &str) -> Result<Constellations, ConstellationsError> {
    let mut raw: RawFile =
        ron::from_str(text).map_err(|e| ConstellationsError::Parse(e.to_string()))?;
    if raw.format != CONSTELLATIONS_FORMAT {
        return Err(ConstellationsError::Format(raw.format));
    }
    let checked = |name: String, figure: RawFigure| {
        figure
            .checked()
            .map_err(|problem| ConstellationsError::Figure { name, problem })
    };
    // An unknown name comes first: it is most often the reason that one is
    // missing.
    let key = Akstada::key;
    if let Some(name) = raw
        .majors
        .keys()
        .find(|name| !Akstada::ALL.into_iter().any(|a| key(a) == **name))
    {
        return Err(ConstellationsError::UnknownMajor(name.clone()));
    }
    let mut majors = Vec::with_capacity(Akstada::ALL.len());
    for akstada in Akstada::ALL {
        let (name, figure) = raw
            .majors
            .remove_entry(key(akstada))
            .ok_or(ConstellationsError::MissingMajor(akstada))?;
        majors.push(checked(name, figure)?);
    }
    let mut minors = BTreeMap::new();
    for (name, figure) in raw.minors {
        let minor = Minor::all()
            .find(|minor| minor.name() == name)
            .ok_or_else(|| ConstellationsError::UnknownMinor(name.clone()))?;
        minors.insert(minor, checked(name, figure)?);
    }
    Ok(Constellations {
        background_stars: raw.background_stars,
        majors,
        minors,
    })
}
