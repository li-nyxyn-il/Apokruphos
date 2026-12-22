//! Rites (Rites and Wards design, track P): the litany and its words, what a
//! speaker knows, and the odds of speaking it correctly.

use crate::character::{Character, Tongue};
use crate::mob::MobId;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// The chance out of 100 that knowing the litany gives. Without it there is
/// no rite to speak. This and the numbers below are the design's table, all
/// PLACEHOLDERS to tune.
pub const RITE_LITANY: u32 = 40;
/// Added for knowing the spirit's name.
pub const RITE_NAME: u32 = 20;
/// Added for speaking Yhlgori, the tongue of the litany.
pub const RITE_YHLGORI: u32 = 20;
/// Willpower is divided by this and added.
pub const RITE_WILLPOWER_PER_POINT: u32 = 10;
/// Added for holding the office of Kraiark.
pub const RITE_OFFICE: u32 = 10;
/// The least and the most the chance can be in a fight.
pub const RITE_MIN: u32 = 5;
pub const RITE_MAX: u32 = 95;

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
    /// Speaks Yhlgori. ASSUMPTION: Ecumene on a sheet counts as Yhlgori until
    /// it is taken out of the data (track R): it is a later tongue, formed
    /// after the events of the game (Casimir, 22 Dec 2026).
    pub yhlgori: bool,
    /// Holds the role of Kraiark. A sheet does not say, so the world sets it.
    pub kraiark: bool,
}

impl RiteLore {
    /// What the sheet says of the speaker, without their office.
    pub fn from_sheet(sheet: &Character) -> RiteLore {
        RiteLore {
            litany: sheet.litany,
            names: sheet.spirit_names.clone(),
            yhlgori: sheet
                .tongues
                .iter()
                .any(|t| matches!(t, Tongue::Yhlgori | Tongue::Ecumene)),
            kraiark: false,
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == RiteLore::default()
    }

    /// The odds of speaking the rite correctly over `spirit` in a fight, with
    /// `willpower`. `None` for someone who does not know the litany.
    pub fn odds(&self, willpower: u32, spirit: Option<&MobId>) -> Option<RiteOdds> {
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
        if self.yhlgori {
            chance = chance.saturating_add(RITE_YHLGORI);
        } else {
            missing.push(RiteLack::Yhlgori);
        }
        if self.kraiark {
            chance = chance.saturating_add(RITE_OFFICE);
        }
        Some(RiteOdds {
            chance: chance.clamp(RITE_MIN, RITE_MAX),
            missing,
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
}

/// What a screen says when the speaker does not know the litany.
pub const NO_LITANY: &str = "This speaker does not know the litany. A Kraiark could teach it.";

impl std::fmt::Display for RiteOdds {
    /// "80% to speak the rite. Missing: Yhlgori."
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}% to speak the rite.", self.chance)?;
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
