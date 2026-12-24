//! What each companion cares about (Companions and the Camp, step T8).
//!
//! A person's file lists the acts they warm to and those they cool at, and
//! by how much their regard for the player moves ([`Care`]). Most acts are
//! read from the events of each command, like deeds ([`crate::deeds`]). The
//! rest are for a talk to say, with [`crate::dialogue::Action::Show`].
//!
//! Only those who are there see an act. When a tale is told of it, the rest
//! of the company hears of it too: at once when they travel with the player,
//! and on the player's return when they stayed with the standing camp.
//!
//! The same good act pleases someone once a week, and a bad one counts every
//! time. Someone with no list minds nothing, and feels only how life in the
//! company treats them ([`crate::staying`]).
//!
//! Which acts there are, who minds them and by how much are all PLACEHOLDER.

use serde::{Deserialize, Serialize};

use crate::burial::DeadDeed;
use crate::calendar::DAYS_PER_WEEK;
use crate::combat::Side;
use crate::command::Event;
use crate::faction::FactionId;
use crate::favor::KILL_THE_YIELDED;
use crate::ids::PersonId;
use crate::quest;
use crate::staying::Answer;
use crate::world::World;

/// The most one act can move anyone's regard.
pub const MOST_CARE: i32 = 20;

/// From this on an act is something grave to them.
pub(crate) const GRAVE_CARE: i32 = 10;

/// Something the player does that a companion may care about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Act {
    /// A promise to a companion held until its time was up, or a talk says so.
    KeptWord,
    /// Someone went over a promise that came to nothing, or an oath was
    /// broken.
    BrokeWord,
    /// Let a fallen foe go.
    Spared,
    KilledTheYielded,
    /// A crime against someone of the companion's own heritage.
    WrongedTheirKin,
    /// Murder, or killing someone who had yielded.
    Cruelty,
    /// Laid the dead to rest by their own custom.
    BuriedWell,
    RobbedTheDead,
    LiftedAHaunt,
    ProfaneRite,
    /// Had someone's wounds tended through the night.
    TendedTheHurt,
    /// Came to a place the companion had not seen with the player.
    SawSomewhereNew,
    /// Gave the companion work in camp, or charge of it.
    TrustedThem,
    TradedFairly,
    /// Stole, or a talk says so.
    Cheated,
    /// Ended a quest, and did not fail at it.
    FinishedIt,
    /// Won a fight against more than stood with the player.
    Courage,
    BowedToTheEcumenci,
    /// Showed mercy to someone the companion wants dead.
    SparedTheirEnemy,
    LeftItUnasked,
    PressedThem,
    LaughedAtThem,
    WasPatient,
    UsedTheirWeakness,
}

impl Act {
    pub const ALL: [Act; 24] = [
        Act::KeptWord,
        Act::BrokeWord,
        Act::Spared,
        Act::KilledTheYielded,
        Act::WrongedTheirKin,
        Act::Cruelty,
        Act::BuriedWell,
        Act::RobbedTheDead,
        Act::LiftedAHaunt,
        Act::ProfaneRite,
        Act::TendedTheHurt,
        Act::SawSomewhereNew,
        Act::TrustedThem,
        Act::TradedFairly,
        Act::Cheated,
        Act::FinishedIt,
        Act::Courage,
        Act::BowedToTheEcumenci,
        Act::SparedTheirEnemy,
        Act::LeftItUnasked,
        Act::PressedThem,
        Act::LaughedAtThem,
        Act::WasPatient,
        Act::UsedTheirWeakness,
    ];

    /// What the player did, for the tools.
    pub fn name(self) -> &'static str {
        match self {
            Act::KeptWord => "Kept their word",
            Act::BrokeWord => "Broke their word",
            Act::Spared => "Let a fallen foe go",
            Act::KilledTheYielded => "Killed someone who yielded",
            Act::WrongedTheirKin => "Wronged one of their people",
            Act::Cruelty => "Was cruel",
            Act::BuriedWell => "Buried the dead by their custom",
            Act::RobbedTheDead => "Robbed the dead",
            Act::LiftedAHaunt => "Lifted a haunt",
            Act::ProfaneRite => "Performed a profane rite",
            Act::TendedTheHurt => "Had the hurt tended",
            Act::SawSomewhereNew => "Came somewhere new",
            Act::TrustedThem => "Trusted them with work",
            Act::TradedFairly => "Traded fairly",
            Act::Cheated => "Stole or cheated",
            Act::FinishedIt => "Finished a quest",
            Act::Courage => "Won against more",
            Act::BowedToTheEcumenci => "Bowed to the Ecumenci",
            Act::SparedTheirEnemy => "Spared their enemy",
            Act::LeftItUnasked => "Left a question alone",
            Act::PressedThem => "Pressed them about their past",
            Act::LaughedAtThem => "Laughed at them",
            Act::WasPatient => "Was patient with them",
            Act::UsedTheirWeakness => "Used their weakness",
        }
    }

    /// Whether it is done to one companion, who alone minds it.
    pub fn is_personal(self) -> bool {
        matches!(
            self,
            Act::TrustedThem
                | Act::SparedTheirEnemy
                | Act::LeftItUnasked
                | Act::PressedThem
                | Act::LaughedAtThem
                | Act::WasPatient
                | Act::UsedTheirWeakness
        )
    }
}

/// One thing someone cares about, and how far it moves their regard: up when
/// they warm to it, and down when they cool at it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Care {
    pub act: Act,
    pub by: i32,
}

/// The first care in `cares` that makes no sense: one that moves nothing, or
/// too much, or an act listed before.
pub fn bad_care(cares: &[Care]) -> Option<Act> {
    cares.iter().enumerate().find_map(|(at, care)| {
        let twice = cares[..at].iter().any(|other| other.act == care.act);
        let bad = twice || care.by == 0 || care.by.abs() > MOST_CARE;
        bad.then_some(care.act)
    })
}

/// An act, and the one it was done to when that matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Done {
    pub act: Act,
    #[serde(default)]
    pub to: Option<PersonId>,
}

impl From<Act> for Done {
    fn from(act: Act) -> Done {
        Done { act, to: None }
    }
}

impl World {
    /// Reads the acts in what just happened, and moves the regard of everyone
    /// of the company who cares about them and saw or heard.
    pub(crate) fn mind_acts(&mut self, events: &[Event]) -> Vec<Event> {
        let mut minded = Vec::new();
        self.hear_old_news(&mut minded);
        let mut acts: Vec<Done> = Vec::new();
        for done in events.iter().flat_map(|event| self.acts_in(event)) {
            if !acts.contains(&done) {
                acts.push(done);
            }
        }
        let arrived = events.iter().rev().find_map(|event| match event {
            Event::Arrived { at, .. } => Some(*at),
            _ => None,
        });
        let here = self.company_here();
        for id in here.iter().copied() {
            let new = arrived.is_some_and(|place| self.first_time_at(id, place));
            let new = new.then_some(Act::SawSomewhereNew.into());
            for done in acts.iter().copied().chain(new) {
                self.mind(id, done, true, &mut minded);
            }
        }
        let told = |event: &Event| matches!(event, Event::TaleStarted { .. });
        if !events.iter().any(told) {
            return minded;
        }
        acts.retain(|done| !done.act.is_personal());
        for id in self.whole_company() {
            if here.contains(&id) {
                continue;
            }
            if self.people[id.index()].at_camp {
                self.service_of(id).to_hear.extend(&acts);
                continue;
            }
            for done in &acts {
                self.mind(id, *done, false, &mut minded);
            }
        }
        minded
    }

    /// Those who were with the standing camp hear what the player did
    /// meanwhile, once they are together again.
    fn hear_old_news(&mut self, minded: &mut Vec<Event>) {
        for id in self.followers_now() {
            let service = self.people[id.index()].service.as_mut();
            let news = service.map(|service| std::mem::take(&mut service.to_hear));
            for done in news.unwrap_or_default() {
                self.mind(id, done, false, minded);
            }
        }
    }

    /// Whether `id` had not been to `place` with the player.
    fn first_time_at(&mut self, id: PersonId, place: crate::PlaceId) -> bool {
        if self.people[id.index()].cares.is_empty() {
            return false;
        }
        let been = &mut self.service_of(id).been;
        let new = !been.contains(&place);
        if new {
            been.push(place);
        }
        new
    }

    /// Moves what `id` thinks of the player over `done`, if they care.
    fn mind(&mut self, id: PersonId, done: Done, seen: bool, minded: &mut Vec<Event>) {
        let person = &self.people[id.index()];
        if person.dead || !person.is_of_company() || person.is_player() {
            return;
        }
        let Some(care) = person.cares.iter().find(|care| care.act == done.act) else {
            return;
        };
        let by = care.by;
        let touches = match done.act {
            Act::WrongedTheirKin => done.to.is_some_and(|to| self.are_kin(id, to)),
            act if act.is_personal() => done.to == Some(id),
            _ => true,
        };
        if !touches {
            return;
        }
        let today = self.date;
        let pleased = &mut self.service_of(id).pleased;
        pleased.retain(|(_, on)| today.days_since(*on) < DAYS_PER_WEEK);
        if by > 0 {
            if pleased.iter().any(|(act, _)| *act == done.act) {
                return;
            }
            pleased.push((done.act, today));
        }
        let Some(changed) = self.regard(id, i64::from(by)) else {
            return;
        };
        minded.push(Event::ActMinded {
            person: id,
            act: done.act,
            by,
            seen,
        });
        minded.push(changed);
    }

    fn are_kin(&self, one: PersonId, other: PersonId) -> bool {
        let heritage = |id: PersonId| {
            let sheet = self.person(id)?.sheet.as_ref()?;
            Some(sheet.heritage)
        };
        heritage(one).is_some() && heritage(one) == heritage(other)
    }

    fn acts_in(&self, event: &Event) -> Vec<Done> {
        let to = |act, to| vec![Done { act, to: Some(to) }];
        let ours = |id: PersonId| {
            let person = self.person(id);
            person.is_some_and(|person| person.is_player() || person.is_of_company())
        };
        match event {
            Event::ActShown { done } => vec![*done],
            Event::Spared { person, by } if by.is_some_and(ours) && !ours(*person) => {
                vec![Act::Spared.into()]
            }
            Event::GraveActDone { act } => match act.as_str() {
                KILL_THE_YIELDED => vec![Act::KilledTheYielded.into(), Act::Cruelty.into()],
                crate::burial::ROB_THE_DEAD => vec![Act::RobbedTheDead.into()],
                "break-an-oath" => vec![Act::BrokeWord.into()],
                _ => Vec::new(),
            },
            Event::CrimeRecorded {
                offender,
                victim,
                kind,
                ..
            } if ours(*offender) => {
                let mut acts = Vec::new();
                if victim.is_some() {
                    acts.push(Done {
                        act: Act::WrongedTheirKin,
                        to: *victim,
                    });
                }
                match kind.as_str() {
                    "murder" => acts.push(Act::Cruelty.into()),
                    "theft" => acts.push(Act::Cheated.into()),
                    _ => {}
                }
                acts
            }
            Event::Dead {
                deed: DeadDeed::LaidToRest { right: true, .. },
                ..
            } => vec![Act::BuriedWell.into()],
            Event::HauntEnded { .. } => vec![Act::LiftedAHaunt.into()],
            Event::ProfaneRitePerformed { .. } => vec![Act::ProfaneRite.into()],
            Event::Tended { .. } => vec![Act::TendedTheHurt.into()],
            Event::JobSet {
                person,
                job: Some(_),
            }
            | Event::PutInCharge { person } => to(Act::TrustedThem, *person),
            Event::Traded { .. } => vec![Act::TradedFairly.into()],
            Event::QuestEnded {
                known: true,
                reason: None,
                outcome: quest::Outcome::Succeeded | quest::Outcome::Other(_),
                ..
            } => vec![Act::FinishedIt.into()],
            Event::JoinedFaction { faction, .. } if *faction == FactionId::ECUMENCI => {
                vec![Act::BowedToTheEcumenci.into()]
            }
            _ => Vec::new(),
        }
    }

    /// `id` had the player's promise, and its time is up with nothing amiss.
    /// Said once.
    pub(crate) fn promise_kept(&mut self, id: PersonId) -> Option<Event> {
        if self.why_leave(id).is_some() {
            return None;
        }
        let today = self.date;
        let warning = self.service_of(id).warning.as_mut()?;
        let due = warning.answer == Answer::Promise && !warning.kept;
        if !due || today.days_since(warning.on) < warning.days() {
            return None;
        }
        warning.kept = true;
        Some(Event::ActShown {
            done: Act::KeptWord.into(),
        })
    }
}

/// Whether winning this fight took courage: more stood against the party than
/// with it.
pub(crate) fn took_courage(fight: &crate::combat::Fight) -> bool {
    let party = fight.fighters.values().filter(|f| f.side == Side::PARTY);
    let party = party.count();
    fight.fighters.len() > 2 * party
}
