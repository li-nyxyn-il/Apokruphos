//! Lasting wounds (combat spec 7, milestone C6).
//!
//! Decided (Casimir, 8 Dec 2026): injuries are lasting wounds that heal over
//! days. A wound has a severity, a stat penalty and a heal timer on the game
//! clock, and it is saved on the character sheet. The shape and every
//! number here are PLACEHOLDERS.
//!
//! A fight gives a wound for a single hit of at least [`WOUND_DAMAGE`], and
//! one of [`DOWNED_SEVERITY`] to everyone it Downs. While a wound is open it
//! lowers the most health the body can hold ([`Severity::penalty`]). It
//! heals after [`Severity::heal_days`] days, fewer for a resilience above
//! the base; a night at an inn or a residence takes a further day off.

use serde::{Deserialize, Serialize};

/// How bad a wound is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Severity {
    Light,
    Serious,
    Grave,
}

/// The smallest single hit that leaves a wound. PLACEHOLDER (combat spec 7).
pub const WOUND_DAMAGE: u32 = 25;
/// The smallest single hits that leave a serious and a grave wound.
/// PLACEHOLDERS.
pub const SERIOUS_DAMAGE: u32 = 40;
pub const GRAVE_DAMAGE: u32 = 60;
/// The wound everyone Downed in a fight is left with. PLACEHOLDER: the spec
/// says only that being Downed always leaves one.
pub const DOWNED_SEVERITY: Severity = Severity::Serious;
/// However many wounds there are, the body can still hold this much health.
pub const MIN_MAX_HEALTH: u32 = 10;

impl Severity {
    pub const ALL: [Severity; 3] = [Severity::Light, Severity::Serious, Severity::Grave];

    pub fn name(self) -> &'static str {
        match self {
            Severity::Light => "light",
            Severity::Serious => "serious",
            Severity::Grave => "grave",
        }
    }

    /// The wound one hit of `damage` leaves, if any.
    pub fn for_hit(damage: u32) -> Option<Severity> {
        match damage {
            d if d >= GRAVE_DAMAGE => Some(Severity::Grave),
            d if d >= SERIOUS_DAMAGE => Some(Severity::Serious),
            d if d >= WOUND_DAMAGE => Some(Severity::Light),
            _ => None,
        }
    }

    /// Days to heal at the base resilience: 3, 10 and 30 (combat spec 7,
    /// PLACEHOLDERS).
    pub fn base_days(self) -> u32 {
        match self {
            Severity::Light => 3,
            Severity::Serious => 10,
            Severity::Grave => 30,
        }
    }

    /// Days to heal for someone of `resilience`: the base days, scaled down
    /// by resilience above [`crate::BASE_RESILIENCE`] (100 above the base
    /// halves them), and never less than one. PLACEHOLDER.
    pub fn heal_days(self, resilience: u32) -> u32 {
        let base = crate::BASE_RESILIENCE.max(1);
        let days = self.base_days() * base / resilience.max(base);
        days.max(1)
    }

    /// Health off the most the body can hold while the wound is open.
    /// PLACEHOLDERS: 5, 15 and 30.
    pub fn penalty(self) -> u32 {
        match self {
            Severity::Light => 5,
            Severity::Serious => 15,
            Severity::Grave => 30,
        }
    }
}

/// One open wound on a character sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wound {
    pub severity: Severity,
    /// Whole days until it heals. Each midnight takes one off, and a night
    /// at an inn or a residence one more; it heals at 0.
    pub days_left: u32,
    /// Tenths of a further day that tending has healed ([`crate::skills`]).
    #[serde(default, skip_serializing_if = "untended")]
    pub tended: u32,
}

fn untended(tenths: &u32) -> bool {
    *tenths == 0
}

impl Wound {
    /// `days` of healing, each with `tenths` more of a day from tending.
    /// True while the wound is still open.
    pub fn heal(&mut self, days: u32, tenths: u32) -> bool {
        self.days_left = self.days_left.saturating_sub(days);
        self.tend(days * tenths)
    }

    /// Takes `tenths` of a day off it. True while the wound is still open.
    pub fn tend(&mut self, tenths: u32) -> bool {
        self.tended += tenths;
        let days = self.tended / 10;
        self.tended %= 10;
        self.days_left = self.days_left.saturating_sub(days);
        self.days_left > 0
    }

    /// A new wound on someone of `resilience`.
    pub fn new(severity: Severity, resilience: u32) -> Wound {
        Wound {
            severity,
            days_left: severity.heal_days(resilience),
            tended: 0,
        }
    }
}
