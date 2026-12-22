//! Rites (Rites and Wards design, track P): the litany and its words, what a
//! speaker knows, and the odds of speaking it correctly.

use crate::character::{Character, Tongue};
use crate::mob::MobId;
use crate::skills::{Skill, RITES_SKILL_ODDS};
use crate::tongues::FLUENT;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// The chance out of 100 that knowing the litany gives. Without it there is
/// no rite to speak. This and the numbers below are the design's table, all
/// PLACEHOLDERS to tune.
pub const RITE_LITANY: u32 = 40;
/// Added for knowing the spirit's name.
pub const RITE_NAME: u32 = 20;
/// Added for each level of Yhlgori, the tongue of the litany, below
/// [`FLUENT`].
pub const RITE_YHLGORI_LEVEL: u32 = 3;
/// Added for speaking Yhlgori fluently.
pub const RITE_YHLGORI: u32 = 20;
/// Willpower is divided by this and added.
pub const RITE_WILLPOWER_PER_POINT: u32 = 10;
/// Added for holding the office of Kraiark.
pub const RITE_OFFICE: u32 = 10;
/// The least and the most the chance can be in a fight.
pub const RITE_MIN: u32 = 5;
pub const RITE_MAX: u32 = 95;

/// Taken off the chance of a rite in camp when the player speaks it over
/// themselves.
pub const RITE_OVER_SELF: u32 = 20;
/// What a Kraiark asks to lift one haunt, in silver (Rites and Wards design).
pub const LIFT_HAUNT_SILVER: u32 = 1;
/// The evening a Kraiark takes over it, in hours. PLACEHOLDER.
pub const LIFT_HAUNT_HOURS: u32 = 3;

/// The attitude at which a Kraiark who does not follow the player will teach
/// them the litany.
pub const TEACH_LITANY_ATTITUDE: u32 = 71;

/// The words of the rite, from `data/rites.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Litany {
    pub litany: String,
    /// The half that sends a spirit back.
    pub reversal: String,
    /// The spirits whose names are learned with the litany.
    pub names: Vec<MobId>,
}

const RITES_RON: &str = include_str!("../../../data/rites.ron");

/// The litany, built into the program.
pub fn litany() -> &'static Litany {
    static LITANY: OnceLock<Litany> = OnceLock::new();
    LITANY.get_or_init(|| ron::from_str(RITES_RON).expect("data/rites.ron is checked by the tests"))
}

/// What one speaker brings to a rite, copied when a fight opens.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiteLore {
    pub litany: bool,
    pub names: Vec<MobId>,
    /// The level they hold Yhlgori at. A fight saved before levels existed
    /// says only whether they speak it.
    #[serde(deserialize_with = "level_or_spoken")]
    pub yhlgori: u32,
    /// Holds the role of Kraiark. A sheet does not say, so the world sets it.
    pub kraiark: bool,
    /// Ranks in Rites ([`crate::skills`]).
    #[serde(default)]
    pub skill: u32,
}

fn level_or_spoken<'de, D: serde::Deserializer<'de>>(from: D) -> Result<u32, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Held {
        Spoken(bool),
        Level(u32),
    }
    Ok(match Held::deserialize(from)? {
        Held::Spoken(true) => FLUENT,
        Held::Spoken(false) => 0,
        Held::Level(level) => level,
    })
}

impl RiteLore {
    /// What the sheet says of the speaker, without their office.
    pub fn from_sheet(sheet: &Character) -> RiteLore {
        RiteLore {
            litany: sheet.litany,
            names: sheet.spirit_names.clone(),
            yhlgori: sheet.tongue_level(Tongue::Yhlgori),
            kraiark: false,
            skill: sheet.skill(Skill::Rites),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == RiteLore::default()
    }

    /// The odds of speaking the rite correctly over `spirit` in a fight, with
    /// `willpower`. `None` for someone who does not know the litany.
    pub fn odds(&self, willpower: u32, spirit: Option<&MobId>) -> Option<RiteOdds> {
        self.weigh(willpower, spirit).map(|odds| RiteOdds {
            chance: odds.chance.clamp(RITE_MIN, RITE_MAX),
            ..odds
        })
    }

    /// The odds of speaking it in camp over a spirit that haunts the player.
    /// With nothing striking at them, a rested Kraiark can be sure of it.
    /// `over_self` when the speaker is the one it haunts.
    pub fn camp_odds(&self, willpower: u32, spirit: &MobId, over_self: bool) -> Option<RiteOdds> {
        let odds = self.weigh(willpower, Some(spirit))?;
        let harder = if over_self { RITE_OVER_SELF } else { 0 };
        Some(RiteOdds {
            chance: odds.chance.saturating_sub(harder).clamp(RITE_MIN, 100),
            over_self,
            ..odds
        })
    }

    /// The sum of the table, before any limit.
    fn weigh(&self, willpower: u32, spirit: Option<&MobId>) -> Option<RiteOdds> {
        if !self.litany {
            return None;
        }
        let mut chance = RITE_LITANY.saturating_add(willpower / RITE_WILLPOWER_PER_POINT);
        let mut missing = Vec::new();
        if spirit.is_some_and(|id| self.names.contains(id)) {
            chance = chance.saturating_add(RITE_NAME);
        } else {
            missing.push(RiteLack::Name);
        }
        chance = chance.saturating_add(match self.yhlgori {
            FLUENT.. => RITE_YHLGORI,
            level => level * RITE_YHLGORI_LEVEL,
        });
        if self.yhlgori < FLUENT {
            missing.push(RiteLack::Yhlgori);
        }
        chance = chance.saturating_add(self.skill * RITES_SKILL_ODDS);
        if self.kraiark {
            chance = chance.saturating_add(RITE_OFFICE);
        }
        Some(RiteOdds {
            chance,
            missing,
            over_self: false,
        })
    }
}

/// Something a speaker could learn that would make the rite surer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RiteLack {
    Name,
    Yhlgori,
}

/// The chance out of 100 of a correct rite, and what it lacks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RiteOdds {
    pub chance: u32,
    pub missing: Vec<RiteLack>,
    /// The speaker is the one the spirit haunts, which is harder.
    pub over_self: bool,
}

/// What a screen says when the speaker does not know the litany.
pub const NO_LITANY: &str = "This speaker does not know the litany. A Kraiark could teach it.";

impl std::fmt::Display for RiteOdds {
    /// "80% to speak the rite. Missing: Yhlgori."
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}% to speak the rite.", self.chance)?;
        if self.over_self {
            write!(f, " It is harder over yourself.")?;
        }
        if self.missing.is_empty() {
            return Ok(());
        }
        let missing: Vec<&str> = self
            .missing
            .iter()
            .map(|lack| match lack {
                RiteLack::Name => "the spirit's name",
                RiteLack::Yhlgori => "Yhlgori",
            })
            .collect();
        write!(f, " Missing: {}.", missing.join(", "))
    }
}
