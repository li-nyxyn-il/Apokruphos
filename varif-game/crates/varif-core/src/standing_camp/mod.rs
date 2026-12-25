//! A camp that stands while the player is away from it (Companions and the
//! Camp, step T6).
//!
//! The player leaves a pitched camp with whoever was not told to go with them
//! ([`World::going`]), and walks or travels on. From then on there are two
//! companies:
//!
//! - **Those who went** are the party, as every other rule knows it.
//! - **Those who stayed** ([`World::camp_people`]) are out of the party. They
//!   eat from the camp's own stores ([`StandingCamp::stores`]) at the turn of
//!   each day, burn its wood and sleep in its tents, and their spirits rise
//!   and fall as they would with the player ([`crate::staying`]). Whoever has
//!   had enough tells the one in charge, and is gone some days later. The
//!   player hears of it on their return.
//!
//! Nothing is in two places: what the camp keeps leaves the party's packs, and
//! comes back to them when the two meet. They meet when the player goes back
//! ([`Command::JoinCamp`]), or when they send for the company
//! ([`Command::SendForCamp`]) and it finds them.
//!
//! Captives and the dead go with the player. The camp is not raided while the
//! player is away. Every number and every word here is a PLACEHOLDER.

use serde::{Deserialize, Serialize};

use crate::bands::BandNews;
use crate::calendar::MINUTES_PER_HOUR;
use crate::camp_ground::{fires_with, tents_for, CampLayout, PEOPLE_PER_TENT};
use crate::captivity::{CaptiveOption, CaptivePage};
use crate::character::{Item, ItemType};
use crate::command::{
    AdvanceKind, Command, CommandError, Event, CAMP_FIRE_RESILIENCE, PACK_UP_HOURS,
};
use crate::ids::{PersonId, PlaceId, SiteId};
use crate::mob::{Animal, HORSE};
use crate::offroad::{step_quarters, QUARTERS_PER_MINUTE};
use crate::provisions::{Night, Portion, TENT};
use crate::space::WorldCell;
use crate::stable::Spot;
use crate::staying::{Answer, Cause, Warning};
use crate::text::{list_text, person_name};
use crate::town::CellPos;
use crate::trade::trade_book;
use crate::units::{Distance, GameMinutes, Terrain, TravelMode};
use crate::world::{Journey, OffRoad, World};

mod moving;
mod pages;

/// How near the camp the party must be to walk back to it at once.
pub const CAMP_REACH: Distance = Distance::from_leagues(1);

/// How the stores are shared out when the player leaves the camp standing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Split {
    /// The same for everyone, whether they go or stay.
    ByHeads,
    /// Three times as much for each who stays.
    MoreForCamp,
    /// Three times as much for each who goes.
    MoreForRoad,
}

impl Split {
    pub const ALL: [Split; 3] = [Split::ByHeads, Split::MoreForCamp, Split::MoreForRoad];

    /// Of `total`, what stays with `stay` people when `go` leave.
    fn kept(self, total: u32, stay: u32, go: u32) -> u32 {
        let (each_stays, each_goes) = match self {
            Split::ByHeads => (1, 1),
            Split::MoreForCamp => (3, 1),
            Split::MoreForRoad => (1, 3),
        };
        let (stay, go) = (
            u64::from(stay) * each_stays,
            u64::from(go.max(1)) * each_goes,
        );
        (u64::from(total) * stay / (stay + go)) as u32
    }
}

/// Where a company stands: in a place, on a road, or off one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standpoint {
    pub at: PlaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<SiteId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<CellPos>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub journey: Option<Journey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_road: Option<OffRoad>,
}

impl Standpoint {
    fn in_place(at: PlaceId) -> Standpoint {
        Standpoint {
            at,
            site: None,
            pos: None,
            journey: None,
            off_road: None,
        }
    }

    /// The road it is on or beside, as it was walking it.
    pub fn road(&self) -> Option<Journey> {
        self.journey.or(self.off_road.map(|off| off.left))
    }

    /// How far it is along the road from its end `end`, if it is on one with
    /// that end.
    fn along_from(&self, end: PlaceId) -> Option<Distance> {
        let road = self.road()?;
        if road.from == end {
            Some(road.walked)
        } else {
            (road.to == end).then(|| road.left())
        }
    }

    /// How far off the road it is, as the time it takes to walk back.
    fn off(&self) -> Distance {
        self.off_road.map_or(Distance::ZERO, |off| {
            across(off.stepped_off.unwrap_or(off.cell), off.cell)
        })
    }

    /// How far apart the two are, where they are in the same place, on the
    /// same road, or one on a road and the other at its end.
    fn apart(&self, other: &Standpoint) -> Option<Distance> {
        if let (Some(a), Some(b)) = (self.off_road, other.off_road) {
            return Some(across(a.cell, b.cell));
        }
        let along = match (self.road(), other.road()) {
            (None, None) => return (self.at == other.at).then_some(Distance::ZERO),
            (None, Some(_)) => other.along_from(self.at)?,
            (Some(_), None) => self.along_from(other.at)?,
            (Some(a), Some(_)) => {
                // Both ends must be the same: two roads can meet in a town.
                other.along_from(a.to)?;
                let (a, b) = (a.walked, other.along_from(a.from)?);
                a.max(b) - a.min(b)
            }
        };
        Some(along + self.off() + other.off())
    }
}

/// The walk straight across rough country from one cell to another.
fn across(a: WorldCell, b: WorldCell) -> Distance {
    let (dx, dy) = (
        i64::from(a.x) - i64::from(b.x),
        i64::from(a.y) - i64::from(b.y),
    );
    let quarters = (dx * dx + dy * dy).isqrt() as u64 * u64::from(step_quarters(Terrain::Rough));
    Distance::from_walk_minutes(quarters.div_ceil(u64::from(QUARTERS_PER_MINUTE)) as u32)
}

/// The company on its way to where the player sent for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coming {
    pub to: PlaceId,
    /// The minute the word has reached the camp and it is packed up.
    pub sets_out: u64,
    pub arrives: u64,
    /// Where its wagons will stand.
    spot: Spot,
}

/// What the one in charge tells the player when they are back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct News {
    person: PersonId,
    cause: Option<Cause>,
    /// False for someone who has only warned them.
    gone: bool,
}

/// The camp that stands without the player, or the company that has packed
/// it up and waits somewhere.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandingCamp {
    pub stands: Standpoint,
    /// False once the company has packed up to come to the player.
    pub pitched: bool,
    /// Where everything in it stands, as [`World::camp`] had it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<CampLayout>,
    /// What those who stayed live on, and what else was left with them.
    #[serde(default)]
    pub stores: Vec<Item>,
    /// The animals nobody who went took along.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animals: Vec<Animal>,
    /// Where the wagons were left.
    spot: Spot,
    /// The company drove its wagons, and will again.
    #[serde(default)]
    drove: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coming: Option<Coming>,
    /// A payday passed with the purse away.
    #[serde(default)]
    payday_passed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    news: Vec<News>,
    /// What became of the bands in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    band_news: Vec<BandNews>,
}

impl StandingCamp {
    fn holding(&self, kind: ItemType) -> u32 {
        let held = self.stores.iter().filter(|item| item.item_type == kind);
        held.map(|item| item.count).sum()
    }

    fn tents(&self) -> u32 {
        let Some(tent) = trade_book().good(TENT) else {
            return 0;
        };
        let tents = self.stores.iter().filter(|item| tent.is(item));
        tents.map(|item| item.count).sum()
    }

    /// Takes up to `need` of `kind` out of the stores.
    fn take(&mut self, kind: ItemType, need: u32) -> Vec<Item> {
        let mut left = need;
        let mut taken = Vec::new();
        for item in self.stores.iter_mut().filter(|i| i.item_type == kind) {
            let count = item.count.min(left);
            if count > 0 {
                taken.push(Item {
                    count,
                    ..item.clone()
                });
                item.count -= count;
                left -= count;
            }
        }
        self.stores.retain(|item| item.count > 0);
        taken
    }

    /// The cell the camp stands round, where that is known.
    pub fn cell(&self) -> Option<WorldCell> {
        let fire = self.layout.as_ref().and_then(|l| Some(l.fires.first()?.at));
        fire.or(self.stands.off_road.map(|off| off.cell))
    }
}

/// How long the stores of a camp last those in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CampStores {
    pub food_days: u32,
    pub water_days: u32,
    pub fire_nights: u32,
}

/// The next thing to do on the way back to the camp ([`World::camp_leg`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CampLeg {
    /// It is near enough to walk back to: [`Command::JoinCamp`].
    Join,
    /// An order along the roads.
    Order(Command),
    /// The party is off the road: it goes to the nearest one first, by the
    /// way to this place ([`crate::back_to_the_road`]).
    Across(PlaceId),
}

impl World {
    /// Where the party is, to come back to.
    pub(crate) fn standpoint(&self) -> Standpoint {
        Standpoint {
            at: self.party_at,
            site: self.party_site,
            pos: self.party_pos,
            journey: self.journey,
            off_road: self.off_road,
        }
    }

    /// The living who stayed with the standing camp.
    pub fn camp_people(&self) -> Vec<PersonId> {
        let people = self.people.iter().enumerate();
        people
            .filter(|(_, person)| person.at_camp && !person.dead)
            .map(|(index, _)| PersonId(index as u32))
            .collect()
    }

    /// How many are in the standing camp, those in bands too.
    pub fn camp_heads(&self) -> u32 {
        (self.camp_people().len() as u32).saturating_add(self.banded(true))
    }

    /// Those of the company who would stay if the player left the camp now.
    pub fn would_stay(&self) -> Vec<PersonId> {
        let going = self.going();
        let mut stay = self.party_members();
        stay.retain(|id| !going.contains(id));
        stay
    }

    /// Who is in charge of the camp without the player, or would be: whoever
    /// the player chose, or else whoever thinks best of them.
    pub fn who_minds_camp(&self) -> Option<PersonId> {
        let people = match self.standing_camp {
            Some(_) => self.camp_people(),
            None => self.would_stay(),
        };
        let regard = |id: &PersonId| {
            let sheet = self.people[id.index()].sheet.as_ref();
            sheet.and_then(|sheet| sheet.role.attitude()).unwrap_or(0)
        };
        self.camp_minder
            .filter(|id| people.contains(id))
            .or_else(|| people.into_iter().rev().max_by_key(regard))
    }

    /// See [`Command::PutInCharge`].
    pub(crate) fn put_in_charge(&mut self, person: PersonId) -> Result<Vec<Event>, CommandError> {
        if !self.camped {
            return Err(CommandError::NotCamped);
        }
        if !self.would_stay().contains(&person) {
            return Err(CommandError::NotStaying(person));
        }
        self.camp_minder = Some(person);
        Ok(vec![Event::PutInCharge { person }])
    }

    /// Why the camp cannot be left standing now.
    fn may_leave_camp(&self) -> Result<(), CommandError> {
        if !self.camped {
            return Err(CommandError::NotCamped);
        }
        if self.rough_halt {
            return Err(CommandError::NoCampToLeave);
        }
        if self.standing_camp.is_some() {
            return Err(CommandError::CampStandsElsewhere);
        }
        if self.ride.is_some() {
            return Err(CommandError::InCaravan);
        }
        Ok(())
    }

    /// See [`Command::LeaveCamp`].
    pub(crate) fn leave_camp(&mut self, split: Split) -> Result<Vec<Event>, CommandError> {
        self.may_leave_camp()?;
        let staying = self.would_stay();
        let minder = self.who_minds_camp();
        // The bands stay with the camp, whoever leads them.
        let stay = staying.len() as u32 + self.banded(false);
        let go = self.mouths() - stay;

        // The stores are the whole company's, whoever's pack they are in.
        let mut stores = Vec::new();
        let mut for_the_road = Vec::new();
        for kind in [ItemType::Food, ItemType::Water, ItemType::Wood] {
            let is = |item: &Item| item.item_type == kind && !item.story;
            let total = self.party_carries(is);
            let kept = split.kept(total, stay, go);
            stores.extend(self.take_from_party(kept, is));
            for_the_road.extend(self.take_from_party(total - kept, is));
        }
        // The tents stay up, and the purse goes with the player.
        if let Some(tent) = trade_book().good(TENT) {
            let tents = self.tents_carried();
            stores.extend(self.take_from_party(tents, |item| tent.is(item)));
        }
        let coin = |item: &Item| item.item_type.coin_value().is_some() && !item.story;
        let coins = self.party_carries(coin);
        for_the_road.extend(self.take_from_party(coins, coin));
        self.give_to_player(for_the_road);

        // Each who goes rides a horse if there is one. The rest of the
        // animals stay, if there is anyone to mind them.
        self.settle_animals();
        let drove = self.travel_mode == TravelMode::Caravan;
        let spot = self.party_spot();
        for wagon in self.wagons.iter_mut().filter(|w| w.stands.is_none()) {
            wagon.stands = Some(spot);
            wagon.gone_at = None;
        }
        for id in &staying {
            let person = &mut self.people[id.index()];
            person.in_party = false;
            person.at_camp = true;
        }
        for band in &mut self.hired_bands {
            band.at_camp = true;
        }
        let animals = self.spare_animals(stay > 0);
        self.standing_camp = Some(StandingCamp {
            stands: self.standpoint(),
            pitched: true,
            layout: self.camp.take(),
            stores,
            animals,
            spot,
            drove,
            coming: None,
            payday_passed: false,
            news: Vec::new(),
            band_news: Vec::new(),
        });
        self.strike_camp();
        if self.travel_mode != TravelMode::Horse || self.missing_for(TravelMode::Horse).is_some() {
            self.travel_mode = TravelMode::OnFoot;
        }
        self.leave_what_is_too_heavy();
        self.camp_minder = minder;
        Ok(vec![Event::CampLeft {
            people: stay,
            minder,
        }])
    }

    /// Takes the party's animals nobody rides out of the party, when the camp
    /// has someone to mind them: its oxen, and all but one horse for each who
    /// goes.
    fn spare_animals(&mut self, minded: bool) -> Vec<Animal> {
        if !minded {
            return Vec::new();
        }
        let (mut kept, mut spare) = (Vec::new(), Vec::new());
        let mut ridden: Vec<PersonId> = Vec::new();
        for animal in std::mem::take(&mut self.animals) {
            let owner = animal.owner;
            let with_us = self.people[owner.index()].in_party;
            let rides =
                animal.mob.as_str() == HORSE && !animal.condition.dead && !ridden.contains(&owner);
            if with_us && !rides && !animal.condition.dead {
                spare.push(animal);
            } else {
                if with_us && rides {
                    ridden.push(owner);
                }
                kept.push(animal);
            }
        }
        self.animals = kept;
        spare
    }

    /// Leaves with the camp whatever the party could not set out with, the
    /// heaviest first.
    fn leave_what_is_too_heavy(&mut self) {
        loop {
            let over = self.party_load().saturating_sub(self.party_load_limit());
            let packs = self.party().filter_map(|person| person.sheet.as_ref());
            let goods = packs.flat_map(|sheet| &sheet.inventory);
            let heaviest = goods
                .filter(|item| item.load() > 0 && !item.story)
                .max_by_key(|item| item.load())
                .cloned();
            let Some(item) = heaviest.filter(|_| over > 0) else {
                return;
            };
            let each = item.load().div_ceil(item.count).max(1);
            let count = over.div_ceil(each).min(item.count);
            let left = self.take_from_party(count, |other| *other == item);
            if let Some(camp) = &mut self.standing_camp {
                camp.stores.extend(left);
            }
        }
    }

    fn give_to_player(&mut self, items: Vec<Item>) {
        let player = self.people.iter_mut().find(|person| person.is_player());
        if let Some(sheet) = player.and_then(|player| player.sheet.as_mut()) {
            for item in items {
                sheet.carry(item);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_split_never_makes_or_loses_anything() {
        for split in Split::ALL {
            for total in [0, 1, 7, 100, u32::MAX] {
                for (stay, go) in [(0, 1), (1, 1), (3, 6), (400, 6)] {
                    let kept = split.kept(total, stay, go);
                    assert!(kept <= total);
                    assert!(stay > 0 || kept == 0);
                }
            }
        }
        assert_eq!(Split::ByHeads.kept(90, 3, 6), 30);
        assert_eq!(Split::MoreForCamp.kept(90, 3, 6), 54);
        assert_eq!(Split::MoreForRoad.kept(105, 3, 6), 15);
    }
}
