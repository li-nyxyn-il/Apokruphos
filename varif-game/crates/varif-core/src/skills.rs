//! Skills (levelling, step R5): what a person does with each level.
//!
//! A level gives one point, and a point buys one rank of one skill. The
//! player spends their own ([`crate::Command::RaiseSkill`]). Companions
//! spend theirs after a night's sleep, by their background, so the same
//! person always takes the same path.
//!
//! No skill makes a body bigger: health, fatigue and resilience stay as they
//! are for everyone (levelling, question 2).

use crate::character::{Character, BASE_LEVEL};
use crate::command::Event;
use crate::ids::PersonId;
use crate::world::World;
use serde::{Deserialize, Serialize};

/// The most ranks a skill has. PLACEHOLDER.
pub const MAX_RANK: u32 = 5;
/// The level that opens each rank, from the first. PLACEHOLDER.
const RANK_LEVELS: [u32; MAX_RANK as usize] = [1, 1, 1, 10, 20];

/// Added to the chance to hit for each rank in the weapon's skill.
/// PLACEHOLDER.
pub const WEAPON_SKILL_HIT: u32 = 5;
/// Out of 100, how much less likely each rank of Riding makes a hit to land
/// on the horse. PLACEHOLDER.
pub const RIDING_SPARES: u32 = 10;
/// Out of 100, how much of the road's tiring each rank of Wayfaring takes
/// off. PLACEHOLDER.
pub const WAYFARING_EASES: u32 = 10;
/// Tenths of a day each rank of Tending adds to a day's healing.
/// PLACEHOLDER.
pub const TENDING_TENTHS: u32 = 1;
/// Added to the odds of a rite for each rank. PLACEHOLDER.
pub const RITES_SKILL_ODDS: u32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Skill {
    Blade,
    Spear,
    Bow,
    Brawl,
    Riding,
    Wayfaring,
    Tending,
    Rites,
    AnimalHandling,
}

impl Skill {
    pub const ALL: [Skill; 9] = [
        Skill::Blade,
        Skill::Spear,
        Skill::Bow,
        Skill::Brawl,
        Skill::Riding,
        Skill::Wayfaring,
        Skill::Tending,
        Skill::Rites,
        Skill::AnimalHandling,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Skill::Blade => "Blade",
            Skill::Spear => "Spear",
            Skill::Bow => "Bow",
            Skill::Brawl => "Brawl",
            Skill::Riding => "Riding",
            Skill::Wayfaring => "Wayfaring",
            Skill::Tending => "Tending",
            Skill::Rites => "Rites",
            Skill::AnimalHandling => "Animal Handling",
        }
    }

    /// What each rank gives, for a screen to show.
    pub fn note(self) -> &'static str {
        match self {
            Skill::Blade => "5 more to hit with swords, knives and axes",
            Skill::Spear => "5 more to hit with spears",
            Skill::Bow => "5 more to hit with bows",
            Skill::Brawl => "5 more to hit with fists, clubs and staves",
            Skill::Riding => "Blows are 10 points less likely to land on your horse",
            Skill::Wayfaring => "The road tires you a tenth less",
            Skill::Tending => "Wounds in your party heal a tenth faster",
            Skill::Rites => "5 more on the odds of a rite, once you know the litany",
            Skill::AnimalHandling => {
                "wild animals you hold food out to take to you sooner, a bison from rank 2"
            }
        }
    }
}

/// The level that opens `rank` of a skill. `None` past the last rank.
pub fn rank_opens_at(rank: u32) -> Option<u32> {
    let at = rank.checked_sub(1)? as usize;
    RANK_LEVELS.get(at).copied()
}

/// Why a rank cannot be taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillLock {
    NoPoints,
    Mastered(Skill),
    /// The next rank opens at this level.
    TooLow {
        opens_at: u32,
    },
}

/// The skills someone of `background` works at, first to last. PLACEHOLDER:
/// read from the words of the background, until backgrounds are a closed
/// list.
fn path_of(background: &str) -> [Skill; 3] {
    let background = background.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| background.contains(word));
    if has(&["kraiark", "hylvannus", "mother of", "elohaim"]) {
        [Skill::Rites, Skill::Tending, Skill::Wayfaring]
    } else if has(&["soldier", "sword", "warden", "gate", "admiral", "tribune"]) {
        [Skill::Spear, Skill::Blade, Skill::Riding]
    } else if has(&["nivaer", "nivisi", "hylvaer", "hylvisi", "pretender"]) {
        [Skill::Blade, Skill::Riding, Skill::Bow]
    } else if has(&["trade", "merchant", "stall", "carries", "road"]) {
        [Skill::Wayfaring, Skill::Riding, Skill::Brawl]
    } else if has(&["farm", "field"]) {
        [Skill::Brawl, Skill::Tending, Skill::AnimalHandling]
    } else {
        [Skill::Brawl, Skill::Wayfaring, Skill::Tending]
    }
}

impl Character {
    pub fn skill(&self, skill: Skill) -> u32 {
        self.skills.get(&skill).copied().unwrap_or(0)
    }

    /// Points not yet spent: one for each level above the first, less every
    /// rank held.
    pub fn skill_points(&self) -> u32 {
        let earned = self.level.saturating_sub(BASE_LEVEL);
        earned.saturating_sub(self.skills.values().sum())
    }

    /// Whether the next rank of `skill` can be taken now.
    pub fn can_raise(&self, skill: Skill) -> Result<(), SkillLock> {
        let opens_at = rank_opens_at(self.skill(skill) + 1).ok_or(SkillLock::Mastered(skill))?;
        if self.level < opens_at {
            return Err(SkillLock::TooLow { opens_at });
        }
        if self.skill_points() == 0 {
            return Err(SkillLock::NoPoints);
        }
        Ok(())
    }

    /// Spends a point on the next rank of `skill`, and returns it.
    pub(crate) fn raise_skill(&mut self, skill: Skill) -> Result<u32, SkillLock> {
        self.can_raise(skill)?;
        let rank = self.skills.entry(skill).or_insert(0);
        *rank += 1;
        Ok(*rank)
    }

    /// The skill a companion would take next: the lowest of the three on
    /// their path, and once those are as high as they go, any other. Nobody
    /// practises rites without the litany.
    fn next_skill(&self) -> Option<Skill> {
        let open = |skill: &Skill| {
            self.can_raise(*skill).is_ok() && (*skill != Skill::Rites || self.litany)
        };
        let lowest = |skills: &[Skill]| {
            let open = skills.iter().copied().filter(open);
            // The first of the lowest, in the order given.
            open.min_by_key(|skill| self.skill(*skill))
        };
        lowest(&path_of(&self.background)).or_else(|| lowest(&Skill::ALL))
    }

    /// Out of 100, how much of the road's tiring this person feels.
    pub fn road_strain_percent(&self) -> u32 {
        100u32.saturating_sub(self.skill(Skill::Wayfaring) * WAYFARING_EASES)
    }
}

impl World {
    /// Every companion spends what points they have.
    pub(crate) fn companions_choose_skills(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        for person in self.party_members() {
            let companion = &mut self.people[person.index()];
            if companion.is_player() || companion.dead {
                continue;
            }
            let Some(sheet) = companion.sheet.as_mut() else {
                continue;
            };
            while let Some(skill) = sheet.next_skill() {
                let Ok(rank) = sheet.raise_skill(skill) else {
                    break;
                };
                events.push(Event::SkillRaised {
                    person,
                    skill,
                    rank,
                });
            }
        }
        events
    }

    /// The best Tending in the party, which everyone in it heals by.
    pub(crate) fn party_tending(&self) -> u32 {
        let party = self.people.iter().filter(|p| p.in_party && !p.dead);
        let ranks = party.filter_map(|p| Some(p.sheet.as_ref()?.skill(Skill::Tending)));
        ranks.max().unwrap_or(0)
    }

    /// The player's points, unspent.
    pub fn skill_points(&self) -> u32 {
        let sheet = self.player().and_then(|player| player.sheet.as_ref());
        sheet.map_or(0, Character::skill_points)
    }

    /// The player spends a point on `skill`.
    pub(crate) fn raise_player_skill(&mut self, skill: Skill) -> Result<Event, SkillLock> {
        let person: PersonId = self.player_id().ok_or(SkillLock::NoPoints)?;
        let sheet = self.people[person.index()].sheet.as_mut();
        let rank = sheet.ok_or(SkillLock::NoPoints)?.raise_skill(skill)?;
        Ok(Event::SkillRaised {
            person,
            skill,
            rank,
        })
    }
}
