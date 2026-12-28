//! What the company eats, burns and sleeps under (Companions and the Camp,
//! step T4).
//!
//! Everyone the party feeds, its captives among them, takes a ration and a
//! flask of water a day, and the day is counted at the night's rest. Each
//! fire takes a bundle of wood a night. More than two need tents, one for
//! every two of them, and more than eight need wagons
//! ([`wagons_needed`]). What runs short is shared out, so half the food
//! costs everyone half of what no food would.
//!
//! Every rule here goes by numbers, so that a band can one day stand for any
//! number of people.

use crate::camp_ground::{tents_for, PEOPLE_PER_TENT};
use crate::character::{Item, ItemType};
use crate::mob::OX;
use crate::stable::WAGON_OXEN;
use crate::trade::trade_book;
use crate::units::TravelMode;
use crate::world::World;
use serde::{Deserialize, Serialize};

/// How many can carry their stores and tents on their own backs (Casimir,
/// 23 Dec 2026).
pub const PEOPLE_ON_FOOT: u32 = 8;
/// How many more each wagon carries for (Casimir, 23 Dec 2026).
pub const PEOPLE_PER_WAGON: u32 = 12;
/// The key of a tent among the goods.
pub const TENT: &str = "tent";

/// The key of the chart the stars are read by among the goods.
pub const STAR_CHART: &str = "star-chart";

/// The name of the map the player holds to plan their way. It is a story
/// item and no merchant's good, so it can't be sold, dropped or taken.
/// PLACEHOLDER.
pub const MAP_ITEM: &str = "Map of the Neck";

/// One such map.
pub fn map_item() -> Item {
    Item {
        weight: 0,
        value: 0,
        story: true,
        ..Item::goods(MAP_ITEM, 1)
    }
}

/// How many wagons a company of `people` needs.
pub fn wagons_needed(people: u32) -> u32 {
    people
        .saturating_sub(PEOPLE_ON_FOOT)
        .div_ceil(PEOPLE_PER_WAGON)
}

/// How much there was of what was needed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Portion {
    pub had: u32,
    pub need: u32,
}

impl Portion {
    /// Of `need`, as much as there is among `held`.
    pub fn of(held: u32, need: u32) -> Portion {
        Portion {
            had: held.min(need),
            need,
        }
    }

    pub fn is_full(self) -> bool {
        self.had >= self.need
    }

    pub fn short(self) -> u32 {
        self.need.saturating_sub(self.had)
    }

    /// The part of `whole` that being this short costs, rounded up: nothing
    /// when there was enough, and all of it when there was none.
    pub fn cost(self, whole: u32) -> u32 {
        if self.is_full() {
            return 0;
        }
        let cost = u64::from(whole) * u64::from(self.short());
        cost.div_ceil(u64::from(self.need)) as u32
    }
}

/// What a night took from the stores, and what it lacked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Night {
    pub food: Portion,
    pub water: Portion,
    /// Bundles, one for each fire. None were needed on a rough halt.
    pub wood: Portion,
    /// People with a tent over them, of those who need one.
    pub shelter: Portion,
}

/// How long the company's stores last, and what it goes without.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stores {
    /// Everyone the party feeds.
    pub people: u32,
    /// Whole days until some of them go hungry.
    pub food_days: u32,
    pub water_days: u32,
    /// Whole nights with every fire lit.
    pub fire_nights: u32,
    /// People with a tent over them, of those who need one.
    pub shelter: Portion,
    /// Wagons on the move with the company, of those it needs. All of them
    /// in somebody else's caravan.
    pub wagons: Portion,
}

impl World {
    /// Everyone the party feeds and finds a bed for: its members and its
    /// captives.
    pub fn mouths(&self) -> u32 {
        self.company().people + self.captives().len() as u32
    }

    /// How many tents are in the party's packs.
    pub fn tents_carried(&self) -> u32 {
        trade_book()
            .good(TENT)
            .map_or(0, |tent| self.party_carries(|item| tent.is(item)))
    }

    /// Whether anyone in the party has a Star Chart.
    pub fn carries_star_chart(&self) -> bool {
        trade_book()
            .good(STAR_CHART)
            .is_some_and(|chart| self.party_carries(|item| chart.is(item)) > 0)
    }

    /// Whether anyone in the party has the map ([`MAP_ITEM`]) to hold.
    pub fn carries_map(&self) -> bool {
        self.party_carries(|item| item.story && item.name == MAP_ITEM) > 0
    }

    /// Of `people`, how many have a tent over them.
    pub(crate) fn shelter_for(&self, people: u32) -> Portion {
        if tents_for(people) == 0 {
            return Portion::default();
        }
        Portion::of(self.tents_carried().saturating_mul(PEOPLE_PER_TENT), people)
    }

    /// How many wagons go with the party now.
    pub fn wagons_driven(&self) -> u32 {
        if self.travel_mode != TravelMode::Caravan || self.ride.is_some() {
            return 0;
        }
        self.wagons.iter().filter(|w| w.stands.is_none()).count() as u32
    }

    /// How many wagons the party has the oxen to draw.
    pub fn wagon_teams(&self) -> u32 {
        self.party_animals(OX).count() as u32 / WAGON_OXEN
    }

    /// How long what the party carries lasts it.
    pub fn stores(&self) -> Stores {
        let people = self.mouths();
        let fires = self.fires_lit();
        let wagons = match self.ride {
            Some(_) => 0,
            None => wagons_needed(people),
        };
        let lasts = |kind, each: u32| self.party_holding(kind) / each.max(1);
        Stores {
            people,
            food_days: lasts(ItemType::Food, people),
            water_days: lasts(ItemType::Water, people),
            fire_nights: lasts(ItemType::Wood, fires),
            shelter: self.shelter_for(people),
            wagons: Portion::of(self.wagons_driven(), wagons),
        }
    }
}

impl Stores {
    /// The stores as a camp screen tells them, a line for each thing worth
    /// saying. PLACEHOLDER words.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![format!(
            "Food for {}. Water for {}. Wood for {}.",
            counted(self.food_days, "day"),
            counted(self.water_days, "day"),
            counted(self.fire_nights, "night"),
        )];
        match self.shelter {
            tents if tents.is_full() => {}
            Portion { had: 0, need } => {
                lines.push(format!("No tents. All {need} of you sleep in the open."));
            }
            tents => lines.push(format!(
                "Tents for {} of you. {} in the open.",
                tents.had,
                match tents.short() {
                    1 => "One sleeps".to_string(),
                    more => format!("{more} sleep"),
                }
            )),
        }
        if !self.wagons.is_full() {
            lines.push(format!(
                "A company of {} needs {} on the road, and has {}. Without them it carries less.",
                self.people,
                counted(self.wagons.need, "wagon"),
                match self.wagons.had {
                    0 => "none".to_string(),
                    had => had.to_string(),
                },
            ));
        }
        lines
    }
}

fn counted(count: u32, thing: &str) -> String {
    match count {
        1 => format!("1 {thing}"),
        _ => format!("{count} {thing}s"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wagon_past_eight_and_one_more_for_every_twelve() {
        let sizes = [(1, 0), (8, 0), (9, 1), (20, 1), (21, 2), (50, 4), (200, 16)];
        for (people, wagons) in sizes {
            assert_eq!(wagons_needed(people), wagons, "{people} people");
        }
    }

    #[test]
    fn being_half_short_costs_half() {
        assert_eq!(Portion::of(9, 4).cost(5), 0);
        assert_eq!(Portion::of(2, 4).cost(5), 3);
        assert_eq!(Portion::of(0, 4).cost(5), 5);
        assert_eq!(Portion::of(0, 0).cost(5), 0);
        assert_eq!(Portion::of(399, 400).cost(5), 1);
    }
}
