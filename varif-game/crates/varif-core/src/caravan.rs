//! Places in a merchants' caravan (Notion, "Merchants and Trade (Design)",
//! plan track Q4): who can be asked, what it costs, and when one leaves.
//!
//! The lines are in `data/trade.ron` ([`CaravanLine`]). Every merchant in a
//! town a line starts from can be asked about it. What they answer is a node
//! made on the spot ([`CARAVANS_NODE`]), so every front end shows it as it
//! shows any other talk. A party with places ([`Ride`]) travels at caravan
//! pace, by the caravan's road only, until it arrives, leaves with
//! [`crate::Command::LeaveCaravan`], or lets the caravan go on without it.

use crate::dialogue::{Action, Choice, Condition, Node};
use crate::ids::{PersonId, PlaceId};
use crate::quest::BACK;
use crate::text::coins_text;
use crate::trade::trade_book;
use crate::units::{Distance, TravelMode};
use crate::world::World;
use serde::{Deserialize, Serialize};

/// The conversation node a merchant answers at. No tree can hold it: a key
/// in the data never starts with `<`.
pub const CARAVANS_NODE: &str = "<caravans>";
/// A caravan leaves on one day in this many.
pub const CARAVAN_DAYS: u64 = 3;
/// How far one copper takes one person.
pub const LEAGUES_PER_COPPER: u32 = 5;
/// The weight one fare has room for, beyond what its payer carries.
pub const FARE_LOAD: u32 = 100;
/// How long a caravan waits in a town for its passengers. PLACEHOLDER.
pub const CARAVAN_WAITS_MINUTES: u64 = 24 * 60;

/// A road caravans go, one way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaravanLine {
    /// The key of the town it leaves from.
    pub from: String,
    /// The key of the place it ends at.
    pub to: String,
    /// Which of every [`CARAVAN_DAYS`] days it leaves on, from 0.
    #[serde(default)]
    pub day: u64,
}

/// The party's places in a caravan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ride {
    /// Where the caravan ends.
    pub to: PlaceId,
    /// How many fares were paid. None when the party stands guard.
    pub fares: u32,
    /// The party travels free and fights whatever attacks.
    pub guard: bool,
    /// How the party travelled before, and will again.
    pub before: TravelMode,
    /// The minute the caravan goes on without the party, if it is in a town
    /// then.
    pub waits_until: u64,
}

/// Why the party no longer has places in a caravan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RideOver {
    Arrived,
    /// The party left it ([`crate::Command::LeaveCaravan`]).
    Left,
    /// It waited, and went on without the party.
    WentOn,
}

/// What one place costs over `length`: a copper for every five leagues or
/// part of five.
pub fn fare(length: Distance) -> u32 {
    let per_copper = Distance::from_leagues(LEAGUES_PER_COPPER).walk_minutes();
    length.walk_minutes().div_ceil(per_copper).max(1)
}

/// A caravan that can be asked about where the party is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaravanOffer {
    pub to: PlaceId,
    pub length: Distance,
    /// What a place costs each person.
    pub fare: u32,
    /// Days until it leaves, 0 for today.
    pub days: u64,
}

impl World {
    /// Whether the road to `to` leaves the party's town on its own side of
    /// the cliff, where there is one.
    fn gate_is_on_our_side(&self, to: PlaceId) -> bool {
        let Some(side) = self.cliff_side() else {
            return true;
        };
        let to_key = self.place(to).map(|place| place.key.as_str());
        let here = self.place(self.party_at);
        let gate = here.and_then(|here| here.site_cell(here.gate_for(to_key)?));
        let grid = here.and_then(|here| here.grid.as_ref());
        gate.and_then(|cell| grid?.cliff_side(cell)) == Some(side)
    }

    /// The caravans that leave from the town the party is in, and from its
    /// side of the cliff where one cuts the town in two.
    pub fn caravans_here(&self) -> Vec<CaravanOffer> {
        let Some(here) = self.place(self.party_at) else {
            return Vec::new();
        };
        let today = self.absolute_hour() / 24;
        trade_book()
            .caravans
            .iter()
            .filter(|line| line.from == here.key)
            .filter_map(|line| {
                let to = self.find_place(&line.to)?;
                let way = self.shortest_route(self.party_at, to)?;
                if !self.gate_is_on_our_side(*way.stops.first()?) {
                    return None;
                }
                let length = way.length;
                Some(CaravanOffer {
                    to,
                    length,
                    fare: fare(length),
                    days: (line.day + CARAVAN_DAYS - today % CARAVAN_DAYS) % CARAVAN_DAYS,
                })
            })
            .collect()
    }

    /// The next stop of the caravan the party rides with, from the town it
    /// is in.
    pub fn next_caravan_stop(&self) -> Option<PlaceId> {
        let ride = self.ride?;
        let way = self.shortest_route(self.party_at, ride.to)?;
        way.stops.first().copied()
    }

    /// Whether the person would be asked about caravans: a merchant, in a
    /// town one leaves from, while the party has no places in one.
    pub(crate) fn knows_caravans(&self, id: PersonId) -> bool {
        self.ride.is_none()
            && self
                .person(id)
                .is_some_and(|person| trade_book().merchant(&person.key).is_some())
            && !self.caravans_here().is_empty()
    }

    /// What a merchant says about the caravans that leave here, and what the
    /// player can ask for: places or guard duty on those leaving today.
    /// ASSUMPTION: the words are invented.
    pub(crate) fn caravan_node(&self) -> Node {
        let people = self.party().count() as u32;
        let mut line = Vec::new();
        let mut choices = Vec::new();
        for offer in self.caravans_here() {
            let place = self.place_name(offer.to);
            let when = match offer.days {
                0 => "leaves today".to_string(),
                1 => "leaves tomorrow".to_string(),
                days => format!("leaves in {days} days"),
            };
            line.push(format!(
                "The caravan to {place} {when}. A place is {}, for {} leagues.",
                coins_text(offer.fare),
                offer.length.leagues().ceil()
            ));
            if offer.days > 0 {
                continue;
            }
            let to = self.place(offer.to).map(|p| p.key.clone());
            let Some(to) = to else { continue };
            let mut ask = |text: String, guard: bool| {
                choices.push(Choice {
                    text,
                    when: Condition::Always,
                    actions: vec![Action::JoinCaravan {
                        to: to.clone(),
                        guard,
                    }],
                    next: None,
                });
            };
            let cost = offer.fare.saturating_mul(people);
            if cost <= self.party_purse() {
                let places = match people {
                    1 => "a place".to_string(),
                    _ => format!("{people} places"),
                };
                let cost = coins_text(cost);
                ask(format!("I'll pay for {places} to {place}: {cost}."), false);
            }
            ask(format!("We'll stand guard as far as {place}."), true);
        }
        line.push("Whoever stands guard rides free.".to_string());
        choices.push(Choice {
            text: "Another time.".to_string(),
            when: Condition::Always,
            actions: Vec::new(),
            next: Some(BACK.to_string()),
        });
        Node {
            key: CARAVANS_NODE.to_string(),
            line: line.join(" "),
            sprite: None,
            choices,
            hub: false,
            by: None,
        }
    }
}

/// What a merchant is asked about caravans, offered at every hub.
pub(crate) fn caravan_choice() -> Choice {
    Choice {
        text: "When does the next caravan leave?".to_string(),
        when: Condition::Always,
        actions: Vec::new(),
        next: Some(CARAVANS_NODE.to_string()),
    }
}
