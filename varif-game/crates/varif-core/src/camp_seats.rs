//! Who sits where in a camp, and how far a camped party may wander (Notion,
//! "Companions and the Camp (Design)", plan track T2).
//!
//! The seats follow from the camp and from what each person thinks of the
//! player, so they are worked out when asked for and never saved.
//!
//! Every number here is a PLACEHOLDER.

use crate::camp_ground::{fires_with, CampLayout, CampNeeds};
use crate::ids::PersonId;
use crate::quest::{Outcome, QuestKind};
use crate::space::WorldCell;
use crate::world::World;

/// How far beyond the last thing pitched the party may walk while it is
/// camped, in cells.
pub const CAMP_GROUNDS: i32 = 8;

/// Someone who thinks less of the player than this sits across the fire.
pub const SITS_APART: u32 = 40;

/// Someone's place by a fire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CampSeat {
    pub person: PersonId,
    pub at: WorldCell,
    /// The fire they face.
    pub fire: WorldCell,
}

fn square_apart(a: WorldCell, b: WorldCell) -> i32 {
    (a.x - b.x).pow(2) + (a.y - b.y).pow(2)
}

impl CampLayout {
    /// Whether `cell` is in the camp or close by it.
    pub fn in_its_grounds(&self, cell: WorldCell) -> bool {
        self.solid()
            .chain(self.bedrolls.iter().copied())
            .any(|at| square_apart(at, cell) <= CAMP_GROUNDS.pow(2))
    }
}

impl World {
    /// Where everyone sits in the camp the party has pitched, the player
    /// first. The company is shared out among the fires: those who think best
    /// of the player are at the player's own fire, and nearest them. Captives
    /// sit at the last. Two who won't share a fire don't, where there are two
    /// to sit at. The seats of those out on an errand wait for them
    /// ([`crate::errands`]) and are left out. Empty with no camp, or one with no fires.
    pub fn camp_seats(&self) -> Vec<CampSeat> {
        let mut seats = self.all_seats().0;
        seats.retain(|seat| !self.has_fallen(seat.person) && !self.is_out(seat.person));
        seats
    }

    /// The places by the fire that would be those of the lately dead, which
    /// nobody takes for some nights ([`crate::mourning`]). A full fire has
    /// none to spare.
    pub fn empty_seats(&self) -> Vec<CampSeat> {
        let mut seats = self.all_seats().0;
        seats.retain(|seat| self.has_fallen(seat.person));
        seats
    }

    /// Where those in bands sit, who are nobody in particular: the cell of
    /// each, and of the fire they face.
    pub fn band_seats(&self) -> Vec<(WorldCell, WorldCell)> {
        self.all_seats().1
    }

    fn has_fallen(&self, id: PersonId) -> bool {
        self.person(id).is_some_and(|person| person.dead)
    }

    /// The seats of everyone with a name, and of those without.
    fn all_seats(&self) -> (Vec<CampSeat>, Vec<(WorldCell, WorldCell)>) {
        let Some(camp) = self.camp.as_ref().filter(|_| self.camped) else {
            return Default::default();
        };
        let mut party = self.party_ids();
        let fallen = self.seats_left_empty();
        let banded = self.banded(false);
        let living = (party.len() + self.captives().len()) as u32 + banded;
        party.extend(&fallen);
        if let Some((_, others)) = party.split_first_mut() {
            others.sort_by_key(|&id| (std::cmp::Reverse(self.regard_of(id)), id));
        }
        let apart = self.apart_at_the_fire(&party);
        // The bands sit between those with a name and the captives.
        let named = party.into_iter().map(Some);
        let unnamed = std::iter::repeat_n(None, banded as usize);
        let captives = self.captives().into_iter().map(Some);
        let mut company: Vec<Option<PersonId>> = named.chain(unnamed).chain(captives).collect();
        let is_fallen = |person: &Option<PersonId>| person.is_some_and(|id| fallen.contains(&id));
        let needs = CampNeeds {
            people: living,
            tents: 0,
            wagons: 0,
            beasts: 0,
            apart: camp.fires.len() > 1 && apart,
        };
        for (one, other) in self.quarrels() {
            part(&mut company, &needs, &fallen, one, other);
        }
        let mut company = company.into_iter().peekable();
        let mut seated = Vec::new();
        let mut unnamed = Vec::new();
        for (i, fire) in camp.fires.iter().enumerate() {
            let mut free = fire.seats.clone();
            let mut host = None;
            let mut to_sit = needs.seats(i as u32) as usize;
            while let Some(person) = company.next_if(|person| to_sit > 0 || is_fallen(person)) {
                if is_fallen(&person) {
                    if free.len() <= to_sit {
                        continue;
                    }
                } else {
                    to_sit -= 1;
                }
                let beside = |cell: &WorldCell| (square_apart(*cell, host.unwrap_or(*cell)), *cell);
                let regard = person.map_or(SITS_APART, |id| self.regard_of(id));
                let apart = host.is_some() && regard < SITS_APART;
                let seat = if apart {
                    free.iter().copied().max_by_key(beside)
                } else {
                    free.iter().copied().min_by_key(beside)
                };
                let Some(at) = seat else { break };
                free.retain(|&cell| cell != at);
                host.get_or_insert(at);
                match person {
                    Some(person) => seated.push(CampSeat {
                        person,
                        at,
                        fire: fire.at,
                    }),
                    None => unnamed.push((at, fire.at)),
                }
            }
        }
        (seated, unnamed)
    }

    /// The pairs who never sit at one fire: those a [`QuestKind::Between`] is
    /// about, until it ends well.
    fn quarrels(&self) -> Vec<(PersonId, PersonId)> {
        let unsettled = self.quests.iter().filter(|quest| {
            let state = self.quest_state(&quest.key);
            state.and_then(|state| state.outcome.as_ref()) != Some(&Outcome::Succeeded)
        });
        let pairs = unsettled.filter_map(|quest| match &quest.kind {
            QuestKind::Between(one, other) => {
                Some((self.person_by_key(one)?, self.person_by_key(other)?))
            }
            _ => None,
        });
        pairs.collect()
    }

    /// Whether two of `people` won't share a fire.
    pub(crate) fn apart_at_the_fire(&self, people: &[PersonId]) -> bool {
        let there = |id: &PersonId| people.contains(id) && !self.has_fallen(*id);
        self.quarrels()
            .iter()
            .any(|(one, other)| there(one) && there(other))
    }

    /// How many fires the company lights for a night, captives and all.
    pub fn fires_lit(&self) -> u32 {
        self.fires_lit_by(self.mouths())
    }

    /// How many fires `people` of the company light, with everyone who has a
    /// name among them.
    pub(crate) fn fires_lit_by(&self, people: u32) -> u32 {
        fires_with(people, self.apart_at_the_fire(&self.party_members()))
    }

    /// What `id` thinks of the player, 0 to 100: 0 without a sheet.
    fn regard_of(&self, id: PersonId) -> u32 {
        let sheet = self.person(id).and_then(|person| person.sheet.as_ref());
        sheet
            .and_then(|sheet| sheet.role.attitude())
            .unwrap_or_default()
    }

    /// The player's own seat.
    pub(crate) fn camp_seat(&self) -> Option<WorldCell> {
        let player = self.player_id()?;
        let seats = self.camp_seats();
        seats.iter().find(|s| s.person == player).map(|s| s.at)
    }
}

/// Where `one` and `other` would sit at the same fire, has whichever thinks
/// less of the player change places with somebody at the next fire, or at the
/// one before when theirs is the last.
fn part(
    company: &mut [Option<PersonId>],
    needs: &CampNeeds,
    fallen: &[PersonId],
    one: PersonId,
    other: PersonId,
) {
    // Those who take a seat, and the last place in the order at each fire.
    let sit: Vec<usize> = (0..company.len())
        .filter(|&i| !company[i].is_some_and(|id| fallen.contains(&id)))
        .collect();
    let ends: Vec<usize> = (0..needs.fires())
        .scan(0, |end, i| {
            *end += needs.seats(i) as usize;
            Some(*end)
        })
        .collect();
    let place = |id| sit.iter().position(|&i| company[i] == Some(id));
    let (Some(one), Some(other)) = (place(one), place(other)) else {
        return;
    };
    let fire_of = |place: usize| ends.iter().position(|&end| place < end);
    let (Some(fire), true) = (fire_of(one), fire_of(one) == fire_of(other)) else {
        return;
    };
    let goes = one.max(other);
    let to = if fire + 1 < ends.len() {
        ends[fire]
    } else if fire > 0 {
        ends[fire - 1] - 1
    } else {
        return;
    };
    company.swap(sit[goes], sit[to]);
}
