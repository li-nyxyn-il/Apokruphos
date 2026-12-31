//! Taming a wild animal (Fauna 6.10; Casimir, 31 Dec 2026: "I should be able
//! to tame bison and ride them if my animal handling skill is good enough").
//!
//! The player walks up to one that lets them ([`crate::roam::LOOKS_UP`]) and
//! holds out food, and again, until it follows. Nothing is rolled: the species
//! says what rank of [`Skill::AnimalHandling`] it asks for and how many times
//! it must eat from the hand ([`crate::mob::Taming`]), and each rank past that
//! saves a meal. It remembers who fed it until the day is over. Then it is an
//! animal with a name like any other the party owns, and can be ridden if its
//! kind can ([`crate::mob::is_ridden`]).
//!
//! READING: Fauna 6.10 has it take days. The animals that roam are drawn afresh
//! each day, so for now it takes one meeting. PLACEHOLDER: every number.

use crate::bubble::{Bubble, BubbleError, WorldGen};
use crate::command::{Command, CommandError, Event};
use crate::herds::{herds_near, Herd};
use crate::mob::{mob, Animal, MobId};
use crate::rng::derive;
use crate::roam::{day_number, MobUid};
use crate::skills::Skill;
use crate::space::WorldCell;
use crate::units::TravelMode;
use crate::world::World;
use crate::ItemType;
use serde::{Deserialize, Serialize};

/// How near the party an animal must be to eat from the hand, in cells.
/// PLACEHOLDER.
pub const HAND_REACH: i32 = 3;

/// How far an animal of a herd may have strayed from its place in it, as the
/// view has it wander, in cells.
const STRAYS: i32 = 40;

/// One wild animal, for as long as the day's creatures or the season's herds
/// last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WildId(pub u64);

/// A wild animal the party can walk up to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wild {
    /// One of the bubble's own.
    Roaming(MobUid),
    /// The animal of this number in the great herd with this key.
    OfHerd { herd: u64, animal: usize },
}

impl Wild {
    pub fn id(self) -> WildId {
        match self {
            Wild::Roaming(uid) => WildId(uid.0),
            Wild::OfHerd { herd, animal } => {
                WildId(derive(herd, crate::herds::DOMAIN_HERDS, &[animal as u64]))
            }
        }
    }
}

/// An animal that has eaten from the player's hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fed {
    pub who: WildId,
    pub meals: u32,
    /// The day it did, as [`day_number`] counts them.
    pub day: u64,
}

impl World {
    /// How many more meals it takes to tame `who`, one of `kind`. `None` when
    /// the player has not the skill for it, or nobody has.
    pub fn meals_to_tame(&self, kind: &MobId, who: WildId) -> Option<u32> {
        let taming = mob(kind)?.taming?;
        let spare = self.handling().checked_sub(taming.rank)?;
        let had = self.fed.iter().find(|fed| fed.who == who);
        let had = had.map_or(0, |fed| fed.meals);
        Some(taming.meals.saturating_sub(spare + had).max(1))
    }

    /// The player's rank in [`Skill::AnimalHandling`].
    fn handling(&self) -> u32 {
        let sheet = self
            .player_id()
            .and_then(|id| self.people[id.index()].sheet.as_ref());
        sheet.map_or(0, |sheet| sheet.skill(Skill::AnimalHandling))
    }

    /// Whether the party has tamed `who`, which is no longer out there.
    pub fn has_tamed(&self, who: WildId) -> bool {
        self.tamed.contains(&who)
    }

    /// See [`Command::Tame`].
    pub(crate) fn tame(&mut self, kind: &MobId, who: WildId) -> Result<Vec<Event>, CommandError> {
        let def = mob(kind).ok_or_else(|| CommandError::UnknownMob(kind.clone()))?;
        let taming = def
            .taming
            .ok_or_else(|| CommandError::NeverTame(kind.clone()))?;
        if self.ride.is_some() {
            return Err(CommandError::InCaravan);
        }
        if !self.in_the_wild() {
            return Err(CommandError::NotInTheWild);
        }
        if self.has_tamed(who) {
            return Err(CommandError::NeverTame(kind.clone()));
        }
        let left = self
            .meals_to_tame(kind, who)
            .ok_or_else(|| CommandError::ShiesFromYou {
                mob: kind.clone(),
                rank: taming.rank,
            })?;
        let player = self.player_id().ok_or(CommandError::NoPlayer)?;
        if self.party_holding(ItemType::Food) == 0 {
            return Err(CommandError::NothingToFeed(kind.clone()));
        }
        self.take_from_party(1, |item| item.item_type == ItemType::Food);
        let day = day_number(self.date);
        self.fed.retain(|fed| fed.day == day);
        if left > 1 {
            match self.fed.iter_mut().find(|fed| fed.who == who) {
                Some(fed) => fed.meals += 1,
                None => self.fed.push(Fed { who, meals: 1, day }),
            }
            return Ok(vec![Event::AteFromHand {
                mob: kind.clone(),
                left: left - 1,
            }]);
        }
        self.fed.retain(|fed| fed.who != who);
        self.tamed.insert(who);
        let name = self.give_animal(kind, player).unwrap_or_default();
        let mut events = vec![Event::Tamed {
            mob: kind.clone(),
            name,
        }];
        events.extend(self.settle_animals());
        Ok(events)
    }
}

impl World {
    /// See [`Command::Ride`].
    pub(crate) fn ride_animal(&mut self, name: &str) -> Result<Vec<Event>, CommandError> {
        if self.ride.is_some() {
            return Err(CommandError::InCaravan);
        }
        let ours = self.party_mounts().find(|animal| animal.name == name);
        let animal = ours
            .ok_or_else(|| CommandError::NotCarrying(name.to_string()))?
            .clone();
        if let Some(missing) = self.missing_for(TravelMode::Horse) {
            return Err(CommandError::CannotTravel(missing));
        }
        let player = self.player_id().ok_or(CommandError::NoPlayer)?;
        // Everyone rides the first they own. Whoever had this one takes the
        // player's.
        let had = self.mount_of(player).map(|mount| mount.name.clone());
        if let Some(had) = had.filter(|had| *had != animal.name) {
            for other in self.animals.iter_mut().filter(|a| a.name == had) {
                other.owner = animal.owner;
            }
        }
        self.animals.retain(|other| *other != animal);
        self.animals.insert(
            0,
            Animal {
                owner: player,
                ..animal
            },
        );
        Ok(self.change_travel_mode(TravelMode::Horse))
    }
}

impl Bubble {
    /// The player holds out food to `wild`, near the party ([`HAND_REACH`]).
    /// Once it is tame it leaves the wild ones.
    pub fn tame(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        wild: Wild,
    ) -> Result<Vec<Event>, BubbleError> {
        let near = |cell: WorldCell, reach: i32| {
            (cell.x - self.party.x).abs() <= reach && (cell.y - self.party.y).abs() <= reach
        };
        let kind = match wild {
            Wild::Roaming(uid) => {
                let one = self.mobs.iter().find(|m| m.uid == uid);
                one.filter(|m| near(m.cell, HAND_REACH))
                    .map(|m| m.def.clone())
            }
            Wild::OfHerd { herd, animal } => {
                let stands = |of: &Herd| {
                    let places = of.animals();
                    let place = places.get(animal);
                    place.is_some_and(|&place| near(of.cell_of(place), HAND_REACH + STRAYS))
                };
                herds_near(gen, world.absolute_minute(), self.party, STRAYS)
                    .into_iter()
                    .find(|of| of.key == herd && stands(of))
                    .map(|of| of.mob)
            }
        };
        let mob = kind.ok_or(BubbleError::OutOfReach)?;
        let who = wild.id();
        let events = world
            .apply(Command::Tame { mob, who })
            .map_err(BubbleError::Refused)?;
        if world.has_tamed(who) {
            self.mobs.retain(|m| WildId(m.uid.0) != who);
        }
        Ok(events)
    }
}
