//! Apokruphal teachings (levelling, step R10): for each of the nine Beyonds,
//! an unorthodox way to stand well with it.
//!
//! A teaching has to be found ([`crate::dialogue::Action::FindTeaching`]),
//! and then the player chooses whether to adhere to it, for that Beyond
//! alone. Adhering sets the ordinary standing aside as it was
//! ([`crate::Favor::ordinary`]) and counts another in its place, from
//! Unmarked. On that one nothing offends. The grave acts the teaching
//! embraces raise it instead, and so do its profane rites, each once.
//!
//! A profane rite can be seen by whoever is near. That starts a feared tale,
//! turns those near against the player, and the Ecumenci with them.
//!
//! The teachings are in `data/beyonds.ron`, and every one there is a
//! stand-in for Casimir to write. As with the rest of Favor, the game never
//! says who is listening, or whether a teaching is true.

use crate::character::Role;
use crate::command::{CommandError, Event};
use crate::faction::FactionId;
use crate::favor::{beyond_book, Beyond, CHOSEN, FAVOURED, PENANCE_HOURS};
use crate::ids::PersonId;
use crate::mythos::Tone;
use crate::rng::{derive, roll_chance, DOMAIN_PROFANE};
use crate::sun::is_daylight;
use crate::world::World;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// How long a profane rite takes, in hours. PLACEHOLDER.
pub const RITE_HOURS: u32 = 2;
/// How much each person near adds to the chance, out of 100, that a rite is
/// seen by daylight. PLACEHOLDER.
pub const SEEN_EACH: u32 = 25;
/// The most that chance comes to. PLACEHOLDER.
pub const SEEN_MOST: u32 = 95;
/// The size of the feared tale of someone seen at a profane rite.
/// PLACEHOLDER.
pub const PROFANE_TALE: u32 = 2;
/// How much attitude those near lose toward someone they saw. PLACEHOLDER.
pub const PROFANE_ATTITUDE: u32 = 10;
/// How much nearer to hostile the Ecumenci come. PLACEHOLDER.
pub const PROFANE_HOSTILITY: u32 = 10;

/// What a profane rite needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum RiteNeeds {
    /// The dark, wherever the party stands.
    Dark,
    /// The Beyond's own krypt.
    Krypt,
}

/// A profane rite of a teaching.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ProfaneRite {
    pub key: String,
    /// What the player did, to follow "You". People repeat it when it is
    /// seen.
    pub act: String,
    pub needs: RiteNeeds,
    /// One of the story's own, which can raise a standing to Chosen.
    #[serde(default)]
    pub chosen: bool,
}

/// The Apokruphal teaching of one Beyond, in `data/beyonds.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Teaching {
    /// What it is called. Blank until Casimir names it.
    pub name: String,
    /// Its words. Blank until Casimir writes them.
    pub text: String,
    /// The Beyond's grave acts, by key, that raise an adherent.
    pub embraces: Vec<String>,
    pub rites: Vec<ProfaneRite>,
}

/// How far the player has come by a teaching they have found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Path {
    /// Whether they adhere to it now.
    #[serde(default)]
    pub adheres: bool,
    #[serde(default)]
    pub standing: i32,
    /// The rites and embraced acts that have counted, by key.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub done: BTreeSet<String>,
}

impl Path {
    /// Counts `key`, once, and gives the new standing when it rose.
    fn rise(&mut self, key: &str, chosen: bool) -> Option<i32> {
        let most = if chosen { CHOSEN } else { FAVOURED };
        if !self.done.insert(key.to_string()) || self.standing >= most {
            return None;
        }
        self.standing += 1;
        Some(self.standing)
    }
}

impl Beyond {
    pub fn teaching(self) -> &'static Teaching {
        &self.def().teaching
    }

    /// What its teaching is called, in a sentence: "an Apokruphal teaching
    /// of Drake" until it has a name.
    pub fn teaching_name(self) -> String {
        match self.teaching().name.trim() {
            "" => format!("an Apokruphal teaching of {}", self.title()),
            name => name.to_string(),
        }
    }
}

/// The rite with this key, and whose teaching it is of.
pub(crate) fn rite_named(key: &str) -> Option<&'static ProfaneRite> {
    let teachings = beyond_book().beyonds.iter().map(|def| &def.teaching);
    let mut rites = teachings.flat_map(|teaching| &teaching.rites);
    rites.find(|rite| rite.key == key)
}

impl World {
    /// The player finds the teaching of `beyond`. It changes nothing until
    /// they adhere to it.
    pub(crate) fn find_teaching(&mut self, beyond: Beyond) -> Vec<Event> {
        if self.favor.paths.contains_key(&beyond) {
            return Vec::new();
        }
        self.favor.paths.insert(beyond, Path::default());
        vec![Event::TeachingFound { beyond }]
    }

    /// See [`crate::Command::Adhere`].
    pub(crate) fn adhere(&mut self, beyond: Beyond) -> Result<Vec<Event>, CommandError> {
        let path = self.favor.paths.get_mut(&beyond);
        let path = path.ok_or(CommandError::NoTeaching(beyond))?;
        if path.adheres {
            return Err(CommandError::AlreadyAdheres(beyond));
        }
        path.adheres = true;
        let standing = path.standing;
        Ok(vec![
            Event::TeachingTakenUp { beyond },
            Event::FavorChanged { beyond, standing },
        ])
    }

    /// The teaching the player can renounce here: one they adhere to, at its
    /// Beyond's own krypt.
    pub fn renounce_here(&self) -> Option<Beyond> {
        self.krypt_here()
            .filter(|beyond| self.favor.adheres(*beyond))
    }

    /// See [`crate::Command::Renounce`]. The ordinary standing counts again.
    pub(crate) fn renounce(&mut self) -> Result<(Vec<Event>, u32), CommandError> {
        let beyond = self
            .renounce_here()
            .ok_or(CommandError::NothingToRenounce)?;
        if let Some(path) = self.favor.paths.get_mut(&beyond) {
            path.adheres = false;
        }
        let standing = self.favor.standing(beyond);
        let events = vec![
            Event::TeachingRenounced { beyond },
            Event::FavorChanged { beyond, standing },
        ];
        Ok((events, PENANCE_HOURS))
    }

    /// The next profane rite of `beyond` the player can perform here and
    /// now: they adhere to its teaching, are not on a road, and have not
    /// performed it before.
    pub fn profane_rite_here(&self, beyond: Beyond) -> Option<&'static ProfaneRite> {
        let path = self.favor.paths.get(&beyond).filter(|path| path.adheres)?;
        if self.journey.is_some() || self.off_road.is_some() {
            return None;
        }
        let dark = !is_daylight(self.world_time(), self.party_latitude());
        let krypt = self.krypt_here() == Some(beyond);
        beyond.teaching().rites.iter().find(|rite| {
            let open = match rite.needs {
                RiteNeeds::Dark => dark,
                RiteNeeds::Krypt => krypt,
            };
            open && !path.done.contains(&rite.key)
        })
    }

    /// Everyone near enough to see what the player does here, their own
    /// companions and captives aside: the people at
    /// the same site.
    pub fn onlookers(&self) -> Vec<PersonId> {
        let near = self.nearby_npcs();
        let here = Some((self.party_at, self.party_site));
        let ids = (0..self.people.len()).map(|i| PersonId(i as u32));
        ids.filter(|&id| {
            let person = &self.people[id.index()];
            let there =
                near.contains(&id) || self.party_site.is_some() && self.current_site(id) == here;
            there
                && !person.in_party
                && person.captive.is_none()
                && !person.dead
                && person.sheet.is_some()
                && !person.is_player()
        })
        .collect()
    }

    /// The chance out of 100 that a profane rite performed here and now is
    /// seen. The dark halves it.
    pub fn chance_seen(&self) -> u32 {
        let chance = self.onlookers().len() as u32 * SEEN_EACH;
        let dark = !is_daylight(self.world_time(), self.party_latitude());
        let chance = if dark { chance / 2 } else { chance };
        chance.min(SEEN_MOST)
    }

    /// See [`crate::Command::PerformProfaneRite`].
    pub(crate) fn perform_profane_rite(
        &mut self,
        beyond: Beyond,
    ) -> Result<Vec<Event>, CommandError> {
        let rite = self
            .profane_rite_here(beyond)
            .ok_or(CommandError::NoProfaneRite(beyond))?;
        let index = |rites: &[ProfaneRite]| rites.iter().position(|r| r.key == rite.key);
        let which = index(&beyond.teaching().rites).unwrap_or(0) as u64;
        let fields = [beyond as u64, which, self.absolute_minute()];
        let roll = derive(self.game_seed(), DOMAIN_PROFANE, &fields);
        let seen = roll_chance(roll, self.chance_seen());
        let mut events = vec![Event::ProfaneRitePerformed {
            rite: rite.key.clone(),
        }];
        events.extend(self.rise(beyond, &rite.key, rite.chosen));
        if seen {
            events.extend(self.caught_at(rite)?);
        }
        Ok(events)
    }

    /// The player rises by a teaching for `key`, the first time.
    fn rise(&mut self, beyond: Beyond, key: &str, chosen: bool) -> Option<Event> {
        let path = self.favor.paths.get_mut(&beyond)?;
        let standing = path.rise(key, chosen)?;
        Some(Event::FavorChanged { beyond, standing })
    }

    /// An adherent of `beyond`'s teaching does a grave act: it offends
    /// nobody, and raises them when the teaching embraces it.
    pub(crate) fn embrace(&mut self, beyond: Beyond, act: &str) -> Option<Event> {
        let embraces = &beyond.teaching().embraces;
        let embraced = embraces.iter().any(|key| key == act);
        embraced.then(|| self.rise(beyond, act, false)).flatten()
    }

    /// Someone saw a profane rite.
    fn caught_at(&mut self, rite: &ProfaneRite) -> Result<Vec<Event>, CommandError> {
        let onlookers = self.onlookers();
        let by = onlookers.len() as u32;
        let mut events = vec![Event::ProfaneRiteSeen { by }];
        let key = format!("profane-{}", rite.key);
        let at = self.party_at;
        events.extend(self.start_tale(&key, &rite.act, at, Tone::Feared, PROFANE_TALE));
        for person in onlookers {
            let sheet = self.people[person.index()].sheet.as_mut();
            let Some(Role::Npc { attitude, .. }) = sheet.map(|sheet| &mut sheet.role) else {
                continue;
            };
            let index = attitude.saturating_sub(PROFANE_ATTITUDE);
            if index != *attitude {
                *attitude = index;
                events.push(Event::AttitudeChanged { person, index });
            }
        }
        // 0 is the most hostile.
        let (from, toward) = (FactionId::ECUMENCI, FactionId::PLAYER);
        if self.faction(&from).is_some() {
            let now = self.base_hostility_toward(&from, &toward);
            let index = now.saturating_sub(PROFANE_HOSTILITY);
            events.extend(self.set_hostility(from, toward, index)?);
        }
        Ok(events)
    }
}
