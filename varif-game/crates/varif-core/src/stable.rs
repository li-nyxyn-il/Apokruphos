//! What the party travels with: its horses, its oxen and its wagons (Notion,
//! "Merchants and Trade (Design)", plan track Q6).
//!
//! A party rides while everyone in it has a living horse, and travels by
//! caravan while it has a wagon and two living oxen to draw it. Stables sell
//! all three, as merchants sell goods ([`crate::trade::StableGood`]). The
//! animals themselves are [`crate::mob::Animal`]s and go wherever the party
//! goes, except up or down a cliff ([`World::cliff_side`]). A wagon that is not being driven stands where it was left.

use crate::character::Item;
use crate::command::{CommandError, Event};
use crate::ids::{PersonId, PlaceId};
use crate::mob::{animal_name, mob, Animal, Condition, MobId, HORSE, OX};
use crate::provisions::{PEOPLE_ON_FOOT, PEOPLE_PER_WAGON};
use crate::town::CliffSide;
use crate::units::{Distance, TravelMode, HORSE_LOAD, PERSON_LOAD, WAGON_LOAD};
use crate::world::World;
use serde::{Deserialize, Serialize};

/// How many oxen draw a wagon.
pub const WAGON_OXEN: u32 = 2;
/// How long a wagon left on the road is still there.
pub const WAGON_STANDS_MINUTES: u64 = 10 * 24 * 60;
/// The weight the pulleys at a cliff take for each copper.
pub const PULLEY_LOAD: u32 = 100;
/// How near a wagon on the road the party must be to take it up again.
/// PLACEHOLDER.
const WAGON_REACH: Distance = Distance::from_leagues(1);

/// Where something was left: in a place, or some way along a road.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Spot {
    In(PlaceId),
    /// In a town a cliff cuts in two, on one side of it.
    Beside(PlaceId, CliffSide),
    /// `along` the road from `from`, the end with the lower id.
    Road {
        from: PlaceId,
        to: PlaceId,
        along: Distance,
    },
}

impl Spot {
    pub(crate) fn near(self, other: Spot) -> bool {
        match (self, other) {
            (
                Spot::Road { from, to, along },
                Spot::Road {
                    from: other_from,
                    to: other_to,
                    along: other_along,
                },
            ) => {
                let (near, far) = (along.min(other_along), along.max(other_along));
                (from, to) == (other_from, other_to) && far - near <= WAGON_REACH
            }
            _ => self == other,
        }
    }
}

/// A wagon the party owns.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wagon {
    /// Where it stands. `None` while the party drives it.
    pub stands: Option<Spot>,
    /// The minute it is gone, when it stands on a road.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gone_at: Option<u64>,
    /// What the party left in it. Whoever drives it has it in their packs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cargo: Vec<Item>,
}

/// What the party lacks to travel some way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// Riding needs a horse, or another animal that can be ridden, for
    /// everyone.
    Horses { have: u32, need: u32 },
    /// A caravan of one's own needs a wagon here and two oxen.
    Caravan { wagon: bool, oxen: u32 },
}

impl std::fmt::Display for Missing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let oxen = |oxen: u32| match oxen {
            1 => "one more ox".to_string(),
            _ => format!("{oxen} oxen"),
        };
        match *self {
            Missing::Horses { have, need } => write!(
                f,
                "riding takes a horse for each of you: the party has {have} and needs {need}"
            ),
            Missing::Caravan {
                wagon: true,
                oxen: 0,
            } => {
                write!(f, "the party has no wagon here")
            }
            Missing::Caravan {
                wagon: true,
                oxen: n,
            } => {
                write!(
                    f,
                    "the party has no wagon here, and needs {} to draw one",
                    oxen(n)
                )
            }
            Missing::Caravan { oxen: n, .. } => {
                write!(f, "the party needs {} to draw its wagon", oxen(n))
            }
        }
    }
}

impl World {
    /// The party's living animals of the species `kind`.
    pub fn party_animals<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Animal> {
        self.animals.iter().filter(move |animal| {
            animal.mob.as_str() == kind
                && !animal.condition.dead
                && self
                    .people
                    .get(animal.owner.index())
                    .is_some_and(|p| p.in_party)
        })
    }

    /// The party's living animals that can be ridden: horses, and what it has
    /// tamed ([`crate::taming`]).
    pub fn party_mounts(&self) -> impl Iterator<Item = &Animal> {
        self.animals.iter().filter(|animal| {
            let owner = self.people.get(animal.owner.index());
            animal.is_mount() && owner.is_some_and(|p| p.in_party)
        })
    }

    /// Which side of the cliff the party is on, in a town that has one.
    pub fn cliff_side(&self) -> Option<CliffSide> {
        let grid = self.place(self.party_at)?.grid.as_ref()?;
        grid.cliff_side(self.party_cell()?)
    }

    /// What the pulleys take for the party's goods up or down the cliff: a
    /// copper for every 100 weight or part of it, beyond what its people
    /// carry up the steps themselves.
    pub fn pulley_fee(&self) -> u32 {
        let carried = self.company().people.saturating_mul(PERSON_LOAD);
        let rides = self.party_load().saturating_sub(carried);
        rides.div_ceil(PULLEY_LOAD)
    }

    /// Pays for the party's way from `from` to `to` where that crosses the
    /// cliff of the town it is in. Refused with an animal or a wagon.
    pub(crate) fn cross_cliff(
        &mut self,
        from: (u32, u32),
        to: (u32, u32),
    ) -> Result<Vec<Event>, CommandError> {
        let side = |cell| {
            let grid = self.place(self.party_at)?.grid.as_ref()?;
            grid.cliff_side(cell)
        };
        if side(from) == side(to) {
            return Ok(Vec::new());
        }
        let animals = self.party_mounts().chain(self.party_animals(OX));
        if animals.count() > 0 || self.wagons.iter().any(|wagon| wagon.stands.is_none()) {
            return Err(CommandError::CliffStopsAnimals);
        }
        let copper = self.pulley_fee();
        if copper == 0 {
            return Ok(Vec::new());
        }
        if self.party_purse() < copper {
            return Err(CommandError::PulleyCosts { copper });
        }
        let (_, mut events) = self.party_pays(copper);
        events.insert(0, Event::PulleyPaid { copper });
        Ok(events)
    }

    /// Where the party is, as somewhere to leave a wagon.
    pub fn party_spot(&self) -> Spot {
        let journey = self.journey.or(self.off_road.map(|off| off.left));
        match journey {
            None => match self.cliff_side() {
                Some(side) => Spot::Beside(self.party_at, side),
                None => Spot::In(self.party_at),
            },
            Some(j) if j.from <= j.to => Spot::Road {
                from: j.from,
                to: j.to,
                along: j.walked,
            },
            Some(j) => Spot::Road {
                from: j.to,
                to: j.from,
                along: j.left(),
            },
        }
    }

    /// The wagons the party drives or could take up where it is.
    pub fn wagons_at_hand(&self) -> u32 {
        self.wagons
            .iter()
            .filter(|wagon| self.at_hand(wagon))
            .count() as u32
    }

    fn at_hand(&self, wagon: &Wagon) -> bool {
        let here = self.party_spot();
        wagon.stands.is_none_or(|spot| spot.near(here))
    }

    /// What the party lacks to travel in `mode`, or `None` when it can.
    pub fn missing_for(&self, mode: TravelMode) -> Option<Missing> {
        match mode {
            TravelMode::OnFoot => None,
            TravelMode::Horse => {
                let have = self.party_mounts().count() as u32;
                let need = self.company().people;
                (have < need).then_some(Missing::Horses { have, need })
            }
            TravelMode::Caravan => {
                let oxen = WAGON_OXEN.saturating_sub(self.party_animals(OX).count() as u32);
                let wagon = self.wagons_at_hand() == 0;
                (wagon || oxen > 0).then_some(Missing::Caravan { wagon, oxen })
            }
        }
    }

    /// The most the party can carry and still set off: 40 for each person,
    /// 80 for each horse, ridden or led, and 1,000 for each wagon it drives.
    /// Past [`PEOPLE_ON_FOOT`] of them, only as many can carry as the wagons
    /// they drive are enough for ([`crate::provisions::wagons_needed`]). In
    /// somebody else's caravan each fare has room for 100 in place of a
    /// wagon. PLACEHOLDER numbers.
    pub fn party_load_limit(&self) -> u32 {
        let mut people = self.company().people;
        if self.ride.is_none() {
            let with_wagons = self.wagons_driven().saturating_mul(PEOPLE_PER_WAGON);
            people = people.min(PEOPLE_ON_FOOT.saturating_add(with_wagons));
        }
        let horses = self.party_mounts().count() as u32;
        let wagon = match self.ride {
            Some(ride) => ride.fares.saturating_mul(crate::caravan::FARE_LOAD),
            None if self.travel_mode == TravelMode::Caravan => {
                WAGON_LOAD.saturating_mul(self.wagons_driven().max(1))
            }
            None => 0,
        };
        people
            .saturating_mul(PERSON_LOAD)
            .saturating_add(horses.saturating_mul(HORSE_LOAD))
            .saturating_add(wagon)
    }

    /// Leaves the wagon at `index` standing where the party is.
    fn leave_wagon(&mut self, index: usize) -> Event {
        let spot = self.party_spot();
        let gone_at = match spot {
            Spot::In(_) | Spot::Beside(..) => None,
            Spot::Road { .. } => Some(self.absolute_minute() + WAGON_STANDS_MINUTES),
        };
        self.wagons[index].stands = Some(spot);
        self.wagons[index].gone_at = gone_at;
        Event::WagonLeft {
            on_the_road: gone_at.is_some(),
        }
    }

    /// Drives as many of the wagons at hand as there are oxen for, and leaves
    /// the rest standing. One is always driven: the dev menu can have a
    /// party go by wagon without oxen.
    fn hitch_wagons(&mut self) -> Vec<Event> {
        let teams = self.wagon_teams().max(1) as usize;
        let mut driven = self.wagons_driven() as usize;
        for index in 0..self.wagons.len() {
            let wagon = &self.wagons[index];
            if driven < teams && wagon.stands.is_some() && self.at_hand(wagon) {
                self.wagons[index].stands = None;
                self.wagons[index].gone_at = None;
                driven += 1;
            }
        }
        self.unload_wagons(true);
        let mut events = Vec::new();
        for index in (0..self.wagons.len()).rev() {
            if driven > teams && self.wagons[index].stands.is_none() {
                events.push(self.leave_wagon(index));
                driven -= 1;
            }
        }
        events
    }

    /// The party travels in `mode` from now on, whatever it owns: it leaves
    /// its wagons standing, or takes them up.
    pub(crate) fn change_travel_mode(&mut self, mode: TravelMode) -> Vec<Event> {
        let mut events = Vec::new();
        self.travel_mode = mode;
        if mode == TravelMode::Caravan {
            events.extend(self.hitch_wagons());
        } else {
            for index in 0..self.wagons.len() {
                if self.wagons[index].stands.is_none() {
                    events.push(self.leave_wagon(index));
                }
            }
        }
        events.insert(0, Event::TravelModeChanged { mode });
        events
    }

    /// Sees to it that everyone has a horse where there are enough, and that
    /// the party goes on foot when it can no longer travel as it did. For
    /// whenever it has gained or lost an animal, a wagon or a member.
    pub(crate) fn settle_animals(&mut self) -> Vec<Event> {
        self.share_horses();
        if self.ride.is_some() {
            return Vec::new();
        }
        if self.missing_for(self.travel_mode).is_none() {
            return match self.travel_mode {
                TravelMode::Caravan => self.hitch_wagons(),
                TravelMode::OnFoot | TravelMode::Horse => Vec::new(),
            };
        }
        self.change_travel_mode(TravelMode::OnFoot)
    }

    /// Gives a spare horse of another member's to each member without one.
    fn share_horses(&mut self) {
        let rides = |world: &World, id: PersonId| -> Vec<usize> {
            let theirs = |animal: &Animal| animal.owner == id && animal.is_mount();
            let animals = world.animals.iter().enumerate();
            animals.filter(|(_, a)| theirs(a)).map(|(i, _)| i).collect()
        };
        let party = self.party_members();
        for id in &party {
            if !rides(self, *id).is_empty() {
                continue;
            }
            let spare = party
                .iter()
                .map(|other| rides(self, *other))
                .find(|horses| horses.len() > 1);
            if let Some(horse) = spare.and_then(|horses| horses.last().copied()) {
                self.animals[horse].owner = *id;
            }
        }
    }

    /// A fresh animal of the species `kind` for `owner`, and its name.
    pub(crate) fn give_animal(&mut self, kind: &MobId, owner: PersonId) -> Option<String> {
        let camp = self.standing_camp.iter().flat_map(|camp| &camp.animals);
        let known: Vec<Animal> = self.animals.iter().chain(camp).cloned().collect();
        let name = animal_name(&known);
        self.animals.push(Animal {
            name: name.clone(),
            mob: kind.clone(),
            owner,
            condition: Condition::fresh(mob(kind)?),
        });
        Some(name)
    }

    /// The animals of someone who leaves the party, or dies in it, stay with
    /// the player, or with the camp for someone who was in it.
    pub(crate) fn keep_animals_of(&mut self, id: PersonId, in_camp: bool) {
        let Some(player) = self.player_id() else {
            return;
        };
        let all = std::mem::take(&mut self.animals);
        let (mut theirs, rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|a| a.owner == id);
        self.animals = rest;
        for animal in &mut theirs {
            animal.owner = player;
        }
        if let Some(camp) = self.standing_camp.as_mut().filter(|_| in_camp) {
            camp.animals.extend(theirs);
        } else {
            self.animals.extend(theirs);
        }
    }

    /// Leaves `items` in a wagon that stands where the party is. Returns
    /// false, and they are lost, when there is none.
    pub(crate) fn put_in_wagon(&mut self, items: Vec<Item>) -> bool {
        let here = self.party_spot();
        let stands_here = |wagon: &&mut Wagon| wagon.stands.is_some_and(|spot| spot.near(here));
        match self.wagons.iter_mut().find(stands_here) {
            Some(wagon) => {
                wagon.cargo.extend(items);
                true
            }
            None => false,
        }
    }

    /// Everything in the wagons at hand, or only in those being `driven`,
    /// goes back in the player's pack.
    pub(crate) fn unload_wagons(&mut self, driven: bool) {
        let mut cargo = Vec::new();
        for index in 0..self.wagons.len() {
            let wagon = &self.wagons[index];
            if wagon.stands.is_none() || !driven && self.at_hand(wagon) {
                cargo.append(&mut self.wagons[index].cargo);
            }
        }
        let player = self.people.iter_mut().find(|person| person.is_player());
        if let Some(sheet) = player.and_then(|player| player.sheet.as_mut()) {
            for item in cargo {
                sheet.carry(item);
            }
        }
    }

    /// Takes away the wagons that have stood on a road too long.
    pub(crate) fn lose_wagons(&mut self) -> Vec<Event> {
        let now = self.absolute_minute();
        let before = self.wagons.len();
        self.wagons.retain(|w| w.gone_at.is_none_or(|at| at > now));
        vec![Event::WagonLost; before - self.wagons.len()]
    }

    /// Gives the party of a save from before travel took animals what it was
    /// travelling with, once: a horse to each member who never had one, or a
    /// wagon and its oxen.
    pub(crate) fn give_old_party_its_means(&mut self) {
        if std::mem::replace(&mut self.means_owned, true) {
            return;
        }
        let Some(player) = self.player_id() else {
            return;
        };
        let mode = self.ride.map_or(self.travel_mode, |ride| ride.before);
        match mode {
            TravelMode::OnFoot => {}
            TravelMode::Horse => {
                for id in self.party_members() {
                    if !self.animals.iter().any(|animal| animal.owner == id) {
                        self.give_animal(&MobId::new(HORSE), id);
                    }
                }
            }
            TravelMode::Caravan => {
                for _ in self.party_animals(OX).count()..WAGON_OXEN as usize {
                    self.give_animal(&MobId::new(OX), player);
                }
                self.wagons.push(Wagon::default());
            }
        }
        self.settle_animals();
    }
}
