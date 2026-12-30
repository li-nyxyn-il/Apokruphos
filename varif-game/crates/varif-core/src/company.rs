//! The company, and the few of it who go with the player (Companions and the
//! Camp, step T3).
//!
//! - **The company** is everyone who follows the player
//!   ([`crate::world::Person::in_party`]), without limit. Its packs, its
//!   beasts, its captives and its nights are shared.
//! - **Those who go** are the player and up to [`GO_WITH`] of it
//!   ([`World::going`]). They are who fights, does deeds, sees what is done
//!   and is taken when a fight is lost.
//! - **Those who fight** are those of them who fight at all
//!   ([`World::fighting`]).
//!
//! The company is all together on the road, in camp, at a gate and, while it
//! is small, at an inn ([`World::company_together`]). Anywhere else in a
//! town only those who go are with the player, and the rest wait outside.
//!
//! A rule that only needs to know how many asks [`World::company`], since a
//! band ([`crate::bands`]) stands for any number of people.

use crate::captivity::{CaptiveOption, CaptivePage};
use crate::command::{Command, CommandError, Event};
use crate::ids::PersonId;
use crate::text::person_name;
use crate::world::{SiteKind, World};

/// How many of the company can go with the player (Casimir, 23 Dec 2026).
pub const GO_WITH: usize = 5;
/// The largest company an inn has beds for, the player among them. In a
/// larger one those who don't go sleep outside the town. PLACEHOLDER.
pub const INN_BEDS: u32 = 8;

/// How many there are, the player among them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Company {
    /// Everyone who eats and sleeps, those in bands too ([`crate::bands`]).
    pub people: u32,
    /// Those who go with the player.
    pub going: u32,
    /// Those of them who fight.
    pub fighting: u32,
}

impl World {
    /// The company in numbers.
    pub fn company(&self) -> Company {
        Company {
            people: (self.party_members().len() as u32).saturating_add(self.banded(false)),
            going: self.going().len() as u32,
            fighting: self.fighting().len() as u32,
        }
    }

    /// The player, and those of the company who go with them: the first
    /// [`GO_WITH`] who were not told to stay. A save from before anyone was
    /// told anything has everyone go, as far as there is room.
    /// Whoever is out on an errand is not with them
    /// ([`crate::errands`]), but keeps their place.
    pub fn going(&self) -> Vec<PersonId> {
        let mut going = self.chosen_to_go();
        going.retain(|id| !self.is_out(*id));
        going
    }

    /// [`World::going`], with those who are out on an errand.
    pub(crate) fn chosen_to_go(&self) -> Vec<PersonId> {
        let player = self.player_id();
        let mut going = self.party_members();
        going.retain(|id| Some(*id) == player || !self.people[id.index()].stays_back);
        going.truncate(GO_WITH + usize::from(player.is_some()));
        going
    }

    /// Who takes the field: those who go, but for non-combatants. The player
    /// always does.
    pub fn fighting(&self) -> Vec<PersonId> {
        let player = self.player_id();
        let mut going = self.going();
        going.retain(|id| Some(*id) == player || !self.people[id.index()].noncombatant);
        going
    }

    /// Whether the whole company is where the player is.
    pub fn company_together(&self) -> bool {
        if self.away() || self.camped || self.is_held() {
            return true;
        }
        let Some(place) = self.place(self.party_at) else {
            return true;
        };
        let kind = self
            .party_site
            .and_then(|site| Some(place.site(site)?.kind));
        match kind {
            Some(SiteKind::Gate) => true,
            Some(SiteKind::Inn | SiteKind::Residence) => self.company().people <= INN_BEDS,
            Some(_) => false,
            None => place.sites.is_empty(),
        }
    }

    /// Those of the company who are where the player is, the player first.
    pub fn company_here(&self) -> Vec<PersonId> {
        let mut here = if self.company_together() {
            self.party_members()
        } else {
            self.chosen_to_go()
        };
        here.retain(|id| !self.is_out(*id));
        here
    }

    /// Those of the company who have a bed when the player sleeps in one.
    pub(crate) fn company_indoors(&self) -> Vec<PersonId> {
        if self.company().people <= INN_BEDS {
            self.party_members()
        } else {
            self.going()
        }
    }

    /// Whether anyone who joins now would go with the player.
    pub(crate) fn room_to_go(&self) -> bool {
        self.chosen_to_go().len() < GO_WITH + usize::from(self.player_id().is_some())
    }

    /// See [`Command::GoWith`].
    pub(crate) fn choose_who_goes(
        &mut self,
        people: &[PersonId],
    ) -> Result<Vec<Event>, CommandError> {
        if !self.company_together() {
            return Err(CommandError::CompanyApart);
        }
        let player = self.player_id();
        let company = self.party_members();
        for &id in people {
            if !company.contains(&id) || Some(id) == player {
                return Err(CommandError::NotInParty(id));
            }
        }
        let goes = |id: &PersonId| people.contains(id);
        if company.iter().filter(|id| goes(id)).count() > GO_WITH {
            return Err(CommandError::TooManyToGo);
        }
        for id in &company {
            self.people[id.index()].stays_back = Some(*id) != player && !goes(id);
        }
        let mut going = self.going();
        going.retain(|id| Some(*id) != player);
        Ok(vec![Event::GoingChosen { going }])
    }

    /// What the screen shows of the company, with a choice for each of it.
    /// `None` when nobody follows. PLACEHOLDER words.
    pub fn company_page(&self) -> Option<CaptivePage> {
        let player = self.player_id();
        let others = |mut people: Vec<PersonId>| {
            people.retain(|id| Some(*id) != player);
            people
        };
        let going = others(self.chosen_to_go());
        let company = others(self.party_members());
        if company.is_empty() {
            return None;
        }
        let mut lines = vec![match company.len() {
            1 => "One person follows you.".to_string(),
            many => format!("{many} people follow you."),
        }];
        lines.push(format!(
            "Up to {GO_WITH} go with you wherever you go, and only they fight beside you. \
             The rest stay with the company."
        ));
        lines.push(going_line(self, &going));
        let together = self.company_together();
        if !together && going.len() < company.len() {
            lines.push("The rest are waiting outside the town.".to_string());
        }
        if self.standing_camp.is_some() {
            let more = self.camp_heads();
            lines.push(format!("{more} more are with your camp."));
        }
        lines.extend(self.errand_lines());
        lines.extend(self.staying_lines());
        lines.extend(self.band_lines());
        lines.extend(self.stores().lines());
        let mut choices: Vec<CaptiveOption> = (company.iter())
            .map(|id| {
                let name = person_name(self, *id);
                let goes = going.contains(id);
                let mut people = going.clone();
                if goes {
                    people.retain(|other| other != id);
                } else {
                    people.push(*id);
                }
                let label = if goes {
                    format!("Leave {name} with the company")
                } else {
                    format!("Take {name} with you")
                };
                let note = if self.people[id.index()].noncombatant {
                    " (does not fight)"
                } else {
                    ""
                };
                let why_not = if !together {
                    Some(CommandError::CompanyApart.to_string())
                } else if people.len() > GO_WITH {
                    Some(CommandError::TooManyToGo.to_string())
                } else {
                    None
                };
                CaptiveOption {
                    label: format!("{label}{note}"),
                    command: Command::GoWith { people },
                    why_not,
                }
            })
            .collect();
        choices.extend(self.errand_options(&going, &company));
        choices.extend(self.band_choices());
        Some(CaptivePage {
            title: "Your company".to_string(),
            lines,
            choices,
        })
    }
}

/// How the choice of who goes is told. PLACEHOLDER words.
pub(crate) fn going_line(world: &World, going: &[PersonId]) -> String {
    let names: Vec<&str> = going.iter().map(|id| person_name(world, *id)).collect();
    match names.as_slice() {
        [] => "Nobody goes with you.".to_string(),
        [one] => format!("{one} goes with you."),
        [first @ .., last] => format!("{} and {last} go with you.", first.join(", ")),
    }
}
