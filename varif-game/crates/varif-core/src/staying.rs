//! Why the company stays, and how it leaves (Companions and the Camp, step
//! T5).
//!
//! - **Spirits**, from 0 to 100, are how life in the company is treating
//!   someone. Hunger, thirst, cold, lost fights and deaths lower them; full
//!   nights, beds and victories raise them. They are not regard, which is
//!   what someone thinks of the player.
//! - **A reason** ([`Reason`]) is what a named companion came for. It decides
//!   what they put up with, and what drives them off. Someone with none feels
//!   only spirits.
//! - **Leaving** takes two steps. The evening after something gives way
//!   ([`Cause`]) they ask to speak with the player, whose answer
//!   ([`Answer`]) buys time. If it still holds when that time is up, or
//!   something gives way again, they are gone in the morning. Whoever thinks
//!   little of someone who sells people ([`crate::slaver`]) goes without a
//!   word.
//! - **Coming back:** a named companion who left turns up once, if the matter
//!   was mended, and asks to.
//!
//! Nobody leaves in a fight, while the party is held, or far from any road
//! ([`World::can_part`]). Those who came for a wage are paid on Seldyn, by
//! themselves, from the party's purse.
//!
//! Every number and every word here is a PLACEHOLDER.

use serde::{Deserialize, Serialize};

use crate::calendar::{Date, DAYS_PER_WEEK};
use crate::captivity::{CaptiveOption, CaptivePage};
use crate::cares::{Act, Done};
use crate::character::ItemType;
use crate::command::{Command, CommandError, Event};
use crate::evening::COOKED_MEAL;
use crate::ids::{PersonId, PlaceId};
use crate::mythos::Tone;
use crate::provisions::Night;
use crate::space::WorldCell;
use crate::text::{coins_text, person_name};
use crate::units::Distance;
use crate::world::World;

/// The best spirits can be.
pub const MAX_SPIRITS: u32 = 100;
/// The spirits of someone who has just joined.
pub const FIRST_SPIRITS: u32 = 60;
/// Under this they have had enough of the life.
pub const LOW_SPIRITS: u32 = 20;
/// A named companion who thinks less of the player than this has had enough
/// of them.
pub const LOW_REGARD: u32 = 30;

/// What a night with no food at all takes from their spirits.
pub const HUNGER: u32 = 10;
pub const THIRST: u32 = 10;
/// A night without a fire.
pub const COLD: u32 = 5;
/// A night in the open for want of a tent.
pub const EXPOSURE: u32 = 3;
/// What a night with all they needed gives.
pub const GOOD_NIGHT: u32 = 4;
/// What a night in a bed gives.
pub const BED_NIGHT: u32 = 8;
pub const VICTORY: u32 = 5;
pub const DEFEAT: u32 = 8;
/// What the death of one of the company takes from the rest.
pub const GRIEF: u32 = 15;
/// What a missed payday takes from whoever was owed.
pub const UNPAID: u32 = 15;

/// The weekday wages are paid on (Casimir, 23 Dec 2026).
pub const PAYDAY: &str = "Seldyn";
/// A week's wage in silver, for someone who does not fight and for someone
/// who does.
pub const HAND_SILVER: u32 = 1;
pub const FIGHTER_SILVER: u32 = 2;

/// How long someone who came for the player's name waits for a tale to be
/// proud of.
pub const QUIET_DAYS: u32 = 40;
/// How many fights in a row they will see lost.
pub const DEFEATS_BORNE: u32 = 3;
/// How far back someone on their own road will go: two days on foot.
pub const TURNED_BACK: Distance = Distance::from_walk_minutes(2 * 8 * 60);

/// How many days a promise buys, and any other answer.
pub const PROMISE_DAYS: u32 = 10;
pub const ANSWER_DAYS: u32 = 5;
/// After this long without cause, a warning is forgotten, and the next
/// trouble brings a new one.
pub const FORGOTTEN_DAYS: u32 = 50;
/// What leaving over a broken promise costs the player with them.
const BROKEN_PROMISE: i64 = -10;
/// How long someone who left stays away at least.
pub const AWAY_DAYS: u32 = 10;
/// The regard of someone who comes back, at the least.
const MENDED_REGARD: u32 = 40;
/// The days of food and water that bring back someone the life drove off.
const MENDED_STORES: u32 = 3;

/// How far from where it left the road the company must be for nobody to go
/// off alone, in world cells of two metres.
pub const FAR_FROM_ROAD: u32 = 2_000;
/// How many of a company its page tells of one by one.
const TOLD_APART: usize = 12;

/// What someone follows the player for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reason {
    /// They think well of the player. They bear hunger and thirst best.
    Bond,
    /// The player's name, while it grows in a way they can be proud of.
    Renown,
    /// Coin, once a week.
    Wage,
    /// The player is going their way.
    OwnRoad {
        /// The key of the place they are bound for.
        to: String,
    },
    /// Their own road too, to somewhere that is not on the map yet, or that
    /// they will not name. The company can neither reach it nor turn back
    /// from it.
    FarRoad {
        /// The name of the place, when they say it.
        to: Option<String>,
    },
}

/// What has given way for someone who wants to leave.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cause {
    /// They think too little of the player.
    Regard,
    /// The life has worn them out.
    Spirits,
    /// A payday was missed.
    Unpaid,
    /// Nothing worth telling has been done for too long.
    Quiet,
    /// The last tale told of the player shames them.
    Shame,
    /// Too many fights lost in a row.
    Defeats,
    /// They are where they were going.
    Arrived,
    /// The player has turned back from where they were going.
    TurnedBack,
}

/// What the player says to someone who wants to leave, or to come back
/// ([`Command::AnswerCompanion`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    /// It will change. Buys the most time, and costs regard if it is broken.
    Promise,
    /// Tell them why. Settles what is done and cannot be changed.
    Explain,
    /// Pay them what they are owed.
    Pay,
    /// They go now, with no hard feelings.
    LetGo,
    TakeBack,
    TurnAway,
}

/// Said to the player once, before anyone leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warning {
    pub cause: Cause,
    pub on: Date,
    pub answer: Answer,
    /// The player's promise held until its time was up.
    #[serde(default)]
    pub kept: bool,
}

impl Warning {
    /// How many days the player's answer bought.
    pub(crate) fn days(self) -> u32 {
        match self.answer {
            Answer::Promise => PROMISE_DAYS,
            _ => ANSWER_DAYS,
        }
    }
}

/// How things stand with a follower. Someone who has none yet has just
/// joined.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Service {
    pub spirits: u32,
    /// The day their wages are paid up to.
    pub paid_to: Date,
    /// The last payday passed them by.
    #[serde(default)]
    pub unpaid: bool,
    /// Tales before this one no longer weigh with them.
    #[serde(default)]
    pub tales_from: usize,
    /// The day the quiet is counted from when there is no tale since.
    pub quiet_from: Date,
    /// Fights lost since the last one won.
    #[serde(default)]
    pub defeats: u32,
    /// They have been where they were going.
    #[serde(default)]
    pub arrived: bool,
    /// The nearest the company has been to it.
    #[serde(default)]
    pub nearest: Option<Distance>,
    #[serde(default)]
    pub warning: Option<Warning>,
    /// What pleased them this week ([`crate::cares`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pleased: Vec<(Act, Date)>,
    /// What the player did while they were in the standing camp, and will be
    /// told of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to_hear: Vec<Done>,
    /// Where they have been with the player.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub been: Vec<PlaceId>,
}

/// Someone who left of their own will.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Left {
    pub cause: Cause,
    pub on: Date,
    /// What they were owed, in copper.
    #[serde(default)]
    pub owed: u32,
    /// They have asked to come back, which they do once.
    #[serde(default)]
    pub asked: bool,
}

/// Someone waiting for the player's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asking {
    pub person: PersonId,
    pub cause: Cause,
    /// True for someone who left and would come back.
    #[serde(default)]
    pub back: bool,
}

/// A week's wages in copper for this many.
pub fn week_wages(hands: u32, fighters: u32) -> u32 {
    let silver = ItemType::Silver.coin_value().unwrap_or_default();
    (hands * HAND_SILVER + fighters * FIGHTER_SILVER).saturating_mul(silver)
}

/// Spirits in a word.
pub fn spirits_word(spirits: u32) -> &'static str {
    match spirits {
        0..20 => "wretched",
        20..40 => "low",
        40..60 => "fair",
        60..80 => "good",
        _ => "high",
    }
}

impl World {
    /// How life in the company is treating `id`. `None` for the player and
    /// for anyone who does not follow them.
    pub fn spirits(&self, id: PersonId) -> Option<u32> {
        let person = self
            .person(id)
            .filter(|p| p.is_of_company() && !p.is_player())?;
        let service = person.service.as_ref();
        Some(service.map_or(FIRST_SPIRITS, |service| service.spirits))
    }

    /// Everyone who follows the player, and those in their standing camp too.
    pub(crate) fn whole_company(&self) -> Vec<PersonId> {
        let mut company = self.followers_now();
        company.extend(self.camp_people());
        company
    }

    /// Everyone who follows the player and is with them.
    pub(crate) fn followers_now(&self) -> Vec<PersonId> {
        let player = self.player_id();
        let mut company = self.party_members();
        company.retain(|id| Some(*id) != player);
        company
    }

    /// How things stand with the follower `id`, from now on if nothing was
    /// kept of it before.
    pub(crate) fn service_of(&mut self, id: PersonId) -> &mut Service {
        if self.people[id.index()].service.is_none() {
            let new = Service {
                spirits: FIRST_SPIRITS,
                paid_to: self.date,
                unpaid: false,
                tales_from: self.tales.len(),
                quiet_from: self.date,
                defeats: 0,
                arrived: false,
                nearest: None,
                warning: None,
                pleased: Vec::new(),
                to_hear: Vec::new(),
                been: vec![self.party_at],
            };
            self.people[id.index()].service = Some(new);
        }
        let service = self.people[id.index()].service.as_mut();
        service.expect("filled in above")
    }

    /// Starts `id`'s time with the company.
    pub(crate) fn begin_service(&mut self, id: PersonId) {
        self.people[id.index()].service = None;
        self.people[id.index()].leaving = false;
        self.service_of(id);
        self.measure_road(id);
    }

    fn move_spirits(&mut self, id: PersonId, up: u32, down: u32) {
        let service = self.service_of(id);
        let spirits = (service.spirits + up).saturating_sub(down);
        service.spirits = spirits.min(MAX_SPIRITS);
    }

    /// What a night on their own stores does to the spirits of `people`.
    pub(crate) fn feel_night(&mut self, people: &[PersonId], night: Night, rough: bool) {
        for id in self.whole_company() {
            if !people.contains(&id) {
                continue;
            }
            let reason = self.people[id.index()].follows_for.clone();
            let reason = reason.unwrap_or(Reason::Renown);
            let (up, down) = night_felt(night, rough, &reason);
            self.move_spirits(id, up, down);
        }
    }

    /// Someone cooked for `people`.
    pub(crate) fn feel_meal(&mut self, people: &[PersonId]) {
        for id in self.whole_company() {
            if people.contains(&id) {
                self.move_spirits(id, COOKED_MEAL, 0);
            }
        }
    }

    /// `people` slept in beds, and were fed.
    pub(crate) fn feel_beds(&mut self, people: &[PersonId]) {
        for id in self.followers_now() {
            if people.contains(&id) {
                self.move_spirits(id, BED_NIGHT, 0);
            }
        }
    }

    pub(crate) fn feel_fight(&mut self, won: bool) {
        for id in self.followers_now() {
            let service = self.service_of(id);
            if won {
                service.defeats = 0;
                self.move_spirits(id, VICTORY, 0);
            } else {
                service.defeats += 1;
                self.move_spirits(id, 0, DEFEAT);
            }
        }
        let (up, down) = if won { (VICTORY, 0) } else { (0, DEFEAT) };
        self.bands_feel(false, up, down);
    }

    /// One of the company has died.
    pub(crate) fn feel_death(&mut self) {
        self.note_happening(crate::talks::Happening::Death);
        for id in self.followers_now() {
            self.move_spirits(id, 0, GRIEF);
        }
        self.bands_feel(false, 0, GRIEF);
    }

    /// What `id` is paid a week, in copper. `None` unless they follow for a
    /// wage.
    pub fn wage_of(&self, id: PersonId) -> Option<u32> {
        let person = self.person(id).filter(|p| p.is_of_company())?;
        (person.follows_for == Some(Reason::Wage)).then(|| wage_for(person.noncombatant))
    }

    /// What the company is paid each week, in copper.
    pub fn wages(&self) -> u32 {
        let company = self.whole_company();
        let named: u32 = company.iter().filter_map(|id| self.wage_of(*id)).sum();
        let bands = self.hired_bands.iter().map(crate::bands::Band::wages);
        bands.fold(named, u32::saturating_add)
    }

    /// What `id` has earned and not been paid, in copper.
    pub fn wages_owed(&self, id: PersonId) -> u32 {
        let paid_to = self
            .person(id)
            .and_then(|person| person.service.as_ref())
            .map_or(self.date, |service| service.paid_to);
        let days = self.date.days_since(paid_to);
        self.wage_of(id).unwrap_or_default() * days / DAYS_PER_WEEK
    }

    /// The day turned to a new one: wages, on [`PAYDAY`]. Each is paid all
    /// they are owed or nothing. While the party is held nobody asks.
    pub(crate) fn payday(&mut self, events: &mut Vec<Event>) {
        if self.date.weekday_name() != PAYDAY || self.is_held() {
            return;
        }
        self.pay_everyone(&self.followers_now(), events);
        self.camp_payday();
    }

    /// `id` was in the camp with no purse to pay them from, for the second
    /// payday running.
    pub(crate) fn miss_wages(&mut self, id: PersonId) {
        if self.wages_owed(id) > 0 {
            self.service_of(id).unpaid = true;
            self.move_spirits(id, 0, UNPAID);
        }
    }

    /// Pays each of `people` what they are owed, or says who could not be.
    pub(crate) fn pay_everyone(&mut self, people: &[PersonId], events: &mut Vec<Event>) {
        // How many, and the copper.
        let (mut paid, mut missed) = ((0, 0), (0, 0));
        for &id in people {
            if self.wage_of(id).is_none() {
                continue;
            }
            self.service_of(id);
            let owed = self.wages_owed(id);
            if owed == 0 {
                continue;
            }
            if self.pay_wages(id, events) {
                paid = (paid.0 + 1, paid.1 + owed);
            } else {
                missed = (missed.0 + 1, missed.1 + owed);
                self.service_of(id).unpaid = true;
                self.move_spirits(id, 0, UNPAID);
            }
        }
        self.pay_bands(&mut paid, &mut missed, events);
        if let (people @ 1.., copper) = paid {
            events.push(Event::WagesPaid { people, copper });
        }
        if let (people @ 1.., copper) = missed {
            events.push(Event::WagesMissed { people, copper });
        }
    }

    /// Pays `id` all they are owed, or returns false when the party cannot.
    fn pay_wages(&mut self, id: PersonId, events: &mut Vec<Event>) -> bool {
        let (paid, spent) = self.party_pays(self.wages_owed(id));
        if paid {
            events.extend(spent);
            let today = self.date;
            let service = self.service_of(id);
            service.paid_to = today;
            service.unpaid = false;
        }
        paid
    }

    /// See [`crate::DebugCommand::SetSpirits`].
    pub(crate) fn set_spirits(&mut self, id: PersonId, spirits: u32) -> Result<(), CommandError> {
        self.spirits(id).ok_or(CommandError::NotFollowing)?;
        self.service_of(id).spirits = spirits.min(MAX_SPIRITS);
        Ok(())
    }

    /// See [`crate::DebugCommand::SetReason`].
    pub(crate) fn set_reason(
        &mut self,
        id: PersonId,
        reason: Option<Reason>,
    ) -> Result<(), CommandError> {
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        if person.is_player() {
            return Err(CommandError::NotAnNpc);
        }
        let follows = person.is_of_company();
        self.people[id.index()].follows_for = reason;
        if follows {
            self.begin_service(id);
        }
        Ok(())
    }

    /// Notes how near the company is to where `id` is bound.
    pub(crate) fn measure_road(&mut self, id: PersonId) {
        let Some(Reason::OwnRoad { to }) = &self.people[id.index()].follows_for else {
            return;
        };
        let Some(to) = self.find_place(to) else {
            return;
        };
        let arrived = self.party_at == to && !self.away();
        let far = self.road_lengths_from(to)[self.party_at.index()];
        let service = self.service_of(id);
        service.arrived |= arrived;
        service.nearest = match (service.nearest, far) {
            (Some(before), Some(now)) => Some(before.min(now)),
            (before, now) => before.or(now),
        };
    }

    /// What would make the follower `id` leave now, if anything.
    pub fn why_leave(&self, id: PersonId) -> Option<Cause> {
        let person = self
            .person(id)
            .filter(|p| p.is_of_company() && !p.is_player())?;
        let spirits = self.spirits(id)?;
        let worn = (spirits < LOW_SPIRITS).then_some(Cause::Spirits);
        let Some(reason) = &person.follows_for else {
            return worn;
        };
        let service = person.service.as_ref();
        let gone = service.and_then(|service| match reason {
            // Their regard is all that holds them, and is asked of everyone.
            Reason::Bond | Reason::FarRoad { .. } => None,
            Reason::Wage => service.unpaid.then_some(Cause::Unpaid),
            Reason::Renown => self.name_fades(service),
            // In the camp they wait where they are.
            Reason::OwnRoad { .. } if person.at_camp => service.arrived.then_some(Cause::Arrived),
            Reason::OwnRoad { to } => self.road_parts(service, to),
        });
        let attitude = person.sheet.as_ref().and_then(|s| s.role.attitude());
        let scorned = attitude.is_some_and(|attitude| attitude < LOW_REGARD);
        gone.or(scorned.then_some(Cause::Regard)).or(worn)
    }

    /// Why someone who came for the player's name is no longer proud of it.
    fn name_fades(&self, service: &Service) -> Option<Cause> {
        let tales = self.tales.get(service.tales_from..).unwrap_or_default();
        if tales.last().is_some_and(|tale| tale.tone == Tone::Feared) {
            return Some(Cause::Shame);
        }
        if service.defeats >= DEFEATS_BORNE {
            return Some(Cause::Defeats);
        }
        let last = tales.last().map_or(service.quiet_from, |tale| tale.on);
        (self.date.days_since(last) >= QUIET_DAYS).then_some(Cause::Quiet)
    }

    /// Why someone on their own road no longer shares the player's.
    fn road_parts(&self, service: &Service, to: &str) -> Option<Cause> {
        if service.arrived {
            return Some(Cause::Arrived);
        }
        let to = self.find_place(to)?;
        let far = self.road_lengths_from(to)[self.party_at.index()]?;
        let turned = far > service.nearest? + TURNED_BACK;
        turned.then_some(Cause::TurnedBack)
    }

    /// Whether anyone could go their own way from here: not in a fight, nor
    /// while the party is held, nor far from any road.
    pub fn can_part(&self) -> bool {
        self.fight.is_none() && !self.is_held() && !self.off_road.is_some_and(is_far)
    }

    /// The morning after a night's sleep: those who had warned the player are
    /// gone if it came to nothing. Whoever has something to say keeps it for
    /// the evening ([`World::evening_word`]).
    pub(crate) fn morning_partings(&mut self, events: &mut Vec<Event>) {
        for id in self.followers_now() {
            if self.forget_yesterday(id) {
                events.push(Event::Forgot { person: id });
            }
        }
        for id in self.followers_now() {
            self.measure_road(id);
        }
        if self.can_part() {
            for id in self.followers_now() {
                if let Some(cause) = self.goes_now(id) {
                    self.walk_out(id, cause, events);
                }
            }
        }
        for id in self.followers_now() {
            events.extend(self.promise_kept(id));
        }
        if self.can_part() {
            let news = self.band_partings(false);
            events.extend(news.into_iter().map(Event::BandLeaves));
        }
    }

    /// `id` loses the day before, if they are someone who does
    /// ([`crate::world::Person::forgets`]), and says whether there was
    /// anything to lose. What they think of the player stays.
    fn forget_yesterday(&mut self, id: PersonId) -> bool {
        let mut lost = false;
        for flag in &self.people[id.index()].forgets {
            lost |= self.flags.remove(flag);
        }
        lost
    }

    /// The day has turned for those who are not with the player: the
    /// forgetful among them have slept.
    pub(crate) fn strangers_forget(&mut self) {
        for at in 0..self.people.len() {
            if !self.people[at].in_party {
                self.forget_yesterday(PersonId(at as u32));
            }
        }
    }

    /// Whether `id` is gone this morning, and over what: `Some(None)` for
    /// someone the player sold.
    pub(crate) fn goes_now(&mut self, id: PersonId) -> Option<Option<Cause>> {
        if std::mem::take(&mut self.people[id.index()].leaving) {
            return Some(None);
        }
        let warning = self.people[id.index()].service.as_ref()?.warning?;
        let days = self.date.days_since(warning.on);
        let cause = self.why_leave(id);
        if days >= FORGOTTEN_DAYS {
            self.service_of(id).warning = None;
            return None;
        }
        cause.filter(|_| days >= warning.days()).map(Some)
    }

    /// `id` is gone, over `cause`, or over someone the player sold.
    pub(crate) fn walk_out(&mut self, id: PersonId, cause: Option<Cause>, events: &mut Vec<Event>) {
        let service = self.people[id.index()].service.clone();
        let owed = self.wages_owed(id);
        let Ok(gone) = self.dismiss(id) else {
            return;
        };
        events.push(Event::WalkedOut { person: id, cause });
        events.extend(gone);
        let Some(cause) = cause else {
            return;
        };
        let warning = service.and_then(|service| service.warning);
        if warning.is_some_and(|warning| warning.answer == Answer::Promise) {
            events.extend(self.regard(id, BROKEN_PROMISE));
            events.push(Event::ActShown {
                done: Act::BrokeWord.into(),
            });
        }
        let on = self.date;
        let person = &mut self.people[id.index()];
        // It is theirs to come back now.
        person.recruitable = false;
        person.left = Some(Left {
            cause,
            on,
            owed,
            asked: person.left.is_some_and(|left| left.asked),
        });
    }

    /// Whether what drove `id` off has been put right.
    fn is_mended(&self, id: PersonId, left: Left) -> bool {
        let proud = |world: &World| {
            let last = world.tales.last();
            last.is_some_and(|tale| tale.tone == Tone::Honoured && tale.on > left.on)
        };
        match left.cause {
            Cause::Regard => {
                let sheet = self.people[id.index()].sheet.as_ref();
                let attitude = sheet.and_then(|sheet| sheet.role.attitude());
                attitude.is_some_and(|attitude| attitude >= MENDED_REGARD) || proud(self)
            }
            Cause::Spirits => {
                let stores = self.stores();
                stores.food_days.min(stores.water_days) >= MENDED_STORES
            }
            Cause::Unpaid => self.party_purse() >= left.owed,
            Cause::Quiet | Cause::Shame | Cause::Defeats => proud(self),
            Cause::Arrived | Cause::TurnedBack => false,
        }
    }

    /// The first who would come back, of the named companions who left.
    fn would_come_back(&self) -> Option<Asking> {
        self.people.iter().enumerate().find_map(|(index, person)| {
            let person_id = PersonId(index as u32);
            let left = person.left.filter(|left| !left.asked)?;
            let could = person.follows_for.is_some()
                && !(person.in_party || person.dead || person.out_of_sight)
                && person.captive.is_none()
                && person.sold.is_none();
            let mended = could
                && self.date.days_since(left.on) >= AWAY_DAYS
                && self.is_mended(person_id, left);
            mended.then_some(Asking {
                person: person_id,
                cause: left.cause,
                back: true,
            })
        })
    }

    /// The next person with something to say asks to speak with the player:
    /// a follower who has not warned them yet, or else someone who would come
    /// back.
    pub(crate) fn someone_asks(&mut self, events: &mut Vec<Event>) {
        self.asking = None;
        if self.fight.is_some() || self.is_held() {
            return;
        }
        let warns = self.followers_now().into_iter().find_map(|person| {
            // Someone who goes without a word tonight has none to say.
            let silent = self.has_warned(person) || self.people[person.index()].leaving;
            let cause = self.why_leave(person).filter(|_| !silent)?;
            Some(Asking {
                person,
                cause,
                back: false,
            })
        });
        let back = || self.would_come_back().filter(|_| self.can_part());
        self.asking = warns.or_else(back);
        if let Some(Asking {
            person,
            cause,
            back,
        }) = self.asking
        {
            events.push(Event::AsksToSpeak {
                person,
                cause,
                back,
            });
        }
    }

    /// Who waits for the player's answer, if someone still does.
    pub fn who_asks(&self) -> Option<Asking> {
        let asking = self.asking?;
        let person = self.person(asking.person)?;
        let waits = !person.dead
            && person.in_party != asking.back
            && person.captive.is_none()
            && person.sold.is_none();
        (waits && self.fight.is_none() && !self.is_held()).then_some(asking)
    }

    /// See [`Command::AnswerCompanion`].
    pub(crate) fn answer_companion(&mut self, answer: Answer) -> Result<Vec<Event>, CommandError> {
        let asking = self.who_asks().ok_or(CommandError::NobodyAsks)?;
        let id = asking.person;
        if !answers_to(asking).contains(&answer) {
            return Err(CommandError::NobodyAsks);
        }
        let today = self.date;
        self.spend_evening();
        let mut events = vec![Event::CompanionAnswered { person: id, answer }];
        match answer {
            Answer::LetGo => events.extend(self.dismiss(id)?),
            Answer::TurnAway => self.has_asked(id),
            Answer::TakeBack => self.take_back(id, &mut events)?,
            Answer::Pay if !self.pay_wages(id, &mut events) => {
                return Err(CommandError::CannotAfford);
            }
            Answer::Promise | Answer::Explain | Answer::Pay => self.set_warning(
                id,
                Warning {
                    cause: asking.cause,
                    on: today,
                    answer,
                    kept: false,
                },
            ),
        }
        self.someone_asks(&mut events);
        Ok(events)
    }

    /// Whether `id` has said they have had enough.
    pub(crate) fn has_warned(&self, id: PersonId) -> bool {
        let service = self.people[id.index()].service.as_ref();
        service.is_some_and(|service| service.warning.is_some())
    }

    /// `id` has had their answer. An explanation settles what is done.
    pub(crate) fn set_warning(&mut self, id: PersonId, warning: Warning) {
        let tales = self.tales.len();
        let service = self.service_of(id);
        if warning.answer == Answer::Explain {
            service.tales_from = tales;
            service.quiet_from = warning.on;
            service.defeats = 0;
        }
        service.warning = Some(warning);
    }

    fn has_asked(&mut self, id: PersonId) {
        if let Some(left) = &mut self.people[id.index()].left {
            left.asked = true;
        }
    }

    /// `id` has found the company again, and is taken back with what they
    /// were owed.
    fn take_back(&mut self, id: PersonId, events: &mut Vec<Event>) -> Result<(), CommandError> {
        let owed = self.people[id.index()].left.map_or(0, |left| left.owed);
        if self.party_purse() < owed {
            return Err(CommandError::CannotAfford);
        }
        events.extend(self.join_from_afar(id)?);
        events.extend(self.party_pays(owed).1);
        let sheet = self.people[id.index()].sheet.as_ref();
        let attitude = sheet.and_then(|sheet| sheet.role.attitude());
        let short = MENDED_REGARD.saturating_sub(attitude.unwrap_or(MENDED_REGARD));
        events.extend(self.regard(id, i64::from(short)));
        self.has_asked(id);
        Ok(())
    }

    /// What the screen shows while someone waits for the player's answer.
    pub fn asking_page(&self) -> Option<CaptivePage> {
        let asking = self.who_asks()?;
        let name = person_name(self, asking.person);
        let person = self.person(asking.person)?;
        let owed = if asking.back {
            person.left.map_or(0, |left| left.owed)
        } else {
            self.wages_owed(asking.person)
        };
        let short = self.party_purse() < owed;
        let title = if asking.back {
            format!("{name} has come back")
        } else {
            format!("{name} asks to speak with you")
        };
        let mut lines = vec![if asking.back {
            back_words(asking.cause).to_string()
        } else {
            asking.cause.words().to_string()
        }];
        if owed > 0 {
            lines.push(format!("You owe them {}.", coins_text(owed)));
        }
        let choices = answers_to(asking)
            .iter()
            .map(|&answer| {
                let pays = answer == Answer::Pay || (answer == Answer::TakeBack && owed > 0);
                let label = match answer {
                    Answer::Promise => "Promise it will change".to_string(),
                    Answer::Explain => "Tell them why".to_string(),
                    Answer::Pay => format!("Pay them ({})", coins_text(owed)),
                    Answer::LetGo => "Let them go".to_string(),
                    Answer::TakeBack if pays => {
                        format!("Pay them and take them back ({})", coins_text(owed))
                    }
                    Answer::TakeBack => "Take them back".to_string(),
                    Answer::TurnAway => "Send them away".to_string(),
                };
                CaptiveOption {
                    label,
                    command: Command::AnswerCompanion(answer),
                    why_not: (pays && short).then(|| "The party does not have that.".to_string()),
                }
            })
            .collect();
        Some(CaptivePage {
            title,
            lines,
            choices,
        })
    }

    /// How the company is and what it is owed, for its page.
    pub(crate) fn staying_lines(&self) -> Vec<String> {
        let company = self.followers_now();
        let mut lines: Vec<String> = company
            .iter()
            .take(TOLD_APART)
            .map(|id| self.staying_line(*id))
            .collect();
        let rest = company.get(TOLD_APART..).unwrap_or_default();
        if !rest.is_empty() {
            let low = rest.iter().filter_map(|id| self.spirits(*id));
            let low = low.filter(|spirits| *spirits < LOW_SPIRITS).count();
            lines.push(format!(
                "And {} more, {low} of them in wretched spirits.",
                rest.len()
            ));
        }
        let wages = self.wages();
        if wages > 0 {
            lines.push(format!(
                "Wages of {} a week, paid on {PAYDAY}.",
                coins_text(wages)
            ));
        }
        lines
    }

    fn staying_line(&self, id: PersonId) -> String {
        let person = &self.people[id.index()];
        let spirits = spirits_word(self.spirits(id).unwrap_or(FIRST_SPIRITS));
        let here = match &person.follows_for {
            None => String::new(),
            Some(Reason::Bond) => ", here for your sake".to_string(),
            Some(Reason::Renown) => ", here for your name".to_string(),
            Some(Reason::Wage) => ", here for a wage".to_string(),
            Some(Reason::OwnRoad { to }) => match self.find_place(to) {
                Some(to) => format!(", bound for {}", self.place_name(to)),
                None => ", on a road of their own".to_string(),
            },
            Some(Reason::FarRoad { to: Some(to) }) => format!(", bound for {to}"),
            Some(Reason::FarRoad { to: None }) => ", on a road of their own".to_string(),
        };
        let warned = if self.has_warned(id) {
            " They have warned you."
        } else {
            ""
        };
        format!("{}{here}: {spirits} spirits.{warned}", person.name)
    }
}

/// What a night on their own stores does to the spirits of someone who came
/// for `reason`: how much they rise, and fall.
pub(crate) fn night_felt(night: Night, rough: bool, reason: &Reason) -> (u32, u32) {
    let cold = if rough { COLD } else { night.wood.cost(COLD) };
    let hardship = cold + night.shelter.cost(EXPOSURE);
    let want = night.food.cost(HUNGER) + night.water.cost(THIRST);
    // Someone who came for the player bears want longest.
    let want = match reason {
        Reason::Bond => want.div_ceil(2),
        _ => want,
    };
    match hardship + want {
        0 => (GOOD_NIGHT, 0),
        down => (0, down),
    }
}

/// A week's wage in copper.
pub(crate) fn wage_for(noncombatant: bool) -> u32 {
    week_wages(u32::from(noncombatant), u32::from(!noncombatant))
}

/// Whether this is too far from any road to go off alone.
pub(crate) fn is_far(off: crate::world::OffRoad) -> bool {
    let from = off.stepped_off.unwrap_or(off.cell);
    cells_apart(from, off.cell) >= FAR_FROM_ROAD
}

fn cells_apart(a: WorldCell, b: WorldCell) -> u32 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

/// What the player can say to whoever is asking.
fn answers_to(asking: Asking) -> &'static [Answer] {
    match asking {
        Asking { back: true, .. } => &[Answer::TakeBack, Answer::TurnAway],
        Asking { cause, .. } => match cause {
            Cause::Unpaid => &[Answer::Pay, Answer::Promise, Answer::LetGo],
            // There is nothing to change: they are where they were going.
            Cause::Arrived => &[Answer::Explain, Answer::LetGo],
            _ => &[Answer::Promise, Answer::Explain, Answer::LetGo],
        },
    }
}

impl Cause {
    /// What they say to the player over it. PLACEHOLDER words.
    pub fn words(self) -> &'static str {
        match self {
            Cause::Regard => "\"I thought better of you than this. I don't know that I can stay.\"",
            Cause::Spirits => "\"I'm worn through. I can't go on living like this.\"",
            Cause::Unpaid => "\"Seldyn has come and gone, and I've not been paid.\"",
            Cause::Quiet => "\"I came because people spoke of you. Nobody has, for a long while.\"",
            Cause::Shame => "\"I heard what they are saying you did. I can't put my name by it.\"",
            Cause::Defeats => "\"We lose, and we lose again. I didn't come for that.\"",
            Cause::Arrived => "\"This is where I was going. I should stop here.\"",
            Cause::TurnedBack => "\"This isn't my road any more. I have somewhere to be.\"",
        }
    }

    /// Why they were gone in the morning. PLACEHOLDER words.
    pub(crate) fn gone_words(self) -> &'static str {
        match self {
            Cause::Regard => "They no longer thought well enough of you to stay.",
            Cause::Spirits => "The life had worn them out.",
            Cause::Unpaid => "They were not paid.",
            Cause::Quiet | Cause::Shame | Cause::Defeats => {
                "Your name was no longer one to follow."
            }
            Cause::Arrived | Cause::TurnedBack => "Their road was not yours any more.",
        }
    }
}

/// What someone says who would come back. PLACEHOLDER words.
fn back_words(cause: Cause) -> &'static str {
    match cause {
        Cause::Unpaid => "\"I hear you have coin again. Pay me what I'm owed and I'm yours.\"",
        Cause::Spirits => "\"You look better fed. I'd come along again, if you'll have me.\"",
        _ => "\"I've heard what you've done since. I was wrong to go.\"",
    }
}
