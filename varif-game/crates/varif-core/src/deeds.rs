//! Deeds and Character Level (levelling, step R4).
//!
//! A **deed** is something done for the first time: a quest ended, a temple
//! city reached, a kind of foe faced, a kind of spirit banished. Each counts
//! once for each person who was there, and doing it again counts for nothing.
//! Deeds are the only thing that raises a level, and a level is taken only
//! after a night's sleep.
//!
//! Deeds are kept on the sheet ([`Character::deeds`]), so a companion's are
//! their own. They are read from the events of each command, except the kind
//! of foe, which the fight itself knows when it ends, and a tongue, which only
//! the one who studied it gets ([`crate::tongues`]).

use crate::calendar::Date;
use crate::character::{Character, Tongue, BASE_LEVEL};
use crate::combat::Archetype;
use crate::command::Event;
use crate::ids::PersonId;
use crate::mob::MobId;
use crate::quest::QuestKind;
use crate::world::{JournalEntry, PlaceKind, World};
use serde::{Deserialize, Serialize};

/// The highest level, for the end of Act III. PLACEHOLDER: Casimir ruled
/// only that it is above 10, with most levels after the game's midpoint
/// (22 Dec 2026).
pub const MAX_LEVEL: u32 = 30;
/// The level the cheaper first steps lead up to. PLACEHOLDER.
pub const EARLY_LEVELS: u32 = 5;
/// Deeds a step costs below [`EARLY_LEVELS`]. PLACEHOLDER.
pub const EARLY_STEP: u32 = 3;
/// Deeds a step costs from [`EARLY_LEVELS`] on. PLACEHOLDER.
pub const LATER_STEP: u32 = 5;
/// What the end of a main quest counts as. Every other deed is 1.
pub const MAIN_QUEST_WORTH: u32 = 2;

/// Something done for the first time.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Deed {
    /// A quest the player knew of ended, in any way, failure included. The
    /// quest's key.
    Quest(String),
    /// Reached a temple city. The place's key.
    TempleCity(String),
    /// Came through a fight with this kind of foe, by winning or getting
    /// away.
    Foe(FoeKind),
    /// Banished this kind of spirit, or ended its haunt.
    Spirit(MobId),
    /// Studied a tongue up to this level ([`crate::tongues::DEED_LEVELS`]).
    Tongue { tongue: Tongue, level: u32 },
}

/// What counts as one kind of foe. PLACEHOLDER reading: an animal or a
/// spirit by its species, and a person by how they fight, so that picking
/// fights with every faction in turn earns nothing.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FoeKind {
    Mob(MobId),
    Person(Archetype),
}

/// One deed on a person's sheet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeedDone {
    pub deed: Deed,
    /// How many deeds it counts as.
    pub worth: u32,
    pub on: Date,
}

/// How many deeds the step from `level` to the next costs. `None` at the top.
pub fn step_cost(level: u32) -> Option<u32> {
    match level {
        MAX_LEVEL.. => None,
        EARLY_LEVELS.. => Some(LATER_STEP),
        _ => Some(EARLY_STEP),
    }
}

/// How many deeds it takes in all to go from level 1 to `level`.
pub fn deeds_to_reach(level: u32) -> u32 {
    (BASE_LEVEL..level).filter_map(step_cost).sum()
}

impl Character {
    /// How many deeds have been done since the last level was taken. Those
    /// past what a step costs carry over to the one after.
    pub fn deeds_in_hand(&self) -> u32 {
        let all = self.deeds.iter().map(|done| done.worth).sum::<u32>();
        all.saturating_sub(self.deeds_spent)
    }

    /// True when a night's sleep would raise the level.
    pub fn level_due(&self) -> bool {
        step_cost(self.level).is_some_and(|cost| self.deeds_in_hand() >= cost)
    }

    /// Writes the deed down, unless it was done before.
    fn do_deed(&mut self, deed: &Deed, worth: u32, on: Date) -> bool {
        if self.deeds.iter().any(|done| done.deed == *deed) {
            return false;
        }
        self.deeds.push(DeedDone {
            deed: deed.clone(),
            worth,
            on,
        });
        true
    }

    /// Takes every level the deeds pay for. True when there was one.
    fn take_levels(&mut self) -> bool {
        let before = self.level;
        while let Some(cost) = step_cost(self.level).filter(|&cost| self.deeds_in_hand() >= cost) {
            self.deeds_spent += cost;
            self.level += 1;
        }
        self.level > before
    }
}

impl World {
    /// Reads the deeds in what just happened, for everyone who goes
    /// with the player now ([`World::going`]).
    /// The tales in it come after ([`crate::mythos`]).
    pub(crate) fn record_deeds(&mut self, events: &[Event]) -> Vec<Event> {
        let mut done = self.deeds_in(events);
        done.extend(self.record_tales(events));
        done
    }

    fn deeds_in(&mut self, events: &[Event]) -> Vec<Event> {
        let mut deeds = Vec::new();
        for event in events {
            match event {
                // An unseen quest that ends says nothing, and one closed by a
                // rule, such as somebody's death, is no deed of the party's.
                Event::QuestEnded {
                    quest,
                    known: true,
                    reason: None,
                    ..
                } => {
                    let main = self
                        .quest(quest)
                        .is_some_and(|def| def.kind == QuestKind::Main);
                    let worth = if main { MAIN_QUEST_WORTH } else { 1 };
                    deeds.push((Deed::Quest(quest.clone()), worth));
                }
                Event::Arrived { at, .. } => {
                    if let Some(place) = self
                        .place(*at)
                        .filter(|place| place.kind == PlaceKind::TempleCity)
                    {
                        deeds.push((Deed::TempleCity(place.key.clone()), 1));
                    }
                }
                Event::SpiritBanished { mob, .. } | Event::HauntEnded { mob, .. } => {
                    deeds.push((Deed::Spirit(mob.clone()), 1));
                }
                _ => {}
            }
        }
        if deeds.is_empty() {
            return Vec::new();
        }
        let party = self.going();
        deeds
            .into_iter()
            .filter_map(|(deed, worth)| self.do_deed(&party, deed, worth))
            .collect()
    }

    /// Writes `deed` down for each of `people` who had not done it, and in
    /// the journal when the player is one of them. `None` when it was new to
    /// nobody.
    pub(crate) fn do_deed(&mut self, people: &[PersonId], deed: Deed, worth: u32) -> Option<Event> {
        let on = self.date;
        let people: Vec<PersonId> = people
            .iter()
            .copied()
            .filter(|id| {
                self.people
                    .get_mut(id.index())
                    .filter(|person| !person.dead)
                    .and_then(|person| person.sheet.as_mut())
                    .is_some_and(|sheet| sheet.do_deed(&deed, worth, on))
            })
            .collect();
        if people.is_empty() {
            return None;
        }
        if self.player_id().is_some_and(|id| people.contains(&id)) {
            let text = format!("A deed: {}.", crate::text::deed_text(self, &deed));
            self.journal.push(JournalEntry {
                date: on,
                at: self.party_at,
                text,
            });
        }
        Some(Event::DeedDone {
            people,
            deed,
            worth,
        })
    }

    /// The end of a night's sleep: everyone in the party takes the levels
    /// their deeds have earned, and companions choose skills. Nobody does while a fight is on, which is how
    /// a night that a haunting spirit broke ends.
    pub(crate) fn take_levels(&mut self) -> Vec<Event> {
        if self.fight.is_some() {
            return Vec::new();
        }
        let mut events = Vec::new();
        for person in self.party_members() {
            if let Some(sheet) = self.people[person.index()].sheet.as_mut() {
                if sheet.take_levels() {
                    events.push(Event::LevelTaken {
                        person,
                        level: sheet.level,
                    });
                }
            }
        }
        events.extend(self.companions_choose_skills());
        events
    }
}
