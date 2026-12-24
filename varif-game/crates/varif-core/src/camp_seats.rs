//! Who sits where in a camp, and how far a camped party may wander (Notion,
//! "Companions and the Camp (Design)", plan track T2).
//!
//! The seats follow from the camp and from what each person thinks of the
//! player, so they are worked out when asked for and never saved.
//!
//! Every number here is a PLACEHOLDER.

use crate::camp_ground::{CampLayout, CampNeeds};
use crate::ids::PersonId;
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
    /// sit at the last. Empty with no camp, or one with no fires.
    pub fn camp_seats(&self) -> Vec<CampSeat> {
        let mut seats = self.all_seats();
        seats.retain(|seat| !self.has_fallen(seat.person));
        seats
    }

    /// The places by the fire that would be those of the lately dead, which
    /// nobody takes for some nights ([`crate::mourning`]). A full fire has
    /// none to spare.
    pub fn empty_seats(&self) -> Vec<CampSeat> {
        let mut seats = self.all_seats();
        seats.retain(|seat| self.has_fallen(seat.person));
        seats
    }

    fn has_fallen(&self, id: PersonId) -> bool {
        self.person(id).is_some_and(|person| person.dead)
    }

    fn all_seats(&self) -> Vec<CampSeat> {
        let Some(camp) = self.camp.as_ref().filter(|_| self.camped) else {
            return Vec::new();
        };
        let mut party = self.party_ids();
        let fallen = self.seats_left_empty();
        let living = party.len() + self.captives().len();
        party.extend(&fallen);
        if let Some((_, others)) = party.split_first_mut() {
            others.sort_by_key(|&id| (std::cmp::Reverse(self.regard_of(id)), id));
        }
        let company: Vec<PersonId> = party.into_iter().chain(self.captives()).collect();
        let needs = CampNeeds {
            people: living as u32,
            tents: 0,
            wagons: 0,
            beasts: 0,
        };
        let mut company = company.into_iter().peekable();
        let mut seated = Vec::new();
        for (i, fire) in camp.fires.iter().enumerate() {
            let mut free = fire.seats.clone();
            let mut host = None;
            let mut to_sit = needs.seats(i as u32) as usize;
            while let Some(person) = company.next_if(|person| to_sit > 0 || fallen.contains(person))
            {
                if fallen.contains(&person) {
                    if free.len() <= to_sit {
                        continue;
                    }
                } else {
                    to_sit -= 1;
                }
                let beside = |cell: &WorldCell| (square_apart(*cell, host.unwrap_or(*cell)), *cell);
                let apart = host.is_some() && self.regard_of(person) < SITS_APART;
                let seat = if apart {
                    free.iter().copied().max_by_key(beside)
                } else {
                    free.iter().copied().min_by_key(beside)
                };
                let Some(at) = seat else { break };
                free.retain(|&cell| cell != at);
                host.get_or_insert(at);
                seated.push(CampSeat {
                    person,
                    at,
                    fire: fire.at,
                });
            }
        }
        seated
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
