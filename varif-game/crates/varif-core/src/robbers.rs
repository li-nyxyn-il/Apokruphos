//! Robbers on the road (Death and Capture design, step S5; approved,
//! Casimir, 22 Dec 2026).
//!
//! A road's `encounter_chance` still says whether something turns up on a
//! day. A share of those days it is robbers and not animals, so the two can
//! never come together: more of them after dark, and where a road crosses
//! from one region into another. They keep to the roads.
//!
//! They ask before they strike ([`Holdup`]): pay what they ask, give up
//! everything they want, or fight. Nothing else happens until the player
//! answers ([`RobberChoice`]), and an empty purse can always give in. In a
//! fight they go by the bandits' defeat table.
//!
//! A band is made of people like any other, so one that got away with the
//! party's goods has them when it is met again. Each road has one
//! ([`Band`]). Beaten, it stays away for [`Robbers::beaten_days`], and then
//! those who lived come back with others in place of the dead.
//!
//! Every draw is from the game seed, the day and the road, in its own
//! domain, never from the world's running random stream. The numbers and
//! names are in `data/encounters/robbers.ron`.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::captivity::{CaptiveOption, CaptivePage};
use crate::character::{Akstada, Blood, Heritage, NewCharacter, Sex, Tongue};
use crate::combat::{Fate, FightCause, Outcome, Side, FOES};
use crate::rng::{derive, roll_chance, roll_range, DOMAIN_ROBBERS};
use crate::text::{coins_text, person_name};
use crate::world::Person;
use crate::{
    Character, Command, CommandError, Date, Event, FactionId, Item, ItemType, PersonId, PlaceId,
    Role, Schedule, TravelMode, World,
};

/// How little a robber thinks of the player. PLACEHOLDER.
const ATTITUDE: u32 = 20;

/// Draw fields under [`DOMAIN_ROBBERS`]. Never renumber.
const DRAW_SHARE: u64 = 1;
const DRAW_SIZE: u64 = 2;
const DRAW_PERSON: u64 = 3;

/// `data/encounters/robbers.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Robbers {
    /// Of the days when something turns up on a road, how many out of 100
    /// it is robbers.
    pub share: u32,
    /// The dark hours, from and to, over midnight.
    pub night: (u8, u8),
    pub night_times: u32,
    /// On a road between two regions.
    pub border_times: u32,
    pub group: (u32, u32),
    pub levels: (u32, u32),
    pub ages: (u32, u32),
    pub toll_percent: u32,
    /// In copper.
    pub toll_least: u32,
    pub beaten_days: u32,
    pub paid_days: u32,
    pub names: Vec<RobberNames>,
}

/// Who the robbers of a region are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RobberNames {
    pub region: String,
    pub heritage: Heritage,
    pub tongue: Tongue,
    pub names: Vec<String>,
}

impl Robbers {
    /// What is wrong with the file, if anything.
    pub fn problem(&self) -> Option<&'static str> {
        let ordered = |(least, most): (u32, u32)| least > 0 && least <= most;
        if self.share > 100 || self.toll_percent > 100 {
            return Some("a share is more than 100");
        }
        if !ordered(self.group) || !ordered(self.levels) || !ordered(self.ages) {
            return Some("a range is empty or runs backwards");
        }
        if self.ages.0 < 18 {
            return Some("a robber is under 18");
        }
        if self.names.is_empty() || self.names.iter().any(|n| n.names.is_empty()) {
            return Some("there are no names to draw from");
        }
        None
    }

    fn is_dark(&self, hour: u32) -> bool {
        let (from, to) = (u32::from(self.night.0), u32::from(self.night.1));
        if from <= to {
            (from..to).contains(&hour)
        } else {
            hour >= from || hour < to
        }
    }
}

/// Reads and checks the built-in file.
pub fn parse_robbers() -> Result<Robbers, String> {
    let text = include_str!("../../../data/encounters/robbers.ron");
    let robbers: Robbers =
        ron::from_str(text).map_err(|e| format!("data/encounters/robbers.ron: {e}"))?;
    match robbers.problem() {
        Some(problem) => Err(format!("data/encounters/robbers.ron: {problem}")),
        None => Ok(robbers),
    }
}

/// The robbers of `data/encounters/robbers.ron`.
pub fn robbers() -> &'static Robbers {
    static ROBBERS: OnceLock<Robbers> = OnceLock::new();
    ROBBERS.get_or_init(|| parse_robbers().expect("robbers.ron is checked by the tests"))
}

/// The robbers of one road.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Band {
    /// The road's two ends, the lower id first.
    pub road: (PlaceId, PlaceId),
    pub people: Vec<PersonId>,
    /// The first day they may be met again.
    pub back_on: Date,
}

/// Robbers have stopped the party on a road.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holdup {
    /// The robbers, the one who speaks first.
    pub people: Vec<PersonId>,
    pub road: (PlaceId, PlaceId),
    /// What they ask, in copper. 0 when the party has no coins.
    pub toll: u32,
    /// True once the party fights them.
    #[serde(default)]
    pub fighting: bool,
}

/// The player's answer to robbers ([`Command::AnswerRobbers`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RobberChoice {
    /// Pay what they ask.
    Pay,
    /// Let them take every coin and all the trade goods, as after a lost
    /// fight.
    GiveIn,
    Fight,
}

fn ordered(a: PlaceId, b: PlaceId) -> (PlaceId, PlaceId) {
    (a.min(b), a.max(b))
}

impl World {
    fn robber_draw(&self, road: (PlaceId, PlaceId), fields: &[u64]) -> u64 {
        let epoch = Date {
            year: 0,
            day_of_year: 0,
        };
        let day = u64::from(self.date.days_since(epoch));
        let key = [day, u64::from(road.0 .0), u64::from(road.1 .0)];
        derive(
            self.game_seed(),
            DOMAIN_ROBBERS,
            &[&key[..], fields].concat(),
        )
    }

    /// How many out of 100 of the encounters on this road, at this hour, are
    /// with robbers.
    pub fn robber_share(&self, from: PlaceId, to: PlaceId) -> u32 {
        self.robber_share_at(from, to, self.hour)
    }

    fn robber_share_at(&self, from: PlaceId, to: PlaceId, hour: u32) -> u32 {
        let rules = robbers();
        let region = |id| self.place(id).map(|place| place.region.clone());
        let mut share = rules.share;
        if rules.is_dark(hour) {
            share = share.saturating_mul(rules.night_times);
        }
        if region(from) != region(to) {
            share = share.saturating_mul(rules.border_times);
        }
        share.min(100)
    }

    /// Whether what turned up on the road from `from` to `to` today is
    /// robbers, who then stop the party. Nothing when it is animals.
    pub(crate) fn robbers_turn_up(&mut self, from: PlaceId, to: PlaceId) -> Option<Vec<Event>> {
        if !self.robbers_wait(from, to, self.hour) {
            return None;
        }
        self.hold_up(from, to)
    }

    /// Whether, if something turns up on the road from `from` to `to` today
    /// at `hour`, it is robbers.
    pub(crate) fn robbers_wait(&self, from: PlaceId, to: PlaceId, hour: u32) -> bool {
        // ASSUMPTION: they keep to the roads, leave caravans and their guards alone,
        // and do not rob their own.
        if self.journey.is_none() || self.ride.is_some() || self.player_is_a_bandit() {
            return false;
        }
        let road = ordered(from, to);
        let quiet = |band: &Band| band.road == road && self.date < band.back_on;
        let share = self.robber_share_at(from, to, hour);
        !self.bands.iter().any(quiet) && roll_chance(self.robber_draw(road, &[DRAW_SHARE]), share)
    }

    fn player_is_a_bandit(&self) -> bool {
        let sheet = self.player().and_then(|player| player.sheet.as_ref());
        sheet.is_some_and(|sheet| {
            sheet.primary == FactionId::BANDIT || sheet.secondary.contains(&FactionId::BANDIT)
        })
    }

    /// The robbers of this road stop the party. `None` in a world with no
    /// bandits.
    pub(crate) fn hold_up(&mut self, from: PlaceId, to: PlaceId) -> Option<Vec<Event>> {
        self.faction(&FactionId::BANDIT)?;
        let road = ordered(from, to);
        let people = self.gather_band(road)?;
        let by = *people.first()?;
        let rules = robbers();
        let purse = self.party_purse();
        let share = u64::from(purse) * u64::from(rules.toll_percent) / 100;
        let toll = (share as u32).max(rules.toll_least).min(purse);
        let count = people.len() as u32;
        self.holdup = Some(Holdup {
            people,
            road,
            toll,
            fighting: false,
        });
        self.conversation = None;
        self.conversation_node = None;
        self.conversation_hub = None;
        Some(vec![Event::StoppedByRobbers { by, count, toll }])
    }

    /// The band of a road, as many as today's draw: those who are left of
    /// it, rested, and new ones for the rest.
    fn gather_band(&mut self, road: (PlaceId, PlaceId)) -> Option<Vec<PersonId>> {
        let rules = robbers();
        let size = roll_range(
            self.robber_draw(road, &[DRAW_SIZE]),
            rules.group.0,
            rules.group.1,
        ) as usize;
        let old = self.bands.iter().position(|band| band.road == road);
        let mut people: Vec<PersonId> = old
            .map(|i| self.bands[i].people.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|id| {
                self.person(*id).is_some_and(|person| {
                    let still_one = |sheet: &Character| sheet.primary == FactionId::BANDIT;
                    let free = !person.in_party && person.captive.is_none();
                    !person.dead && free && person.sheet.as_ref().is_some_and(still_one)
                })
            })
            .collect();
        for id in &people {
            if let Some(sheet) = self.people[id.index()].sheet.as_mut() {
                sheet.rest_fully();
            }
        }
        while people.len() < size {
            people.push(self.new_robber(road, people.len() as u64)?);
        }
        let band = Band {
            road,
            people: people.clone(),
            back_on: self.date,
        };
        match old {
            Some(i) => self.bands[i] = band,
            None => self.bands.push(band),
        }
        Some(people)
    }

    /// Someone new, added to the world's people.
    fn new_robber(&mut self, road: (PlaceId, PlaceId), nth: u64) -> Option<PersonId> {
        let rules = robbers();
        let draw = |field: u64| self.robber_draw(road, &[DRAW_PERSON, nth, field]);
        let region = self.place(road.0)?.region.as_ref();
        let from = rules
            .names
            .iter()
            .find(|names| region.is_some_and(|r| r.key() == names.region));
        let from = from.or(rules.names.first())?;
        let sex = if draw(1) % 2 == 0 {
            Sex::Female
        } else {
            Sex::Male
        };
        let name = &from.names[(draw(2) % from.names.len() as u64) as usize];
        let mut sheet = Character::new(NewCharacter {
            role: Role::Npc {
                follower: false,
                attitude: ATTITUDE,
            },
            age: roll_range(draw(3), rules.ages.0, rules.ages.1),
            sex: Some(sex),
            blood: Blood::Red,
            heritage: from.heritage,
            akstada: Akstada::ALL[(draw(4) % Akstada::ALL.len() as u64) as usize],
            tongues: vec![from.tongue],
            background: "Robs travellers".to_string(),
            primary: FactionId::BANDIT,
            secondary: Vec::new(),
        })
        .ok()?;
        sheet.level = roll_range(draw(5), rules.levels.0, rules.levels.1);
        let id = PersonId(self.people.len() as u32);
        self.people.push(Person {
            key: format!("robber-{}", id.0),
            name: name.clone(),
            title: "Robber".to_string(),
            at: road.0,
            in_party: false,
            at_camp: false,
            stays_back: false,
            camp_job: None,
            noncombatant: false,
            recruitable: false,
            site: None,
            sheet: Some(sheet),
            dialogue: Vec::new(),
            schedule: Schedule::default(),
            tree: None,
            sprites: Vec::new(),
            dismissed: false,
            before_joining: None,
            stay: None,
            homeward: None,
            travel_mode: TravelMode::OnFoot,
            dead: false,
            died_on: None,
            out_of_sight: true,
            met: false,
            captive: None,
            renowned: false,
            slaver: false,
            sold: None,
            leaving: false,
            follows_for: None,
            cares: Vec::new(),
            forgets: Vec::new(),
            shunned_by: Vec::new(),
            service: None,
            left: None,
            topics: Vec::new(),
        });
        Some(id)
    }

    /// Whether robbers wait for an answer.
    pub fn is_held_up(&self) -> bool {
        self.holdup.as_ref().is_some_and(|holdup| !holdup.fighting)
    }

    /// Whether somebody bars the way and nothing else happens until they
    /// have an answer: the guards at a gate, robbers, or one of the company
    /// ([`World::who_asks`]).
    pub fn is_barred(&self) -> bool {
        self.is_stopped() || self.is_held_up() || self.who_asks().is_some()
    }

    /// See [`Command::AnswerRobbers`].
    pub(crate) fn answer_robbers(
        &mut self,
        choice: RobberChoice,
    ) -> Result<Vec<Event>, CommandError> {
        let holdup = self.holdup.clone().filter(|_| self.is_held_up());
        let holdup = holdup.ok_or(CommandError::NotStopped)?;
        let by = holdup.people[0];
        match choice {
            RobberChoice::Pay => {
                let copper = holdup.toll;
                if copper == 0 {
                    return Err(CommandError::CannotAfford);
                }
                let (paid, spent) = self.party_pays(copper);
                if !paid {
                    return Err(CommandError::CannotAfford);
                }
                if let Some(sheet) = self.people[by.index()].sheet.as_mut() {
                    sheet.carry(Item::supply(ItemType::Copper, copper));
                }
                let mut events = vec![Event::RobbersPaid { by, copper }];
                events.extend(spent);
                self.robbers_leave(robbers().paid_days);
                Ok(events)
            }
            RobberChoice::GiveIn => {
                let mut events = Vec::new();
                for person in self.party_members() {
                    events.extend(self.apply_fate(person, Fate::Rob, Some(by), FOES));
                }
                self.robbers_leave(robbers().paid_days);
                Ok(events)
            }
            RobberChoice::Fight => {
                let cause = FightCause::Robbers { person: by };
                let events = self.begin_fight(cause, &holdup.people)?;
                if let Some(holdup) = self.holdup.as_mut() {
                    holdup.fighting = true;
                }
                Ok(events)
            }
        }
    }

    /// The robbers go, and the road is quiet for `days`.
    fn robbers_leave(&mut self, days: u32) {
        let Some(holdup) = self.holdup.take() else {
            return;
        };
        let back_on = self.date.plus_days(days);
        let band = self.bands.iter_mut().find(|b| b.road == holdup.road);
        if let Some(band) = band {
            band.back_on = back_on;
        }
    }

    /// A fight has ended. Robbers who were beaten, or ran, stay away longer
    /// than those who got what they wanted.
    pub(crate) fn robbers_fight_over(&mut self, outcome: &Outcome) {
        if self.holdup.as_ref().is_some_and(|holdup| holdup.fighting) {
            let rules = robbers();
            self.robbers_leave(match outcome {
                Outcome::Won(Side::PARTY) => rules.beaten_days,
                _ => rules.paid_days,
            });
        }
    }

    /// Lets go of a holdup the party is no longer in: the dev menu moved it.
    pub(crate) fn settle_holdup(&mut self) {
        let over = match &self.holdup {
            Some(holdup) if holdup.fighting => self.fight.is_none(),
            Some(holdup) => self
                .journey
                .is_none_or(|journey| ordered(journey.from, journey.to) != holdup.road),
            None => false,
        };
        if over {
            self.holdup = None;
        }
    }

    /// What the screen shows while robbers wait for an answer.
    pub fn holdup_page(&self) -> Option<CaptivePage> {
        let holdup = self.holdup.as_ref().filter(|_| self.is_held_up())?;
        let by = person_name(self, *holdup.people.first()?);
        let others = match holdup.people.len() {
            0 | 1 => format!("{by} steps into the road."),
            2 => format!("{by} steps into the road, and one more behind you."),
            n => format!("{by} steps into the road, and {} more around you.", n - 1),
        };
        let asks = match holdup.toll {
            0 => "You have no coins to buy them off with.".to_string(),
            toll => format!("They want {} to let you by.", coins_text(toll)),
        };
        let option = |label: String, choice, why_not: Option<&str>| CaptiveOption {
            label,
            command: Command::AnswerRobbers(choice),
            why_not: why_not.map(str::to_string),
        };
        let mut choices = Vec::new();
        if holdup.toll > 0 {
            choices.push(option(
                format!("Pay them ({})", coins_text(holdup.toll)),
                RobberChoice::Pay,
                None,
            ));
        }
        choices.push(option(
            "Let them take your coins and trade goods".to_string(),
            RobberChoice::GiveIn,
            None,
        ));
        choices.push(option("Fight".to_string(), RobberChoice::Fight, None));
        Some(CaptivePage {
            title: "Robbers on the road".to_string(),
            lines: vec![others, asks],
            choices,
        })
    }
}
