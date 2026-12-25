//! Bands: any number of unnamed people under a captain (Companions and the
//! Camp, step T13).
//!
//! A [`Band`] is a count of hands and of fighters, with one captain, one
//! reason to follow and one measure of spirits. Nobody in it is a
//! [`crate::world::Person`], so four hired guards and four hundred cost the
//! game the same. They eat, sleep, sit at the fires and are paid as numbers
//! ([`World::company`], [`World::mouths`], [`World::wages`]).
//!
//! - **The captain** is one of the company, whom the player knows. When they
//!   die or leave, whoever thinks best of the player takes the band on, if it
//!   is in good enough spirits to have them. Otherwise it goes too.
//! - **Hiring** is done at an inn, where a few are looking for work each
//!   week.
//! - **Leaving.** A band that goes unpaid, or whose spirits give way, says so
//!   through its captain. If it isn't mended in time a quarter of it is gone
//!   each morning, until it is.
//! - They don't go with the player into places, and don't fight beside them:
//!   they stay with the company, and keep the watch by their own fires.
//!
//! Every number and every word here is a PLACEHOLDER.

use crate::calendar::{Date, DAYS_PER_WEEK};
use crate::captivity::CaptiveOption;
use crate::command::{Command, CommandError, Event};
use crate::ids::{PersonId, PlaceId};
use crate::provisions::Night;
use crate::staying::{week_wages, Cause, Reason, FIRST_SPIRITS, LOW_SPIRITS, MAX_SPIRITS};
use crate::text::{coins_text, person_name};
use crate::world::{SiteKind, World};
use serde::{Deserialize, Serialize};

/// How many hands, and how many fighters, look for work at an inn in a week.
pub const LOOKING_FOR_WORK: u32 = 4;
/// Spirits at which a band takes a new captain, when it loses its own.
pub const TAKES_A_CAPTAIN: u32 = 50;
/// How long a band waits for what it warned of to be mended.
pub const BAND_WAITS_DAYS: u32 = 5;
/// One in this many goes each morning after that, rounded up.
const GONE_EACH_MORNING: u32 = 4;

/// Unnamed people who follow the player under a captain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Band {
    /// The companion they answer to.
    pub captain: PersonId,
    /// Those who don't fight.
    pub hands: u32,
    pub fighters: u32,
    pub follows_for: Reason,
    pub spirits: u32,
    /// The day up to which `owed` is reckoned.
    pub reckoned: Date,
    /// What they had earned by then and not been paid, in days of a week's
    /// wage, so that nothing is lost in the reckoning.
    #[serde(default)]
    owed_days: u64,
    /// A payday was missed, and not made good since.
    #[serde(default)]
    pub unpaid: bool,
    /// The day they said what was wrong.
    #[serde(default)]
    pub warned: Option<Date>,
    /// With the camp the player left standing.
    #[serde(default)]
    pub at_camp: bool,
}

/// Those lately hired at an inn, who are not there to be hired again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hiring {
    pub at: PlaceId,
    pub on: Date,
    pub hands: u32,
    pub fighters: u32,
}

/// What has come of a band that had enough.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BandNews {
    pub captain: PersonId,
    /// How many are gone. None have when they only said what was wrong.
    pub gone: u32,
    pub left: u32,
    /// What it was over. `None` when their captain was gone.
    pub cause: Option<Cause>,
}

impl Band {
    pub fn new(captain: PersonId, hands: u32, fighters: u32, from: Date) -> Band {
        Band {
            captain,
            hands,
            fighters,
            follows_for: Reason::Wage,
            spirits: FIRST_SPIRITS,
            reckoned: from,
            owed_days: 0,
            unpaid: false,
            warned: None,
            at_camp: false,
        }
    }

    pub fn people(&self) -> u32 {
        self.hands.saturating_add(self.fighters)
    }

    /// What it is paid a week, in copper.
    pub fn wages(&self) -> u32 {
        match self.follows_for {
            Reason::Wage => week_wages(self.hands, self.fighters),
            _ => 0,
        }
    }

    /// What it has earned by `on` and not been paid, in copper.
    pub fn owed(&self, on: Date) -> u32 {
        let since = u64::from(self.wages()) * u64::from(on.days_since(self.reckoned));
        ((self.owed_days + since) / u64::from(DAYS_PER_WEEK)) as u32
    }

    /// Counts up what it is owed to `on`, before its number changes.
    fn reckon(&mut self, on: Date) {
        self.owed_days += u64::from(self.wages()) * u64::from(on.days_since(self.reckoned));
        self.reckoned = on;
    }

    fn feel(&mut self, up: u32, down: u32) {
        let spirits = (self.spirits + up).saturating_sub(down);
        self.spirits = spirits.min(MAX_SPIRITS);
    }

    /// What would make it leave now.
    pub fn why_leave(&self) -> Option<Cause> {
        let worn = self.spirits < LOW_SPIRITS;
        (self.unpaid.then_some(Cause::Unpaid)).or(worn.then_some(Cause::Spirits))
    }

    /// Takes `other` in. Each brings its spirits and what it is owed.
    fn take_in(&mut self, mut other: Band, on: Date) {
        self.reckon(on);
        other.reckon(on);
        let (ours, theirs) = (u64::from(self.people()), u64::from(other.people()));
        let spirits = u64::from(self.spirits) * ours + u64::from(other.spirits) * theirs;
        self.spirits = (spirits / (ours + theirs).max(1)) as u32;
        self.hands = self.hands.saturating_add(other.hands);
        self.fighters = self.fighters.saturating_add(other.fighters);
        self.owed_days += other.owed_days;
        self.unpaid |= other.unpaid;
        self.warned = self.warned.or(other.warned);
    }

    /// `people` of it go, as evenly from both kinds as can be, and with them
    /// what they were owed.
    fn lose(&mut self, people: u32, on: Date) {
        self.reckon(on);
        let all = self.people();
        let left = all.saturating_sub(people);
        let share = |of: u64| of * u64::from(left) / u64::from(all.max(1));
        self.owed_days = share(self.owed_days);
        self.hands = (share(u64::from(self.hands)) as u32).min(left);
        self.fighters = left - self.hands;
    }

    /// "4 hired hands and 2 hired guards".
    pub fn words(&self) -> String {
        hired_words(self.hands, self.fighters)
    }
}

pub(crate) fn hired_words(hands: u32, fighters: u32) -> String {
    let counted = |count: u32, one: &str| match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        many => Some(format!("{many} {one}s")),
    };
    let kinds = [
        counted(hands, "hired hand"),
        counted(fighters, "hired guard"),
    ];
    let kinds: Vec<String> = kinds.into_iter().flatten().collect();
    kinds.join(" and ")
}

impl World {
    /// How many are in bands, with the player or in the camp left standing.
    pub fn banded(&self, at_camp: bool) -> u32 {
        let there = self
            .hired_bands
            .iter()
            .filter(|band| band.at_camp == at_camp);
        there.fold(0, |sum, band| sum.saturating_add(band.people()))
    }

    /// Puts `band` under its captain, with whoever is already.
    fn enlist(&mut self, mut band: Band) {
        let captain = band.captain;
        let today = self.date;
        band.at_camp = self.people[captain.index()].at_camp;
        // Those already under them may be in the camp while they are not.
        match self.hired_bands.iter_mut().find(|b| b.captain == captain) {
            Some(theirs) => {
                let at_camp = theirs.at_camp;
                theirs.take_in(band, today);
                theirs.at_camp = at_camp;
            }
            None => self.hired_bands.push(band),
        }
    }

    fn may_lead(&self, captain: PersonId) -> Result<(), CommandError> {
        let person = self
            .person(captain)
            .ok_or(CommandError::UnknownPerson(captain))?;
        if person.is_player() || person.dead || !person.is_of_company() {
            return Err(CommandError::NotFollowing);
        }
        Ok(())
    }

    /// The hands and fighters looking for work where the party is, at an inn.
    pub fn for_hire(&self) -> Option<(u32, u32)> {
        if self.away() || self.is_held() {
            return None;
        }
        let site = self.place(self.party_at)?.site(self.party_site?)?;
        if site.kind != SiteKind::Inn {
            return None;
        }
        let lately = self.hirings.iter().filter(|hiring| {
            hiring.at == self.party_at && self.date.days_since(hiring.on) < DAYS_PER_WEEK
        });
        let (hands, fighters) = lately.fold((0, 0), |(hands, fighters), hiring| {
            (hands + hiring.hands, fighters + hiring.fighters)
        });
        let left = |taken| LOOKING_FOR_WORK.saturating_sub(taken);
        Some((left(hands), left(fighters)))
    }

    /// See [`Command::Hire`].
    pub(crate) fn hire(
        &mut self,
        captain: PersonId,
        hands: u32,
        fighters: u32,
    ) -> Result<Vec<Event>, CommandError> {
        self.may_lead(captain)?;
        let (free_hands, free_fighters) = self.for_hire().ok_or(CommandError::NobodyToHire)?;
        if hands > free_hands || fighters > free_fighters || hands + fighters == 0 {
            return Err(CommandError::NobodyToHire);
        }
        if !self.company_here().contains(&captain) {
            return Err(CommandError::NotInParty(captain));
        }
        // One lot of people can't be led in two places.
        if self
            .hired_bands
            .iter()
            .any(|b| b.captain == captain && b.at_camp)
        {
            return Err(CommandError::BandElsewhere);
        }
        let on = self.date;
        self.hirings
            .retain(|hiring| on.days_since(hiring.on) < DAYS_PER_WEEK);
        self.hirings.push(Hiring {
            at: self.party_at,
            on,
            hands,
            fighters,
        });
        self.enlist(Band::new(captain, hands, fighters, on));
        Ok(vec![Event::Hired {
            captain,
            hands,
            fighters,
        }])
    }

    /// See [`Command::LetBandGo`].
    pub(crate) fn let_band_go(&mut self, captain: PersonId) -> Result<Vec<Event>, CommandError> {
        let at = self.band_under(captain)?;
        if !self.can_part() {
            return Err(CommandError::CannotPart);
        }
        // They are paid for the days since the last payday, if there is coin.
        let owed = self.hired_bands[at].owed(self.date);
        let (_, spent) = self.party_pays(owed);
        let band = self.hired_bands.remove(at);
        let mut events = vec![Event::BandLetGo {
            captain,
            people: band.people(),
        }];
        events.extend(spent);
        Ok(events)
    }

    /// See [`Command::HandBandOver`].
    pub(crate) fn hand_band_over(
        &mut self,
        from: PersonId,
        to: PersonId,
    ) -> Result<Vec<Event>, CommandError> {
        let at = self.band_under(from)?;
        self.may_lead(to)?;
        if from == to {
            return Err(CommandError::NotFollowing);
        }
        let there = self.hired_bands[at].at_camp;
        if (self.hired_bands.iter()).any(|b| b.captain == to && b.at_camp != there) {
            return Err(CommandError::BandElsewhere);
        }
        Ok(vec![self.pass_on(at, to)])
    }

    fn band_under(&self, captain: PersonId) -> Result<usize, CommandError> {
        let mut bands = self.hired_bands.iter();
        let at = bands.position(|band| band.captain == captain);
        at.ok_or(CommandError::NoBand)
    }

    /// The band at `at` answers to `to` from now on.
    fn pass_on(&mut self, at: usize, to: PersonId) -> Event {
        let mut band = self.hired_bands.remove(at);
        let people = band.people();
        let there = band.at_camp;
        band.captain = to;
        match self.hired_bands.iter_mut().find(|b| b.captain == to) {
            Some(theirs) => theirs.take_in(band, self.date),
            None => self.hired_bands.push(Band {
                at_camp: there,
                ..band
            }),
        }
        Event::BandHandedOver { to, people }
    }

    /// Finds a new captain for each band whose own is dead or gone, or lets
    /// it go. Every command and every move of the clock ends here.
    pub(crate) fn settle_bands(&mut self, events: &mut Vec<Event>) {
        while let Some(at) =
            (self.hired_bands.iter()).position(|band| self.may_lead(band.captain).is_err())
        {
            let band = &self.hired_bands[at];
            let (there, spirits) = (band.at_camp, band.spirits);
            let next = self.next_captain(there);
            events.push(match next.filter(|_| spirits >= TAKES_A_CAPTAIN) {
                Some(to) => self.pass_on(at, to),
                None => {
                    let band = self.hired_bands.remove(at);
                    Event::BandLeaves(BandNews {
                        captain: band.captain,
                        gone: band.people(),
                        left: 0,
                        cause: None,
                    })
                }
            });
        }
    }

    /// Whoever of those there thinks best of the player, or of the rest of
    /// the company when nobody is. Never one whose own band is elsewhere.
    fn next_captain(&self, at_camp: bool) -> Option<PersonId> {
        let mut company = self.whole_company();
        company.retain(|id| {
            let mut bands = self.hired_bands.iter();
            self.may_lead(*id).is_ok()
                && !bands.any(|band| band.captain == *id && band.at_camp != at_camp)
        });
        let ranked = |id: &PersonId| {
            let person = &self.people[id.index()];
            let regard = person.sheet.as_ref().and_then(|s| s.role.attitude());
            (person.at_camp == at_camp, regard, std::cmp::Reverse(*id))
        };
        company.into_iter().max_by_key(ranked)
    }

    /// Moves the spirits of every band there.
    pub(crate) fn bands_feel(&mut self, at_camp: bool, up: u32, down: u32) {
        for band in self.hired_bands.iter_mut().filter(|b| b.at_camp == at_camp) {
            band.feel(up, down);
        }
    }

    /// What a night on the company's stores does to its bands.
    pub(crate) fn bands_feel_night(&mut self, at_camp: bool, night: Night, rough: bool) {
        for band in self.hired_bands.iter_mut().filter(|b| b.at_camp == at_camp) {
            let (up, down) = crate::staying::night_felt(night, rough, &band.follows_for);
            band.feel(up, down);
        }
    }

    /// Pays each band what it is owed, all or nothing. Adds to the people
    /// paid and the copper it took, and to those who could not be.
    pub(crate) fn pay_bands(
        &mut self,
        paid: &mut (u32, u32),
        missed: &mut (u32, u32),
        events: &mut Vec<Event>,
    ) {
        for at in 0..self.hired_bands.len() {
            let (owed, people) = (
                self.hired_bands[at].owed(self.date),
                self.hired_bands[at].people(),
            );
            if self.hired_bands[at].at_camp || owed == 0 {
                continue;
            }
            let (could, spent) = self.party_pays(owed);
            let today = self.date;
            let band = &mut self.hired_bands[at];
            let sum = if could {
                events.extend(spent);
                band.reckon(today);
                band.owed_days %= u64::from(DAYS_PER_WEEK);
                band.unpaid = false;
                &mut *paid
            } else {
                band.miss_wages();
                &mut *missed
            };
            sum.0 += people;
            sum.1 = sum.1.saturating_add(owed);
        }
    }

    /// A second payday passed the camp by.
    pub(crate) fn camp_bands_miss_wages(&mut self) {
        let today = self.date;
        for band in self.hired_bands.iter_mut().filter(|band| band.at_camp) {
            if band.owed(today) > 0 {
                band.miss_wages();
            }
        }
    }

    /// The morning of the bands there: what they say, and who is gone.
    pub(crate) fn band_partings(&mut self, at_camp: bool) -> Vec<BandNews> {
        let today = self.date;
        let mut news = Vec::new();
        for band in self.hired_bands.iter_mut().filter(|b| b.at_camp == at_camp) {
            let Some(cause) = band.why_leave() else {
                band.warned = None;
                continue;
            };
            let gone = match band.warned {
                None => {
                    band.warned = Some(today);
                    0
                }
                Some(on) if today.days_since(on) < BAND_WAITS_DAYS => continue,
                Some(_) => band.people().div_ceil(GONE_EACH_MORNING),
            };
            if gone > 0 {
                band.lose(gone, today);
            }
            news.push(BandNews {
                captain: band.captain,
                gone,
                left: band.people(),
                cause: Some(cause),
            });
        }
        self.hired_bands.retain(|band| band.people() > 0);
        news
    }

    /// See [`crate::DebugCommand::SetBand`].
    pub(crate) fn set_band(
        &mut self,
        captain: PersonId,
        hands: u32,
        fighters: u32,
    ) -> Result<(), CommandError> {
        self.may_lead(captain)?;
        self.hired_bands.retain(|band| band.captain != captain);
        if hands.saturating_add(fighters) > 0 {
            self.enlist(Band::new(captain, hands, fighters, self.date));
        }
        Ok(())
    }

    /// How the bands are, for the company's page.
    pub(crate) fn band_lines(&self) -> Vec<String> {
        let told = self.hired_bands.iter().map(|band| {
            let captain = person_name(self, band.captain);
            let spirits = crate::staying::spirits_word(band.spirits);
            let there = if band.at_camp { ", at your camp" } else { "" };
            let warned = if band.warned.is_some() {
                " They have warned you."
            } else {
                ""
            };
            format!(
                "{} under {captain}{there}: {spirits} spirits.{warned}",
                band.words()
            )
        });
        let mut lines: Vec<String> = told.collect();
        if let Some((hands, fighters)) = self.for_hire().filter(|_| !self.no_captain()) {
            lines.push(match hands + fighters {
                0 => "Nobody else here is looking for work this week.".to_string(),
                _ => format!(
                    "Looking for work here: {}. A hand asks {} a week, and a guard {}.",
                    hired_words(hands, fighters).replace("hired ", ""),
                    coins_text(week_wages(1, 0)),
                    coins_text(week_wages(0, 1)),
                ),
            });
        }
        lines
    }

    fn no_captain(&self) -> bool {
        self.next_captain(false).is_none()
    }

    /// What can be done about the bands: hire, hand over, and let go.
    pub(crate) fn band_choices(&self) -> Vec<CaptiveOption> {
        let option = |label: String, command| CaptiveOption {
            label,
            command,
            why_not: None,
        };
        let mut choices = Vec::new();
        let here = self.company_here();
        let leads = self.hired_bands.iter().filter(|band| !band.at_camp);
        let mut leads = leads
            .map(|band| band.captain)
            .filter(|id| here.contains(id));
        let captain = leads.next().or_else(|| {
            let next = self.next_captain(false);
            next.filter(|id| here.contains(id))
        });
        if let (Some(captain), Some((hands, fighters))) = (captain, self.for_hire()) {
            let name = person_name(self, captain);
            let mut offer = |label: String, hands: u32, fighters: u32| {
                choices.push(option(
                    label,
                    Command::Hire {
                        captain,
                        hands,
                        fighters,
                    },
                ));
            };
            if hands > 0 {
                offer(format!("Hire a hand, under {name}"), 1, 0);
            }
            if fighters > 0 {
                offer(format!("Hire a guard, under {name}"), 0, 1);
            }
            if fighters > 1 {
                offer(
                    format!("Hire all {fighters} guards, under {name}"),
                    0,
                    fighters,
                );
            }
        }
        for band in &self.hired_bands {
            let captain = band.captain;
            let name = person_name(self, captain);
            let others = self.whole_company().into_iter().filter(|id| {
                let elsewhere = |b: &Band| b.captain == *id && b.at_camp != band.at_camp;
                *id != captain && !self.hired_bands.iter().any(elsewhere)
            });
            choices.extend(others.map(|to| {
                let label = format!(
                    "Put {} over {name}'s {}",
                    person_name(self, to),
                    band.words()
                );
                option(label, Command::HandBandOver { from: captain, to })
            }));
            choices.push(CaptiveOption {
                why_not: (!self.can_part()).then(|| CommandError::CannotPart.to_string()),
                ..option(
                    format!("Let {name}'s {} go", band.words()),
                    Command::LetBandGo { captain },
                )
            });
        }
        choices
    }
}

impl Band {
    fn miss_wages(&mut self) {
        self.unpaid = true;
        self.feel(0, crate::staying::UNPAID);
    }
}

impl BandNews {
    /// PLACEHOLDER words.
    pub(crate) fn line(&self, world: &World) -> String {
        let captain = person_name(world, self.captain);
        let Some(cause) = self.cause else {
            return match self.gone {
                1 => format!("With {captain} gone, the one who was hired goes too."),
                many => format!("With {captain} gone, the {many} who were hired go too."),
            };
        };
        let why = match cause {
            Cause::Unpaid => "They were not paid.",
            _ => "The life has worn them out.",
        };
        match (self.gone, self.left) {
            (0, _) => {
                format!("{captain} says that the hired people won't stay much longer. {why}")
            }
            (_, 0) => format!("The last of {captain}'s hired people are gone. {why}"),
            (1, left) => {
                format!("One of {captain}'s hired people is gone, and {left} are left. {why}")
            }
            (gone, left) => {
                format!("{gone} of {captain}'s hired people are gone, and {left} are left. {why}")
            }
        }
    }
}
