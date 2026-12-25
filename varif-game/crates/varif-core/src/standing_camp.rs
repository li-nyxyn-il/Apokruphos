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

    /// The walk back to the camp, when the party is within [`CAMP_REACH`] of
    /// it and it is not on its way elsewhere.
    pub fn camp_is_near(&self) -> Option<GameMinutes> {
        let camp = self.standing_camp.as_ref()?;
        let gone = |coming: Coming| self.absolute_minute() >= coming.sets_out;
        if camp.coming.is_some_and(gone) {
            return None;
        }
        let apart = camp.stands.apart(&self.standpoint())?;
        (apart <= CAMP_REACH).then(|| GameMinutes::new(apart.walk_minutes()))
    }

    /// See [`Command::JoinCamp`].
    pub(crate) fn join_camp(&mut self) -> Result<Vec<Event>, CommandError> {
        if self.standing_camp.is_none() {
            return Err(CommandError::NoCampStands);
        }
        if self.camped {
            return Err(CommandError::StillCamped);
        }
        if self.ride.is_some() {
            return Err(CommandError::InCaravan);
        }
        let walk = self.camp_is_near().ok_or(CommandError::CampNotNear)?;
        let mut events = Vec::new();
        if !walk.is_zero() {
            events.extend(self.advance(walk.minutes(), AdvanceKind::Spend).events);
        }
        // Something may have come of the time it took.
        if self.fight.is_some() || self.is_held() || self.camp_is_near().is_none() {
            return Ok(events);
        }
        self.meet_camp(&mut events);
        Ok(events)
    }

    /// The party and the camp are one company again, where the camp is.
    fn meet_camp(&mut self, events: &mut Vec<Event>) {
        let people = self.camp_people();
        let Some(camp) = self.standing_camp.take() else {
            return;
        };
        self.stand_at(&camp.stands);
        if camp.pitched {
            self.strike_camp();
            self.camped = true;
            self.camp = camp.layout;
        }
        for person in self.people.iter_mut().filter(|person| person.at_camp) {
            person.at_camp = false;
            person.in_party = !person.dead;
            person.at = camp.stands.at;
        }
        for band in &mut self.hired_bands {
            band.at_camp = false;
        }
        self.animals.extend(camp.animals);
        self.give_to_player(camp.stores);
        events.push(Event::CampJoined {
            people: people.len() as u32 + self.banded(false),
            pitched: camp.pitched,
        });
        for News {
            person,
            cause,
            gone,
        } in camp.news
        {
            events.push(match (gone, cause) {
                (false, Some(cause)) => Event::WarnedAtCamp { person, cause },
                _ => Event::WalkedOut { person, cause },
            });
        }
        events.extend(camp.band_news.into_iter().map(Event::BandLeaves));
        if camp.payday_passed {
            self.pay_everyone(&people, events);
        }
        if camp.drove && self.missing_for(TravelMode::Caravan).is_none() {
            self.change_travel_mode(TravelMode::Caravan);
        }
        events.extend(self.settle_animals());
    }

    /// Puts the party where the camp is. In the same place it stays where it
    /// stands.
    fn stand_at(&mut self, there: &Standpoint) {
        if !self.away() && there.road().is_none() && self.party_at == there.at {
            return;
        }
        // The day's meeting on the road is not rolled for again.
        let rolled = (self.journey.and_then(|j| j.last_encounter_roll))
            .max(self.off_road.and_then(|off| off.last_encounter_roll));
        self.party_at = there.at;
        self.party_site = there.site;
        self.party_pos = there.pos;
        self.town_walk = None;
        self.journey = there.journey.map(|journey| Journey {
            last_encounter_roll: rolled.max(journey.last_encounter_roll),
            ..journey
        });
        self.off_road = there.off_road.map(|off| OffRoad {
            last_encounter_roll: rolled.max(off.last_encounter_roll),
            ..off
        });
        for person in self.people.iter_mut().filter(|person| person.in_party) {
            person.at = there.at;
        }
    }

    /// How far the camp is by road from the place `to`.
    pub(crate) fn camp_road_to(&self, to: PlaceId) -> Option<Distance> {
        let camp = &self.standing_camp.as_ref()?.stands;
        let by = |end: PlaceId| -> Option<Distance> {
            if end == to {
                return Some(Distance::ZERO);
            }
            Some(self.shortest_route(end, to)?.length)
        };
        let way = match camp.road() {
            None => by(camp.at),
            Some(road) => {
                let back = by(road.from).map(|rest| rest + road.walked);
                let on = by(road.to).map(|rest| rest + road.left());
                back.into_iter().chain(on).min()
            }
        }?;
        Some(way + camp.off())
    }

    /// How long until the company would be here if the player sent for it
    /// now: a rider there, the pack-up, and the way back at its own pace.
    fn camp_would_take(&self) -> Result<(GameMinutes, GameMinutes), CommandError> {
        let camp = self
            .standing_camp
            .as_ref()
            .ok_or(CommandError::NoCampStands)?;
        if camp.coming.is_some() {
            return Err(CommandError::CampOnItsWay);
        }
        if self.camp_heads() == 0 {
            return Err(CommandError::NobodyInCamp);
        }
        if self.camp_is_near().is_some() {
            return Err(CommandError::CampIsNear);
        }
        if self.away() {
            return Err(CommandError::NobodyToSend);
        }
        let to = self.party_at;
        let way = self.camp_road_to(to).ok_or(CommandError::NoRoad {
            from: camp.stands.at,
            to,
        })?;
        let pace = if camp.drove {
            TravelMode::Caravan
        } else {
            TravelMode::OnFoot
        };
        let word = TravelMode::Horse.time_for(Terrain::Road, way).minutes();
        let word = GameMinutes::new(word + PACK_UP_HOURS * MINUTES_PER_HOUR);
        Ok((word, pace.time_for(Terrain::Road, way)))
    }

    /// See [`Command::SendForCamp`].
    pub(crate) fn send_for_camp(&mut self) -> Result<Vec<Event>, CommandError> {
        let (word, road) = self.camp_would_take()?;
        let to = self.party_at;
        let sets_out = self.absolute_minute() + u64::from(word.minutes());
        let coming = Coming {
            to,
            sets_out,
            arrives: sets_out + u64::from(road.minutes()),
            spot: self.party_spot(),
        };
        if let Some(camp) = &mut self.standing_camp {
            camp.coming = Some(coming);
        }
        Ok(vec![Event::CampSentFor {
            to,
            time: GameMinutes::new(word.minutes() + road.minutes()),
        }])
    }

    /// Moves a company that was sent for along. Every move of the clock ends
    /// here.
    pub(crate) fn camp_tick(&mut self, events: &mut Vec<Event>) {
        let now = self.absolute_minute();
        let Some(camp) = &mut self.standing_camp else {
            return;
        };
        let Some(coming) = camp.coming.filter(|coming| now >= coming.sets_out) else {
            return;
        };
        if camp.pitched {
            camp.pitched = false;
            camp.layout = None;
            let spot = camp.spot;
            camp.spot = coming.spot;
            for wagon in &mut self.wagons {
                if wagon.stands == Some(spot) && wagon.gone_at.is_none() {
                    wagon.stands = Some(coming.spot);
                }
            }
        }
        if now < coming.arrives {
            return;
        }
        camp.coming = None;
        camp.stands = Standpoint::in_place(coming.to);
        events.push(Event::CampArrived { at: coming.to });
        let here = !self.away() && self.party_at == coming.to;
        if here && !self.camped && !self.is_held() && self.ride.is_none() {
            self.meet_camp(events);
        }
    }

    /// The day turned, and those in the camp have had their night: what they
    /// ate and burned, and what came of it.
    pub(crate) fn camp_day(&mut self) {
        let people = self.camp_people();
        let Some(mut camp) = self.standing_camp.take() else {
            return;
        };
        let count = self.camp_heads();
        if count > 0 {
            let food = camp.take(ItemType::Food, count);
            let water = camp.take(ItemType::Water, count);
            let fires = fires_with(count, self.apart_at_the_fire(&people));
            let wood = camp.take(ItemType::Wood, fires);
            let had = |items: &[Item]| items.iter().map(|item| item.count).sum();
            let shelter = if tents_for(count) == 0 {
                Portion::default()
            } else {
                Portion::of(camp.tents().saturating_mul(PEOPLE_PER_TENT), count)
            };
            let night = Night {
                food: Portion::of(had(&food), count),
                water: Portion::of(had(&water), count),
                wood: Portion::of(had(&wood), fires),
                shelter,
            };
            self.use_up(&food, &people);
            self.use_up(&water, &people);
            // Whatever the party is doing, they have a camp.
            let rough = std::mem::take(&mut self.rough_halt);
            self.restore_on_road(&people, shelter);
            self.penalize_missing_supplies(&people, night);
            self.rough_halt = rough;
            if night.wood.is_full() {
                for id in &people {
                    if let Some(sheet) = self.people[id.index()].sheet.as_mut() {
                        let most = sheet.max_resilience();
                        let better = sheet.resilience.saturating_add(CAMP_FIRE_RESILIENCE);
                        sheet.resilience = better.min(most).max(sheet.resilience);
                    }
                }
            }
            self.feel_night(&people, night, false);
            self.bands_feel_night(true, night, false);
        }
        self.standing_camp = Some(camp);
        self.camp_partings(&people);
    }

    /// Those in the camp who have had enough: they tell whoever is in charge,
    /// who talks them round for a while, and then they are gone.
    fn camp_partings(&mut self, people: &[PersonId]) {
        let far = |off: OffRoad| crate::staying::is_far(off);
        let camp = self.standing_camp.as_ref();
        if camp.is_none_or(|camp| camp.stands.off_road.is_some_and(far)) {
            return;
        }
        let mut news = Vec::new();
        for &person in people {
            if let Some(cause) = self.goes_now(person) {
                self.walk_out(person, cause, &mut Vec::new());
                news.push(News {
                    person,
                    cause,
                    gone: true,
                });
                continue;
            }
            let warned = self.has_warned(person);
            let Some(cause) = self.why_leave(person).filter(|_| !warned) else {
                continue;
            };
            let on = self.date;
            self.set_warning(
                person,
                Warning {
                    cause,
                    on,
                    answer: Answer::Explain,
                    kept: false,
                },
            );
            news.push(News {
                person,
                cause: Some(cause),
                gone: false,
            });
        }
        let bands = self.band_partings(true);
        if let Some(camp) = &mut self.standing_camp {
            // Told of once for each band: what it came to.
            for new in bands {
                let old = camp.band_news.iter().position(|o| o.captain == new.captain);
                let before = old.map_or(0, |at| camp.band_news.remove(at).gone);
                camp.band_news.push(BandNews {
                    gone: before + new.gone,
                    ..new
                });
            }
            // Someone who has gone is told of once, not as warned first.
            let gone = |person| news.iter().any(|new| new.gone && new.person == person);
            camp.news.retain(|old| !gone(old.person));
            camp.news.extend(news);
        }
    }

    /// Payday came round with the purse away from the camp. The first one
    /// waits for the player; past that they count themselves unpaid.
    pub(crate) fn camp_payday(&mut self) {
        let people = self.camp_people();
        let Some(camp) = &mut self.standing_camp else {
            return;
        };
        if std::mem::replace(&mut camp.payday_passed, true) {
            for id in people {
                self.miss_wages(id);
            }
            self.camp_bands_miss_wages();
        }
    }

    /// A companion in the camp goes to the party, wherever it is.
    pub(crate) fn come_from_camp(&mut self, id: PersonId) {
        let (at, site) = (self.party_at, self.party_site);
        let person = &mut self.people[id.index()];
        if std::mem::take(&mut person.at_camp) {
            person.in_party = true;
            person.at = at;
            person.site = site;
        }
    }

    /// How long what the camp has lasts those in it.
    pub fn camp_stores(&self) -> Option<CampStores> {
        let camp = self.standing_camp.as_ref()?;
        let company = self.camp_people();
        let people = self.camp_heads();
        let fires = fires_with(people, self.apart_at_the_fire(&company));
        Some(CampStores {
            food_days: camp.holding(ItemType::Food) / people.max(1),
            water_days: camp.holding(ItemType::Water) / people.max(1),
            fire_nights: camp.holding(ItemType::Wood) / fires,
        })
    }

    /// The ground of the camp left standing, while it is pitched.
    pub fn camp_left_standing(&self) -> Option<&CampLayout> {
        let camp = self.standing_camp.as_ref().filter(|camp| camp.pitched)?;
        camp.layout.as_ref()
    }

    /// The next leg back to the camp, of at most `most`, along the roads.
    pub fn camp_leg(&self, most: GameMinutes) -> Result<CampLeg, CommandError> {
        let camp = self
            .standing_camp
            .as_ref()
            .ok_or(CommandError::NoCampStands)?;
        if self.camp_is_near().is_some() {
            return Ok(CampLeg::Join);
        }
        if self.ride.is_some() {
            return Err(CommandError::InCaravan);
        }
        // Sent for, it is met where it is bound.
        let stands = match camp.coming {
            Some(coming) => Standpoint::in_place(coming.to),
            None => camp.stands,
        };
        let order = |to: PlaceId, far: Distance| {
            let time = self.travel_mode.time_for(Terrain::Road, far).min(most);
            CampLeg::Order(Command::Travel { to, time })
        };
        // The ends of the camp's road, and how far it is on from each.
        let ends: Vec<(PlaceId, Distance)> = match stands.road() {
            None => vec![(stands.at, Distance::ZERO)],
            Some(road) => vec![(road.from, road.walked), (road.to, road.left())],
        };
        // From a place, the way there: how far, the first stop, and the whole
        // road to it unless the camp is on it.
        let from_place = |here: PlaceId| -> Option<(Distance, Option<(PlaceId, Distance)>)> {
            let ways = ends.iter().filter_map(|&(end, on)| {
                if end == here {
                    let far = stands.road().map(|road| {
                        let other = if road.from == here {
                            road.to
                        } else {
                            road.from
                        };
                        (other, on)
                    });
                    return Some((on, far));
                }
                let route = self.shortest_route(here, end)?;
                let first = *route.stops.iter().find(|&&stop| stop != here)?;
                let road = self.road_between(here, first)?;
                Some((route.length + on, Some((first, road.length))))
            });
            ways.min_by_key(|(far, _)| *far)
        };
        let nowhere = CommandError::NoRoad {
            from: self.party_at,
            to: stands.at,
        };
        if self.off_road.is_some() {
            let nearest = ends.iter().min_by_key(|(_, on)| *on).ok_or(nowhere)?;
            return Ok(CampLeg::Across(nearest.0));
        }
        if let Some(journey) = self.journey {
            if let Some(road) = stands.road() {
                let forward = match (road.from, road.to) {
                    ends if ends == (journey.from, journey.to) => Some(road.walked),
                    ends if ends == (journey.to, journey.from) => Some(road.left()),
                    _ => None,
                };
                if let Some(at) = forward {
                    return Ok(if at >= journey.walked {
                        order(journey.to, at - journey.walked)
                    } else {
                        order(journey.from, journey.walked - at)
                    });
                }
            }
            let on = from_place(journey.to).map(|(far, _)| (far + journey.left(), journey.to));
            let back =
                from_place(journey.from).map(|(far, _)| (far + journey.walked, journey.from));
            let (_, to) = on.into_iter().chain(back).min().ok_or(nowhere)?;
            let far = if to == journey.to {
                journey.left()
            } else {
                journey.walked
            };
            return Ok(order(to, far));
        }
        match from_place(self.party_at) {
            Some((_, Some((to, far)))) => Ok(order(to, far)),
            // It is here, or will be.
            Some((_, None)) => Err(CommandError::CampOnItsWay),
            None => Err(nowhere),
        }
    }

    /// Where the camp stands, in words.
    fn camp_place_text(&self, camp: &StandingCamp) -> String {
        match camp.stands.road() {
            Some(road) => format!(
                "on the road from {} to {}",
                self.place_name(road.from),
                self.place_name(road.to)
            ),
            None => format!("at {}", self.place_name(camp.stands.at)),
        }
    }

    fn names_text(&self, people: &[PersonId]) -> String {
        /// How many are told by name.
        const NAMED: usize = 6;
        let mut names: Vec<String> = people
            .iter()
            .take(NAMED)
            .map(|id| person_name(self, *id).to_string())
            .collect();
        match people.len().saturating_sub(NAMED) {
            0 => {}
            more => names.push(format!("{more} more")),
        }
        list_text(&names.iter().map(String::as_str).collect::<Vec<_>>())
    }

    /// What the screen shows of the camp: leaving it standing, while the party
    /// is in it, and how it does without them, while they are away. `None`
    /// with neither.
    pub fn camp_page(&self) -> Option<CaptivePage> {
        match &self.standing_camp {
            Some(camp) => Some(self.away_page(camp)),
            None => self.may_leave_camp().ok().map(|()| self.leaving_page()),
        }
    }

    fn leaving_page(&self) -> CaptivePage {
        let staying = self.would_stay();
        let mut going = self.going();
        going.retain(|id| Some(*id) != self.player_id());
        let mut lines = vec![
            "You can go on without packing up. The tents, the wagons and the spare animals \
             stay, and the camp waits for you."
                .to_string(),
            crate::company::going_line(self, &going),
        ];
        let minder = self.who_minds_camp();
        match minder {
            Some(minder) => {
                lines.push(format!("Staying: {}.", self.names_text(&staying)));
                lines.push(format!("{} is in charge.", person_name(self, minder)));
            }
            None if self.banded(false) > 0 => {}
            None => lines.push("Nobody would stay in it.".to_string()),
        }
        let banded = self.banded(false);
        let stay = staying.len() as u32 + banded;
        let go = self.mouths() - stay;
        if banded > 0 {
            lines.push(format!("The {banded} you have hired stay with it."));
        }
        let food = self.party_holding(ItemType::Food);
        let mut choices: Vec<CaptiveOption> = Split::ALL
            .into_iter()
            .take(if stay == 0 { 1 } else { 3 })
            .map(|split| {
                let kept = split.kept(food, stay, go);
                let days = |food: u32, people: u32| match food / people.max(1) {
                    1 => "1 day".to_string(),
                    days => format!("{days} days"),
                };
                let words = match split {
                    _ if stay == 0 => "Leave it standing",
                    Split::ByHeads => "Leave it, sharing the stores evenly",
                    Split::MoreForCamp => "Leave it with more of the stores",
                    Split::MoreForRoad => "Leave it with less of the stores",
                };
                let label = if stay == 0 {
                    words.to_string()
                } else {
                    format!(
                        "{words} (food for {} there, {} with you)",
                        days(kept, stay),
                        days(food - kept, go)
                    )
                };
                CaptiveOption {
                    label,
                    command: Command::LeaveCamp { split },
                    why_not: None,
                }
            })
            .collect();
        let others = staying.into_iter().filter(|id| Some(*id) != minder);
        choices.extend(others.map(|person| CaptiveOption {
            label: format!("Put {} in charge", person_name(self, person)),
            command: Command::PutInCharge { person },
            why_not: None,
        }));
        CaptivePage {
            title: "Leave the camp standing".to_string(),
            lines,
            choices,
        }
    }

    fn away_page(&self, camp: &StandingCamp) -> CaptivePage {
        let people = self.camp_people();
        let now = self.absolute_minute();
        let place = self.camp_place_text(camp);
        let mut lines = vec![match camp.coming {
            Some(coming) if now >= coming.sets_out => {
                format!(
                    "Your company is on its way to {}.",
                    self.place_name(coming.to)
                )
            }
            _ if camp.pitched => format!("Your camp stands {place}."),
            _ => format!("Your company waits for you {place}."),
        }];
        if let Some(coming) = camp.coming {
            let left = GameMinutes::new(coming.arrives.saturating_sub(now) as u32);
            lines.push(format!(
                "You have sent for it. It will be at {} in {left}.",
                self.place_name(coming.to)
            ));
        }
        match self.who_minds_camp() {
            Some(minder) => {
                let with = self.names_text(&people);
                let minder = person_name(self, minder);
                lines.push(format!("In it: {with}. {minder} is in charge."));
            }
            None if self.banded(true) > 0 => {}
            None => lines.push("Nobody is in it.".to_string()),
        }
        if self.banded(true) > 0 {
            lines.push(format!("{} hired people are in it.", self.banded(true)));
        }
        if let Some(stores) = self.camp_stores().filter(|_| self.camp_heads() > 0) {
            let counted = |count: u32, thing: &str| match count {
                1 => format!("1 {thing}"),
                _ => format!("{count} {thing}s"),
            };
            lines.push(format!(
                "You left them enough food for {} more, water for {} and wood for {}.",
                counted(stores.food_days, "day"),
                counted(stores.water_days, "day"),
                counted(stores.fire_nights, "night"),
            ));
        }
        let near = self.camp_is_near();
        let join = CaptiveOption {
            label: match near {
                Some(walk) if !walk.is_zero() => format!("Go back to it ({walk})"),
                _ => "Go back to it".to_string(),
            },
            command: Command::JoinCamp,
            why_not: if near.is_none() {
                Some(CommandError::CampNotNear.to_string())
            } else if self.camped {
                Some(CommandError::StillCamped.to_string())
            } else {
                None
            },
        };
        let (label, why_not) = match self.camp_would_take() {
            Ok((word, road)) => {
                let time = GameMinutes::new(word.minutes() + road.minutes());
                (format!("Send word for them to come here ({time})"), None)
            }
            Err(error) => (
                "Send word for them to come here".to_string(),
                Some(error.to_string()),
            ),
        };
        let send = CaptiveOption {
            label,
            command: Command::SendForCamp,
            why_not,
        };
        CaptivePage {
            title: "Your camp".to_string(),
            lines,
            choices: vec![join, send],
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
