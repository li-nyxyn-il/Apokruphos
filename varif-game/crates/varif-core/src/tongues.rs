//! Language levels (levelling, step R2): how well a person holds a tongue,
//! and how the player gets better at one.
//!
//! A person holds a tongue at a level from 0 to 7, in Casimir's words from
//! the Design Bible ([`level_name`]). Learning is counted in hundredths of
//! the tongue. The last five before each level come free on reaching it, so
//! learning 10 brings level 1 and 15 hundredths.
//!
//! The tongues on a sheet ([`Character::tongues`]) are held in full, at
//! [`FLUENT`]. Those still being learned are kept beside them
//! ([`Character::learning`]) and move over when they are done. So data and
//! saves from before levels existed read as they always did, with every
//! listed tongue at 6.
//!
//! Aphlian and Maphlian are linked ([`Tongue::linked`]): whoever has studied
//! one holds some of the other. That is worked out from the studied level
//! each time and never written down, so the two cannot raise each other.

use crate::calendar::Date;
use crate::character::{Character, Tongue, BASE_FATIGUE};
use crate::command::Event;
use crate::deeds::Deed;
use crate::ids::PersonId;
use crate::world::{SiteKind, World};
use serde::{Deserialize, Serialize};

/// The level of a native speaker, and the highest study alone can reach.
pub const FLUENT: u32 = 6;
/// The highest level there is. It needs a teacher, a text and a task
/// ([`crate::library`]).
pub const SCHOLAR: u32 = 7;
/// The hundredths a tongue stands at on reaching each level, from level 0.
const HUNDREDTHS: [u32; 7] = [0, 15, 30, 45, 60, 75, 100];
/// How many of those hundredths come free on reaching the level.
const LEVEL_GIFT: u32 = 5;
/// The most that knowing one of two linked tongues gives of the other.
/// PLACEHOLDER: Casimir ruled only that it never makes anyone proficient.
pub const LINK_MOST: u32 = 3;
/// The levels of a tongue that are deeds ([`Deed::Tongue`]).
pub const DEED_LEVELS: [u32; 2] = [3, 6];

/// Hundredths an evening in camp with a fluent companion teaches.
/// PLACEHOLDER.
pub const EVENING_TEACHES: u32 = 2;
/// Hundredths a day at a nedia teaches. PLACEHOLDER.
pub const NEDIA_TEACHES: u32 = 5;
/// Hundredths the first talk of the day with a speaker teaches. PLACEHOLDER.
pub const TALK_TEACHES: u32 = 1;
/// How long an evening's lesson takes. PLACEHOLDER.
pub const EVENING_HOURS: u32 = 2;
/// How long a day at a nedia takes. PLACEHOLDER.
pub const NEDIA_HOURS: u32 = 8;
/// Below this much fatigue left, the player is too tired for an evening's
/// lesson. PLACEHOLDER.
pub const STUDY_MIN_FATIGUE: u32 = BASE_FATIGUE / 2;

/// A tongue someone is part of the way through.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Learning {
    pub tongue: Tongue,
    /// Hundredths of the tongue learned, from 1 to 99.
    pub learned: u32,
    /// The last day a talk taught some of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heard_on: Option<Date>,
}

/// Who or what teaches a [`Lesson`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Teacher {
    /// A companion, by the camp fire.
    Companion(PersonId),
    /// The nedia the party stands in.
    Nedia,
}

/// A tongue the player could study here and now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lesson {
    pub tongue: Tongue,
    pub teacher: Teacher,
}

/// The level that `learned` hundredths of a tongue make.
pub fn level_of(learned: u32) -> u32 {
    let reached = HUNDREDTHS.iter().filter(|&&given| learned >= given);
    reached.count() as u32 - 1
}

/// The hundredths someone who holds a tongue at `level` has learned.
pub fn hundredths_at(level: u32) -> u32 {
    HUNDREDTHS[level.min(FLUENT) as usize]
}

/// `learned` after learning `taught` more, with the free hundredths of each
/// level reached.
pub fn learn(learned: u32, taught: u32) -> u32 {
    let mut learned = learned.saturating_add(taught);
    for given in &HUNDREDTHS[1..] {
        if learned >= given - LEVEL_GIFT {
            learned = learned.max(*given);
        }
    }
    learned.min(hundredths_at(FLUENT))
}

/// What a level is called.
pub fn level_name(level: u32) -> &'static str {
    match level {
        0 => "Unlearned",
        1 => "Novice",
        2 => "Quaint",
        3 => "Broken",
        4 => "Grasping",
        5 => "Learned",
        6 => "Proficient",
        _ => "Scholar",
    }
}

/// The level of one linked tongue that studying the other to `studied` gives.
fn link_gives(studied: u32) -> u32 {
    (studied / 2).min(LINK_MOST)
}

impl Tongue {
    /// The tongue so near this one that knowing either gives some of the
    /// other (Casimir, 22 Dec 2026).
    pub fn linked(self) -> Option<Tongue> {
        match self {
            Tongue::Aphlian => Some(Tongue::Maphlian),
            Tongue::Maphlian => Some(Tongue::Aphlian),
            _ => None,
        }
    }
}

impl Character {
    /// The hundredths of `tongue` studied, leaving out what a linked tongue
    /// gives.
    fn studied(&self, tongue: Tongue) -> u32 {
        if self.tongues.contains(&tongue) {
            return hundredths_at(FLUENT);
        }
        let learning = self.learning.iter().find(|entry| entry.tongue == tongue);
        learning.map_or(0, |entry| entry.learned)
    }

    /// The level of `tongue` this person has studied, leaving out what a
    /// linked tongue gives.
    pub fn studied_level(&self, tongue: Tongue) -> u32 {
        if self.tongues.contains(&tongue) && self.scholar.contains(&tongue) {
            return SCHOLAR;
        }
        level_of(self.studied(tongue))
    }

    /// The hundredths of `tongue` this person has: those studied, or those a
    /// linked tongue gives when that is more.
    pub fn tongue_learned(&self, tongue: Tongue) -> u32 {
        let given = tongue
            .linked()
            .map_or(0, |other| link_gives(self.studied_level(other)));
        self.studied(tongue).max(hundredths_at(given))
    }

    /// The level this person holds `tongue` at, from 0 to 7. Everything that
    /// asks how well someone speaks asks here.
    pub fn tongue_level(&self, tongue: Tongue) -> u32 {
        level_of(self.tongue_learned(tongue)).max(self.studied_level(tongue))
    }

    /// Writes down that `learned` hundredths of `tongue` have been studied.
    /// All of them make it one of [`Character::tongues`], and none forgets
    /// it.
    fn set_studied(&mut self, tongue: Tongue, learned: u32) {
        let heard_on = self.heard_on(tongue);
        self.learning.retain(|entry| entry.tongue != tongue);
        if learned >= hundredths_at(FLUENT) {
            if !self.tongues.contains(&tongue) {
                self.tongues.push(tongue);
            }
            return;
        }
        self.tongues.retain(|known| *known != tongue);
        if learned > 0 {
            self.learning.push(Learning {
                tongue,
                learned,
                heard_on,
            });
        }
    }

    /// Sets the studied level of `tongue`, for the editor and the dev menu.
    /// A linked tongue can still hold it higher.
    pub fn set_tongue_level(&mut self, tongue: Tongue, level: u32) {
        self.set_studied(tongue, hundredths_at(level));
        self.scholar.retain(|known| *known != tongue);
        if level >= SCHOLAR {
            self.scholar.push(tongue);
        }
    }

    fn heard_on(&self, tongue: Tongue) -> Option<Date> {
        let learning = self.learning.iter().find(|entry| entry.tongue == tongue);
        learning.and_then(|entry| entry.heard_on)
    }
}

impl World {
    /// The tongues the player could study here and now: in camp and at an inn
    /// from each companion fluent in one while the evening is free, and at a nedia
    /// those it teaches. Empty once the day's lesson is had.
    pub fn lessons(&self) -> Vec<Lesson> {
        let Some(sheet) = self
            .player_id()
            .and_then(|id| self.person(id)?.sheet.as_ref())
        else {
            return Vec::new();
        };
        if sheet.studied_on == Some(self.date) {
            return Vec::new();
        }
        let mut lessons: Vec<Lesson> = Vec::new();
        let mut offer = |tongue: Tongue, teacher: Teacher| {
            let had = lessons.iter().any(|lesson| lesson.tongue == tongue);
            if !had && sheet.tongue_level(tongue) < FLUENT {
                lessons.push(Lesson { tongue, teacher });
            }
        };
        if self.camped || self.has_evening() {
            // A rough halt has no evening, and nobody teaches on the one
            // after a death.
            let taken = self.evening_is_spent() || self.mourned_tonight().is_some();
            let party = if !self.has_evening() || taken {
                Vec::new()
            } else if self.camped {
                self.party_members()
            } else {
                self.company_indoors()
            };
            for id in party {
                let Some(person) = self.person(id).filter(|p| !p.is_player() && !p.dead) else {
                    continue;
                };
                for tongue in person.sheet.iter().flat_map(|sheet| &sheet.tongues) {
                    offer(*tongue, Teacher::Companion(id));
                }
            }
        } else if let Some(taught) = self.nedia_here() {
            for tongue in taught {
                offer(*tongue, Teacher::Nedia);
            }
        }
        lessons
    }

    /// The tongues taught at the site the party stands at, when that is a
    /// nedia still in use.
    fn nedia_here(&self) -> Option<&[Tongue]> {
        if self.journey.is_some() || self.off_road.is_some() {
            return None;
        }
        let place = self.place(self.party_at)?;
        let site = place.site(self.party_site?)?;
        let temple = place.temple.as_ref().filter(|temple| !temple.ruined)?;
        (site.kind == SiteKind::Nedia).then_some(temple.tongues.as_slice())
    }

    /// The first talk of the day with someone who speaks a tongue teaches a
    /// little of it. The talk is in the first tongue on `speaker`'s sheet
    /// that the player is not fluent in.
    pub(crate) fn hear_tongue(&mut self, speaker: PersonId) -> Vec<Event> {
        let today = self.date;
        let Some(player) = self.player_id() else {
            return Vec::new();
        };
        let sheet_of = |id| self.person(id).and_then(|person| person.sheet.as_ref());
        let (Some(listener), Some(spoken)) = (sheet_of(player), sheet_of(speaker)) else {
            return Vec::new();
        };
        let heard = spoken
            .tongues
            .iter()
            .copied()
            .find(|tongue| listener.tongue_level(*tongue) < FLUENT);
        let Some(tongue) = heard.filter(|tongue| listener.heard_on(*tongue) != Some(today)) else {
            return Vec::new();
        };
        let events = self.teach(player, tongue, TALK_TEACHES);
        let sheet = self.people[player.index()].sheet.as_mut();
        let entry = sheet.and_then(|s| s.learning.iter_mut().find(|e| e.tongue == tongue));
        if let Some(entry) = entry {
            entry.heard_on = Some(today);
        }
        events
    }

    /// `person` learns `taught` hundredths of `tongue`, starting from what
    /// they hold of it. Reaching a level in [`DEED_LEVELS`] is a deed, unless
    /// a linked tongue had given it already.
    pub(crate) fn teach(&mut self, person: PersonId, tongue: Tongue, taught: u32) -> Vec<Event> {
        let Some(sheet) = self.people[person.index()].sheet.as_mut() else {
            return Vec::new();
        };
        let before = sheet.tongue_learned(tongue);
        let learned = learn(before, taught);
        if learned == before {
            return Vec::new();
        }
        sheet.set_studied(tongue, learned);
        let (from, level) = (level_of(before), level_of(learned));
        let mut events = vec![Event::TongueLearned {
            person,
            tongue,
            learned,
            risen_to: (level > from).then_some(level),
        }];
        for deed in DEED_LEVELS {
            if from < deed && level >= deed {
                let deed = Deed::Tongue {
                    tongue,
                    level: deed,
                };
                events.extend(self.do_deed(&[person], deed, 1));
            }
        }
        events
    }
}
