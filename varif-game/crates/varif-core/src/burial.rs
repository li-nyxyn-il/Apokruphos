//! The dead (Death and Capture design; approved by Casimir, 22 Dec 2026):
//! the body someone leaves where they fell, what the player does with it, and
//! the grave that stays on the road.
//!
//! What a body wants depends on whom they worshipped ([`custom`]). Laid to
//! rest by their own custom, the companions who saw it think better of the
//! player; by another, nobody does, and their own people mind. A body can
//! also be carried to a town, searched, or left.
//!
//! What they carried stays on their sheet. A body nobody tends is gone after
//! [`BODY_DAYS`], but never with anything a story needs.
//!
//! The dead are people, so none of this is an item: no pack, purse or
//! merchant ever holds one. PLACEHOLDER: every word, and the numbers marked.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::captivity::{CaptiveOption, CaptivePage, DAWN_HOUR};
use crate::command::{AdvanceKind, Command, CommandError, Event, LOST_COMPANION};
use crate::crime::CrimeStatus;
use crate::faction::{FactionId, FactionKind};
use crate::favor::Beyond;
use crate::ids::{PersonId, PlaceId};
use crate::mythos::{Tone, MAX_TALE_SIZE};
use crate::stable::Spot;
use crate::sun::sunrise;
use crate::text::person_name;
use crate::units::Distance;
use crate::world::{PlaceKind, World};
use crate::{Date, TravelMode, HORSE, MINUTES_PER_DAY, MINUTES_PER_HOUR};

/// How long a grave or a pyre whose ashes are not kept takes, in hours.
pub const GRAVE_HOURS: u32 = 2;
/// How long a pyre, a tomb of stones or an urn takes, in hours.
pub const PYRE_HOURS: u32 = 4;
/// What companions think better of the player by for a burial they saw.
pub const BURIAL_REGARD: u32 = 3;
/// The same, with a Kraiark there at dawn.
pub const DAWN_REGARD: u32 = 5;
/// What companions think worse of the player by when one of them is left.
pub const LEFT_REGARD: u32 = 10;
/// How much less hostile the people of someone brought home are.
pub const HOME_GOODWILL: u32 = 5;
/// How much more hostile they are when they hear of the wrong custom.
/// PLACEHOLDER.
pub const WRONG_CUSTOM: u32 = 2;
/// Days until a body nobody tends is gone.
pub const BODY_DAYS: u64 = 30;
/// What a body weighs, which is what a horse carries. PLACEHOLDER.
pub const BODY_LOAD: u32 = 80;
/// What an urn weighs. PLACEHOLDER.
pub const URN_LOAD: u32 = 5;
/// The grave act of taking from someone the player did not kill.
pub const ROB_THE_DEAD: &str = "rob-the-dead";

/// A way of laying someone to rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Rest {
    Grave,
    /// Burned.
    Pyre,
    /// Under stones, where there is rock.
    Tomb,
    /// Burned, and the ashes kept to be carried.
    Urn,
}

impl Rest {
    pub const ALL: [Rest; 4] = [Rest::Grave, Rest::Pyre, Rest::Tomb, Rest::Urn];

    pub fn hours(self) -> u32 {
        match self {
            Rest::Grave => GRAVE_HOURS,
            Rest::Pyre | Rest::Tomb | Rest::Urn => PYRE_HOURS,
        }
    }

    /// What it leaves on the road, in words.
    pub fn mark(self) -> &'static str {
        match self {
            Rest::Grave => "grave",
            Rest::Pyre | Rest::Urn => "pyre",
            Rest::Tomb => "tomb",
        }
    }
}

/// How those who worship `beyond` lay their dead to rest (Decided, Casimir,
/// 22 Dec 2026). Someone who worships nobody known is buried.
pub fn custom(beyond: Option<Beyond>) -> &'static [Rest] {
    match beyond {
        Some(Beyond::Phionyx | Beyond::Ilys) => &[Rest::Pyre],
        Some(Beyond::Drake) => &[Rest::Grave, Rest::Tomb],
        Some(Beyond::Khaska) => &[Rest::Urn],
        _ => &[Rest::Grave],
    }
}

/// What the player does with one of the dead ([`Command::TendDead`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tend {
    /// Lay them to rest here. `at_dawn` waits for the next dawn, and a
    /// Kraiark who is there speaks over them.
    LayToRest { how: Rest, at_dawn: bool },
    /// Take the body along, in the wagon or over a spare horse.
    Carry,
    /// Put a carried body down again.
    SetDown,
    /// Take what they carried.
    Search,
    /// Give the body, or the urn, to their own people.
    BringHome,
}

/// Someone dead whom nobody has laid to rest, or an urn the party carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Body {
    pub person: PersonId,
    /// Where it lies. `None` while the party carries it.
    pub at: Option<Spot>,
    /// The minute they died, as [`World::absolute_minute`] counts them.
    pub since: u64,
    /// They travelled with the party.
    #[serde(default)]
    pub companion: bool,
    /// The player killed them, so what they carried is the player's to take.
    #[serde(default)]
    pub slain: bool,
    /// Only the ashes, in an urn.
    #[serde(default)]
    pub urn: bool,
    /// The party has gone on without it.
    #[serde(default)]
    pub left: bool,
    /// The player has been warned that searching it is a grave act.
    #[serde(default)]
    pub warned: bool,
}

/// What stays where someone was laid to rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub person: PersonId,
    pub how: Rest,
    pub at: Spot,
    pub on: Date,
}

/// Something that happened to one of the dead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeadDeed {
    /// `right` when it was their own custom, `kraiark` whoever spoke.
    LaidToRest {
        how: Rest,
        right: bool,
        kraiark: Option<PersonId>,
    },
    TakenUp,
    SetDown,
    /// What they carried is the player's now.
    Searched,
    BroughtHome,
    /// The party went on and left a companion where they lay.
    LeftBehind,
    /// The party passes the mark left for them.
    Passed {
        how: Rest,
    },
}

impl World {
    /// Whether `id` is near enough that the party is left with the body.
    pub(crate) fn dies_near(&self, id: PersonId) -> bool {
        let Some(person) = self.person(id) else {
            return false;
        };
        let fights = |active: &crate::combat::ActiveFight| active.people.values().any(|p| *p == id);
        !person.is_player()
            && (person.in_party
                || person.captive.is_some()
                || self.fight.as_ref().is_some_and(fights)
                || self.nearby_npcs().contains(&id))
    }

    /// Leaves the body of `id` where the party is.
    pub(crate) fn leave_body(&mut self, id: PersonId, companion: bool, slain: bool) {
        self.bodies.retain(|body| body.person != id);
        self.bodies.push(Body {
            person: id,
            at: Some(self.party_spot()),
            since: self.absolute_minute(),
            companion,
            slain,
            urn: false,
            left: false,
            warned: false,
        });
    }

    /// The bodies where the party is, and those it carries.
    pub fn dead_here(&self) -> Vec<Body> {
        if self.bodies.is_empty() {
            return Vec::new();
        }
        let here = self.party_spot();
        let near = |body: &&Body| body.at.is_none_or(|at| at.near(here));
        self.bodies.iter().filter(near).copied().collect()
    }

    /// What the bodies and urns the party carries weigh.
    pub(crate) fn dead_load(&self) -> u32 {
        let carried = self.bodies.iter().filter(|body| body.at.is_none());
        carried
            .map(|body| if body.urn { URN_LOAD } else { BODY_LOAD })
            .sum()
    }

    /// How many bodies the party has a wagon or a spare horse for.
    fn bodies_carriable(&self) -> usize {
        if self.ride.is_some() {
            return 0;
        }
        if self.travel_mode == TravelMode::Caravan {
            return usize::MAX;
        }
        let horses = self.party_animals(HORSE).count();
        let ridden = match self.travel_mode {
            TravelMode::Horse => self.company().people as usize,
            _ => 0,
        };
        horses.saturating_sub(ridden)
    }

    fn bodies_carried(&self) -> usize {
        let carried = |body: &&Body| body.at.is_none() && !body.urn;
        self.bodies.iter().filter(carried).count()
    }

    /// A Kraiark with the party, or standing by.
    fn kraiark_here(&self) -> Option<PersonId> {
        let party = self.company_here().into_iter();
        let mut near = party.chain(self.nearby_npcs());
        near.find(|id| self.is_kraiark(*id))
    }

    /// Whose they were: their Lines, or else the first faction of theirs.
    /// The county is no kin, and robbers mourn nobody.
    fn kin_of(&self, id: PersonId) -> Vec<FactionId> {
        let own: Vec<FactionId> = self
            .recording_factions(Some(id), None)
            .into_iter()
            .map(|(faction, ..)| faction)
            .filter(|f| *f != FactionId::PLAYER && *f != FactionId::BANDIT)
            .collect();
        let is_line = |f: &&FactionId| {
            let faction = self.faction(f);
            faction.is_some_and(|f| f.kind == FactionKind::Line)
        };
        let lines: Vec<FactionId> = own.iter().filter(is_line).cloned().collect();
        if lines.is_empty() {
            own.into_iter().take(1).collect()
        } else {
            lines
        }
    }

    /// Whether the party is in a town, off the road and out of camp.
    fn in_a_town(&self) -> bool {
        self.journey.is_none()
            && self.off_road.is_none()
            && self
                .place(self.party_at)
                .is_some_and(|place| place.kind != PlaceKind::Landmark)
    }

    /// Whether `body` can be given up here: a body in any town, and an urn
    /// where one of their own people is, or at a krypt of Khaska.
    fn can_bring_home(&self, body: &Body) -> bool {
        if !self.in_a_town() {
            return false;
        }
        if !body.urn {
            return body.at.is_none();
        }
        if self.krypt_here() == Some(Beyond::Khaska) {
            return true;
        }
        let kin = self.kin_of(body.person);
        self.people.iter().any(|person| {
            let theirs = person.sheet.as_ref().is_some_and(|sheet| {
                kin.contains(&sheet.primary) || sheet.secondary.iter().any(|f| kin.contains(f))
            });
            theirs
                && !person.dead
                && !person.in_party
                && person.captive.is_none()
                && self
                    .current_site_of(person)
                    .is_some_and(|(place, _)| place == self.party_at)
        })
    }

    /// Whether there is rock here to raise a tomb of. ASSUMPTION: a road runs
    /// by enough of it, and a town's streets do not.
    fn has_rock(&self) -> bool {
        self.journey.is_some() || self.off_road.is_some()
    }

    /// Minutes until the next dawn a Kraiark could speak at.
    fn minutes_to_dawn(&self) -> u32 {
        let latitude = self.party_latitude();
        let rises = |date: Date| sunrise(date, latitude).unwrap_or(DAWN_HOUR * MINUTES_PER_HOUR);
        let today = rises(self.date);
        let now = self.hour * MINUTES_PER_HOUR + self.minute;
        if now <= today {
            today - now
        } else {
            MINUTES_PER_DAY - now + rises(self.date.next_day())
        }
    }

    fn worshipped(&self, id: PersonId) -> Option<Beyond> {
        self.person(id)?.sheet.as_ref()?.worships
    }

    /// See [`Command::TendDead`].
    pub(crate) fn tend_dead(
        &mut self,
        id: PersonId,
        tend: Tend,
    ) -> Result<Vec<Event>, CommandError> {
        let here = self.dead_here();
        let body = here.into_iter().find(|body| body.person == id);
        let body = body.ok_or(CommandError::NoBodyHere)?;
        let deed = |deed| Event::Dead { person: id, deed };
        match tend {
            Tend::LayToRest { how, at_dawn } => self.lay_to_rest(body, how, at_dawn),
            Tend::Carry => {
                if body.at.is_none() {
                    return Err(CommandError::NoBodyHere);
                }
                if self.bodies_carried() >= self.bodies_carriable() {
                    return Err(CommandError::NothingToCarryThem);
                }
                self.body_mut(id).at = None;
                Ok(vec![deed(DeadDeed::TakenUp)])
            }
            Tend::SetDown => {
                if body.at.is_some() || body.urn {
                    return Err(CommandError::NoBodyHere);
                }
                self.put_down(id);
                Ok(vec![deed(DeadDeed::SetDown)])
            }
            Tend::Search => self.search_the_dead(body),
            Tend::BringHome => {
                if !self.can_bring_home(&body) {
                    return Err(CommandError::NobodyToTakeThem);
                }
                Ok(self.bring_home(body))
            }
        }
    }

    fn body_mut(&mut self, id: PersonId) -> &mut Body {
        let mut bodies = self.bodies.iter_mut();
        bodies
            .find(|body| body.person == id)
            .expect("the caller has found it")
    }

    fn put_down(&mut self, id: PersonId) {
        let here = self.party_spot();
        let body = self.body_mut(id);
        body.at = Some(here);
        body.left = false;
    }

    fn lay_to_rest(
        &mut self,
        body: Body,
        how: Rest,
        at_dawn: bool,
    ) -> Result<Vec<Event>, CommandError> {
        if body.urn {
            return Err(CommandError::NoBodyHere);
        }
        if how == Rest::Tomb && !self.has_rock() {
            return Err(CommandError::NoRockHere);
        }
        let kraiark = self.kraiark_here().filter(|_| at_dawn);
        if at_dawn && kraiark.is_none() {
            return Err(CommandError::NoKraiarkHere);
        }
        let id = body.person;
        let right = custom(self.worshipped(id)).contains(&how);
        let bystanders = !self.nearby_npcs().is_empty();
        let wait = if at_dawn { self.minutes_to_dawn() } else { 0 };
        let minutes = wait + how.hours() * MINUTES_PER_HOUR;
        let mut events = self.advance(minutes, AdvanceKind::Spend).events;
        self.keep_story_items(id);
        if how == Rest::Urn {
            let ashes = self.body_mut(id);
            ashes.urn = true;
            ashes.at = None;
        } else {
            self.bodies.retain(|body| body.person != id);
        }
        self.marks.push(Mark {
            person: id,
            how,
            at: self.party_spot(),
            on: self.date,
        });
        events.push(Event::Dead {
            person: id,
            deed: DeadDeed::LaidToRest {
                how,
                right,
                kraiark,
            },
        });
        let companions = self.companions();
        if right {
            let regard = if at_dawn { DAWN_REGARD } else { BURIAL_REGARD };
            for companion in &companions {
                events.extend(self.regard(*companion, i64::from(regard)));
            }
            if at_dawn && !body.companion {
                let at = self.party_at;
                let text = format!("buried their enemies at dawn near {}", self.place_name(at));
                let key = format!("buried-at-dawn-{}", at.index());
                events.extend(self.start_tale(&key, &text, at, Tone::Honoured, 1));
            }
        } else if !companions.is_empty() || bystanders {
            // Somebody saw, so their people hear of it.
            for faction in self.kin_of(id) {
                let shifted = self.shift_hostility(faction, i64::from(WRONG_CUSTOM));
                events.extend(shifted.unwrap_or_default());
            }
        }
        Ok(events)
    }

    /// Those of the company who see what is done with the dead.
    fn companions(&self) -> Vec<PersonId> {
        let player = self.player_id();
        let mut party = self.company_here();
        party.retain(|id| Some(*id) != player);
        party
    }

    /// Whether searching `body` offends the Grymsiere: the player neither
    /// killed them nor travelled with them, and they carried more than a
    /// story needs.
    fn robs_the_dead(&self, body: &Body) -> bool {
        let sheet = self.person(body.person).and_then(|p| p.sheet.as_ref());
        !body.slain
            && !body.companion
            && sheet.is_some_and(|sheet| {
                !sheet.equipped.is_empty() || sheet.inventory.iter().any(|item| !item.story)
            })
    }

    fn carries_something(&self, id: PersonId) -> bool {
        let sheet = self.person(id).and_then(|person| person.sheet.as_ref());
        sheet.is_some_and(|sheet| !sheet.inventory.is_empty() || !sheet.equipped.is_empty())
    }

    fn search_the_dead(&mut self, body: Body) -> Result<Vec<Event>, CommandError> {
        let id = body.person;
        if body.urn || !self.carries_something(id) {
            return Err(CommandError::NothingToTake);
        }
        let grave = self.robs_the_dead(&body);
        if grave && !body.warned {
            self.body_mut(id).warned = true;
            return Ok(vec![Event::GraveActWarned {
                act: ROB_THE_DEAD.to_string(),
            }]);
        }
        let mut items = Vec::new();
        if let Some(sheet) = self.people[id.index()].sheet.as_mut() {
            items.append(&mut sheet.inventory);
            items.extend(sheet.equipped.drain(..).map(|worn| worn.item));
        }
        self.give_player(items);
        let mut events = vec![Event::Dead {
            person: id,
            deed: DeadDeed::Searched,
        }];
        if grave {
            events.extend(self.offend(ROB_THE_DEAD)?);
        }
        Ok(events)
    }

    fn give_player(&mut self, items: Vec<crate::Item>) {
        let player = self.people.iter_mut().find(|person| person.is_player());
        if let Some(sheet) = player.and_then(|player| player.sheet.as_mut()) {
            for item in items {
                sheet.carry(item);
            }
        }
    }

    /// What a story needs does not go into the ground with someone.
    fn keep_story_items(&mut self, id: PersonId) {
        let Some(sheet) = self.people[id.index()].sheet.as_mut() else {
            return;
        };
        let inventory = std::mem::take(&mut sheet.inventory);
        let (kept, rest) = inventory.into_iter().partition(|item| item.story);
        sheet.inventory = rest;
        self.give_player(kept);
    }

    /// Gives them to their own people. The grievance for losing them in the
    /// player's company ends with it.
    fn bring_home(&mut self, body: Body) -> Vec<Event> {
        let id = body.person;
        self.keep_story_items(id);
        self.bodies.retain(|body| body.person != id);
        let mut events = vec![Event::Dead {
            person: id,
            deed: DeadDeed::BroughtHome,
        }];
        for faction in self.kin_of(id) {
            let shifted = self.shift_hostility(faction, -i64::from(HOME_GOODWILL));
            events.extend(shifted.unwrap_or_default());
        }
        let lost = |crime: &&crate::CrimeRecord| {
            crime.kind == LOST_COMPANION
                && crime.victim == Some(id)
                && crime.status == CrimeStatus::Open
        };
        let lost: Vec<_> = self.crimes.iter().filter(lost).map(|c| c.id).collect();
        for crime in lost {
            let settled = self.resolve_crime(crime, CrimeStatus::Paid);
            events.extend(settled.unwrap_or_default());
        }
        if !body.slain {
            events.extend(self.great_tale(id, "brought", "home", Tone::Honoured));
        }
        events
    }

    /// The tale of someone all the Neck knows, or nothing for anyone else:
    /// "brought Donold Audsen home".
    pub(crate) fn great_tale(
        &mut self,
        id: PersonId,
        did: &str,
        how: &str,
        tone: Tone,
    ) -> Option<Event> {
        let person = self.person(id).filter(|person| person.renowned)?;
        let text = format!("{did} {} {how}", person.name).trim().to_string();
        let key = format!("{did}-{}", person.key);
        self.start_tale(&key, &text, self.party_at, tone, MAX_TALE_SIZE)
    }

    /// Follows the dead after every command: a body the party walked away
    /// from is left, one it can no longer carry is put down, and one nobody
    /// tended in [`BODY_DAYS`] is gone. `before` is where the party was.
    pub(crate) fn settle_dead(&mut self, before: Option<Spot>, events: &mut Vec<Event>) {
        if self.bodies.is_empty() && self.marks.is_empty() {
            return;
        }
        let here = self.party_spot();
        while self.bodies_carried() > self.bodies_carriable() || self.is_held() {
            let carried = |body: &&Body| body.at.is_none() && !(body.urn && !self.is_held());
            let Some(id) = self.bodies.iter().find(carried).map(|body| body.person) else {
                break;
            };
            self.put_down(id);
            events.push(Event::Dead {
                person: id,
                deed: DeadDeed::SetDown,
            });
        }
        let held = self.is_held();
        let mut behind = BTreeSet::new();
        for body in &mut self.bodies {
            if !body.left && body.at.is_some_and(|at| !at.near(here)) {
                body.left = true;
                // Someone led away in bonds did not choose to go.
                if body.companion && !body.urn && !held {
                    behind.insert(body.person);
                }
            }
        }
        for id in behind {
            events.push(Event::Dead {
                person: id,
                deed: DeadDeed::LeftBehind,
            });
            for companion in self.companions() {
                events.extend(self.regard(companion, -i64::from(LEFT_REGARD)));
            }
            events.extend(self.great_tale(id, "left", "where they lay", Tone::Feared));
        }
        let now = self.absolute_minute();
        let people = &self.people;
        self.bodies.retain(|body| {
            let old = now.saturating_sub(body.since) >= BODY_DAYS * u64::from(MINUTES_PER_DAY);
            let sheet = people[body.person.index()].sheet.as_ref();
            let story = sheet.is_some_and(|sheet| sheet.inventory.iter().any(|item| item.story));
            // Something a story needs lies there until it is found.
            body.at.is_none() || !old || story
        });
        for mark in &self.marks {
            if before.is_some_and(|before| passes(before, here, mark.at)) {
                events.push(Event::Dead {
                    person: mark.person,
                    deed: DeadDeed::Passed { how: mark.how },
                });
            }
        }
    }

    /// What the screen shows of the dead here. `None` when there are none.
    pub fn dead_page(&self) -> Option<CaptivePage> {
        let mut lines = Vec::new();
        let mut choices = Vec::new();
        let kraiark = self.kraiark_here();
        for body in self.dead_here() {
            let id = body.person;
            let name = person_name(self, id);
            let mut option = |label: String, tend: Tend, why_not: Option<&str>| {
                choices.push(CaptiveOption {
                    label,
                    command: Command::TendDead { person: id, tend },
                    why_not: why_not.map(str::to_string),
                })
            };
            let home = self.can_bring_home(&body);
            if body.urn {
                lines.push(format!("You carry the ashes of {name} in an urn."));
                if home {
                    option(format!("Give up the urn of {name}"), Tend::BringHome, None);
                }
                continue;
            }
            lines.push(match body.at {
                Some(_) => format!("{name} lies dead here."),
                None => format!("You carry the body of {name}."),
            });
            if let Some(beyond) = self.worshipped(id) {
                lines.push(format!(
                    "{name} wore a token of {}, whose dead are {}.",
                    beyond.title(),
                    custom_words(beyond)
                ));
            }
            for how in Rest::ALL {
                let label = match how {
                    Rest::Grave => format!("Bury {name}"),
                    Rest::Pyre => format!("Burn {name} on a pyre"),
                    Rest::Tomb => format!("Raise a tomb of stones over {name}"),
                    Rest::Urn => format!("Burn {name} and keep the ashes in an urn"),
                };
                if how == Rest::Tomb && !self.has_rock() {
                    continue;
                }
                let lay = |at_dawn| Tend::LayToRest { how, at_dawn };
                option(format!("{label} ({} hours)", how.hours()), lay(false), None);
                let right = custom(self.worshipped(id)).contains(&how);
                if let Some(kraiark) = kraiark.filter(|_| right) {
                    let by = person_name(self, kraiark);
                    option(format!("{label} at dawn, with {by}"), lay(true), None);
                }
            }
            if home {
                option(
                    format!("Give {name} to their people"),
                    Tend::BringHome,
                    None,
                );
            }
            if body.at.is_none() {
                option(format!("Set {name} down"), Tend::SetDown, None);
            } else {
                let room = self.bodies_carried() < self.bodies_carriable();
                let why_not = (!room).then_some("It takes a wagon or a spare horse.");
                option(format!("Carry {name} with you"), Tend::Carry, why_not);
            }
            if self.carries_something(id) {
                let grave = self.robs_the_dead(&body);
                let anyway = if body.warned && grave { " anyway" } else { "" };
                option(
                    format!("Take what {name} carried{anyway}"),
                    Tend::Search,
                    None,
                );
                if body.warned && grave {
                    lines.extend(self.conscience(ROB_THE_DEAD));
                }
            }
        }
        (!lines.is_empty()).then(|| CaptivePage {
            title: "The dead".to_string(),
            lines,
            choices,
        })
    }
}

fn custom_words(beyond: Beyond) -> &'static str {
    match custom(Some(beyond)) {
        [Rest::Pyre] => "burned",
        [Rest::Urn] => "burned, and the ashes kept in an urn",
        [Rest::Grave] => "buried",
        _ => "buried or entombed",
    }
}

/// Whether going from `before` to `now` goes past `mark`: a road's mark when
/// it lies on the stretch walked, and a town's on coming there.
fn passes(before: Spot, now: Spot, mark: Spot) -> bool {
    let Spot::Road { from, to, along } = mark else {
        return now == mark && before != mark;
    };
    let on_it = |spot: Spot| minutes_along(spot, from, to);
    let (Some(start), Some(end)) = (on_it(before), on_it(now)) else {
        return false;
    };
    // Someone standing at the mark has already seen it.
    (start < along && along <= end) || (end <= along && along < start)
}

/// How far along the road from `from` to `to` a spot is. `None` when it is
/// not on that road or at one of its ends.
fn minutes_along(spot: Spot, from: PlaceId, to: PlaceId) -> Option<Distance> {
    match spot {
        Spot::Road {
            from: f,
            to: t,
            along,
        } => ((f, t) == (from, to)).then_some(along),
        Spot::In(place) | Spot::Beside(place, _) if place == from => Some(Distance::ZERO),
        Spot::In(place) | Spot::Beside(place, _) if place == to => {
            Some(Distance::from_walk_minutes(u32::MAX))
        }
        _ => None,
    }
}

/// What happened to one of the dead, in words.
pub(crate) fn deed_line(world: &World, person: PersonId, deed: DeadDeed) -> String {
    let name = person_name(world, person);
    match deed {
        DeadDeed::LaidToRest {
            how,
            right,
            kraiark,
        } => {
            let laid = match how {
                Rest::Grave => format!("You bury {name}"),
                Rest::Pyre => format!("You burn {name} on a pyre"),
                Rest::Tomb => format!("You raise a tomb of stones over {name}"),
                Rest::Urn => format!("You burn {name} and keep the ashes in an urn"),
            };
            let words = kraiark.map_or(String::new(), |id| {
                format!(", and {} speaks over them at dawn", person_name(world, id))
            });
            let custom = if right {
                ""
            } else {
                " It is not the custom of their people."
            };
            format!("{laid}{words}.{custom}")
        }
        DeadDeed::TakenUp => format!("You take the body of {name} with you."),
        DeadDeed::SetDown => format!("You set the body of {name} down."),
        DeadDeed::Searched => format!("You take what {name} carried."),
        DeadDeed::BroughtHome => format!("You give {name} to their own people."),
        DeadDeed::LeftBehind => format!("You leave {name} where they lay."),
        DeadDeed::Passed { how } => format!("You pass the {} of {name}.", how.mark()),
    }
}
