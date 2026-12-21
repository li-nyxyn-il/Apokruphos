//! What a batch is asked for (design, 2.1).

use super::data::{Marital, Sex, Standing};
use varif_core::{Akstada, Blood, SiteKind, Tongue, World};

/// The most NPCs one batch can hold.
pub const MAX_COUNT: u32 = 1000;
/// The seed a batch takes when none is given: the repo's start seed.
pub const DEFAULT_SEED: u64 = 192;

/// What to do when a name pool runs out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OnExhaust {
    /// Reuse a name and flag the NPC as a duplicate.
    #[default]
    Duplicate,
    /// End the batch early.
    Stop,
}

/// One batch's parameters. `None` on a trait means "draw it".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Params {
    /// The region key: picks heritage, Lines and names.
    pub region: String,
    /// The place key everyone in the batch lives at (NPC-04).
    pub place: String,
    /// A site inside the place for everyone. `None` places each NPC at a
    /// site of [`Params::sites`] that suits their role.
    pub site: Option<String>,
    /// The sites of the place, by key and kind. A place with sites needs
    /// everyone in it at one (the loader refuses anyone without), so the
    /// command fills this from the world.
    pub sites: Vec<(String, SiteKind)>,
    pub count: u32,
    pub seed: u64,
    /// The first tongue. `None` takes the region's.
    pub language: Option<Tongue>,
    /// Further tongues everyone speaks.
    pub also: Vec<Tongue>,
    pub standing: Option<Standing>,
    pub sex: Option<Sex>,
    /// Applies to Line members only.
    pub marital: Option<Marital>,
    /// Youngest and oldest age, both included.
    pub age: (u32, u32),
    pub blood: Option<Blood>,
    pub akstada: Option<Akstada>,
    /// A primary faction for everyone, in place of the Line's or role's.
    pub faction: Option<String>,
    /// A role key for every commoner. `None` draws one.
    pub role: Option<String>,
    /// Lowest and highest attitude toward the player, both included.
    pub attitude: (u32, u32),
    /// The start of every key: `gen` gives `gen-shentzlia-hest`.
    pub key_prefix: String,
    /// How many topic lines each NPC gets, at most.
    pub topics: u32,
    /// The chance out of 100 that someone is a Line member, when
    /// [`Params::standing`] leaves it to chance.
    pub line_chance: u32,
    pub on_exhaust: OnExhaust,
}

impl Params {
    /// The defaults of design 2.1 for a batch in `region` at `place`.
    pub fn new(region: impl Into<String>, place: impl Into<String>) -> Params {
        Params {
            region: region.into(),
            place: place.into(),
            site: None,
            sites: Vec::new(),
            count: 10,
            seed: DEFAULT_SEED,
            language: None,
            also: Vec::new(),
            standing: None,
            sex: None,
            marital: None,
            age: (18, 60),
            blood: Some(Blood::Red),
            akstada: None,
            faction: None,
            role: None,
            attitude: (50, 50),
            key_prefix: "gen".to_string(),
            topics: 2,
            line_chance: 40,
            on_exhaust: OnExhaust::Duplicate,
        }
    }

    /// The defaults for a batch at a place of `world`: names from `region`,
    /// or the place's own region, and everyone at one of the place's sites.
    pub fn for_place(world: &World, place: &str, region: Option<&str>) -> Result<Params, String> {
        let found = world
            .places
            .iter()
            .find(|p| p.key == place)
            .ok_or_else(|| format!("no place has the key {place}"))?;
        let own = found.region.as_ref().map(|r| r.key());
        let region = region
            .or(own)
            .ok_or_else(|| format!("{} has no region, so its people have no names", found.name))?;
        let mut params = Params::new(region, place);
        params.sites = found
            .sites
            .iter()
            .map(|s| (s.key.clone(), s.kind))
            .collect();
        Ok(params)
    }
}
