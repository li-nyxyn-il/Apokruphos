//! The death of the Pylgrym, which ends the telling of the story (Death and
//! Capture design; Decided, Casimir, 22 Dec 2026: the player is always the
//! Pylgrym, and never carries on as a companion).
//!
//! When the Pylgrym is killed the world keeps how it happened
//! ([`World::fallen`]) and stands still: [`World::apply`] refuses every
//! command but the dev menu's, and [`World::advance`] moves no clock. The
//! view shows the closing page ([`World::closing_page`]) and offers a save to
//! go back to.

use serde::{Deserialize, Serialize};

use crate::combat::Side;
use crate::ids::PersonId;
use crate::mob::MobId;
use crate::text::{list_text, person_name};
use crate::world::World;

/// Who killed the Pylgrym.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Slayer {
    Person(PersonId),
    /// An animal or a spirit of this kind.
    Mob(MobId),
    Unknown,
}

/// How the Pylgrym died. Where and when need no record: the world stops
/// there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fallen {
    pub by: Slayer,
    /// The companions who stood in the last fight, whatever became of them.
    pub with: Vec<PersonId>,
}

/// The page that closes a telling, in the journal's hand. PLACEHOLDER words.
///
/// The tales people tell of the Pylgrym join it with levelling's tales
/// (track R, step R6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosingPage {
    /// The Pylgrym's name.
    pub name: String,
    pub lines: Vec<String>,
}

impl World {
    /// True once the Pylgrym has been killed.
    pub fn pylgrym_dead(&self) -> bool {
        self.player().is_some_and(|player| player.dead)
    }

    /// What to remember of the fight that kills the Pylgrym, at the hands of
    /// `by` or of whatever fights on side `winner`.
    pub(crate) fn how_the_pylgrym_fell(&self, by: Option<PersonId>, winner: Side) -> Fallen {
        let player = self.player_id();
        let Some(active) = self.fight.as_ref() else {
            return Fallen {
                by: by.map_or(Slayer::Unknown, Slayer::Person),
                with: Vec::new(),
            };
        };
        let fighters = || active.fight.fighters.values();
        let by = by.map(Slayer::Person).or_else(|| {
            let mut mobs = fighters().filter(|f| f.side == winner && f.is_up());
            mobs.find_map(|f| active.mob_of(f.key).cloned())
                .map(Slayer::Mob)
        });
        Fallen {
            by: by.unwrap_or(Slayer::Unknown),
            with: fighters()
                .filter(|f| f.side == Side::PARTY)
                .filter_map(|f| active.person_of(f.key))
                .filter(|&id| Some(id) != player)
                .collect(),
        }
    }

    /// The closing page, once the Pylgrym is dead.
    pub fn closing_page(&self) -> Option<ClosingPage> {
        let player = self.player().filter(|player| player.dead)?;
        let mut lines = vec![format!("Fell {}, on {}.", self.where_it_ends(), self.date)];
        if let Some(fallen) = &self.fallen {
            match &fallen.by {
                Slayer::Person(id) => {
                    lines.push(format!("Killed by {}.", person_name(self, *id)));
                }
                Slayer::Mob(mob) => lines.push(format!("Killed by the {}.", mob.name())),
                Slayer::Unknown => {}
            }
        }
        if let Some(start) = self.started_on {
            lines.push(match self.date.days_since(start) {
                0 => "The road was not yet a day old.".to_string(),
                1 => "One day on the road.".to_string(),
                days => format!("{days} days on the road."),
            });
        }
        if let Some(fallen) = &self.fallen {
            let names: Vec<&str> = fallen
                .with
                .iter()
                .map(|id| person_name(self, *id))
                .collect();
            lines.push(if names.is_empty() {
                "Nobody else was there.".to_string()
            } else {
                format!("{} stood there too.", list_text(&names))
            });
        }
        Some(ClosingPage {
            name: player.name.clone(),
            lines,
        })
    }

    /// Where the party is, after "Fell".
    pub(crate) fn where_it_ends(&self) -> String {
        if let Some(off) = &self.off_road {
            return format!(
                "in open country, off the road from {} to {}",
                self.place_name(off.left.from),
                self.place_name(off.left.to)
            );
        }
        match &self.journey {
            Some(journey) => format!(
                "on the road from {} to {}",
                self.place_name(journey.from),
                self.place_name(journey.to)
            ),
            None => format!("in {}", self.place_name(self.party_at)),
        }
    }
}
