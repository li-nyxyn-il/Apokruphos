//! Arrest and courts (Death and Capture design, step S4; approved, Casimir,
//! 22 Dec 2026). The punishments are a stand-in.
//!
//! A town answers for the crimes done in it, or in any place of its county.
//! When its anger at the player's open ones is high enough, the guards at
//! its gate stop the party as it comes in ([`Stop`]), and nothing else
//! happens until the player answers ([`LawChoice`]): give yourself up, pay,
//! turn back or fight. A guard or a magistrate inside the town can also be
//! told, which halves the sentence, days or price.
//!
//! Days are served as a captive of the law ([`crate::captivity`]), at the
//! court, or the palace or gate of a town with none. Paying or serving
//! closes the crimes ([`CrimeStatus::Paid`]), in every faction that recorded
//! them, and with them the grievance. No price or days close the murder of
//! the head of a faction, which takes a pardon. The law holds the player for
//! it once, and lets them pass after that.
//!
//! Every number and every word here is a PLACEHOLDER but the prices and the
//! days, which are the design's.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::captivity::{CaptiveOption, CaptivePage, CaptorKind, Freedom, LONGEST_HELD_DAYS};
use crate::combat::{FightCause, Outcome, Side};
use crate::crime::{CrimeId, CrimeRecord, CrimeReport, CrimeStatus};
use crate::faction::{FactionKind, BASE_ROLE_WEIGHT};
use crate::text::{coins_text, list_text, person_name};
use crate::world::Journey;
use crate::{
    Command, CommandError, Event, FactionId, ItemType, PersonId, PlaceId, RoleId, SiteId, SiteKind,
    World,
};

/// How strongly a town must still feel the player's open crimes for its
/// guards to stop them: a fresh theft, or two trespasses. PLACEHOLDER.
pub const WANTED_AT: u32 = 4;
/// The key of the crime kind for getting away from the law.
pub const ESCAPED_THE_LAW: &str = "escape";

/// The blood price in silver and the days in a cell for each kind of crime.
/// A kind that is not here is no matter for the law. The last row is a
/// PLACEHOLDER: the design gives getting away no price.
const SENTENCES: [(&str, u32, u32); 5] = [
    ("trespass", 2, 1),
    ("theft", 4, 2),
    ("assault", 8, 4),
    // Two gold.
    ("murder", 20, 10),
    (ESCAPED_THE_LAW, 4, 2),
];

/// What the law asks for the player's open crimes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sentence {
    /// Every open record of the crimes it answers for.
    pub crimes: Vec<CrimeId>,
    pub days: u32,
    /// The blood price, in copper. `None` when one of the crimes can't be
    /// paid for.
    pub copper: Option<u32>,
}

/// The guards at a gate have stopped the party.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stop {
    /// The guard who speaks.
    pub by: PersonId,
    /// Where the party came from, to turn back to.
    pub from: PlaceId,
    #[serde(default)]
    pub stage: StopStage,
}

/// How far a [`Stop`] has come.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StopStage {
    /// They wait for an answer.
    #[default]
    Asked,
    /// The party fights them.
    Fighting,
    /// The fight is over.
    Fought { won: bool },
}

/// The player's answer to the guards at a gate ([`Command::AnswerGuards`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LawChoice {
    /// Serve the days, halved.
    GiveUp,
    /// Pay the whole price, and go in.
    Pay,
    /// Go back the way the party came.
    TurnBack,
    Fight,
}

/// One crime, which may stand in the books of several factions.
struct Deed {
    kind: String,
    victim: Option<PersonId>,
    records: Vec<CrimeId>,
    /// The victim's heaviest office, in percent.
    office: u32,
    /// How strongly it is still felt, by whoever feels it most.
    felt: u32,
    /// True for the murder of the head of a faction.
    unpardoned: bool,
}

/// Half, and never nothing of something.
fn halved(value: u32) -> u32 {
    value.div_ceil(2)
}

impl World {
    /// Whether `place` answers for what was done at `at`.
    fn has_jurisdiction(&self, place: PlaceId, at: PlaceId) -> bool {
        let county = |id| self.place(id).and_then(|place| place.county.as_ref());
        place == at || county(place).is_some_and(|own| county(at) == Some(own))
    }

    /// The player's open crimes that the law of `place` can still answer.
    fn deeds_known_at(&self, place: PlaceId) -> Vec<Deed> {
        let Some(player) = self.player_id() else {
            return Vec::new();
        };
        let mut deeds: Vec<(Deed, u64, BTreeSet<&FactionId>)> = Vec::new();
        for record in &self.crimes {
            let theirs = record.offender == player
                && record.status == CrimeStatus::Open
                && !record.served
                && SENTENCES.iter().any(|(kind, ..)| *kind == record.kind)
                && record
                    .place
                    .is_some_and(|at| self.has_jurisdiction(place, at));
            if !theirs {
                continue;
            }
            // One crime is written down by each faction once, all at a time.
            let same = deeds.last_mut().filter(|(deed, at, factions)| {
                (deed.kind.as_str(), deed.victim, *at)
                    == (record.kind.as_str(), record.victim, record.at)
                    && !factions.contains(&record.faction)
            });
            let (deed, _, factions) = match same {
                Some(same) => same,
                None => {
                    let deed = Deed {
                        kind: record.kind.clone(),
                        victim: record.victim,
                        records: Vec::new(),
                        office: BASE_ROLE_WEIGHT,
                        felt: 0,
                        unpardoned: false,
                    };
                    deeds.push((deed, record.at, BTreeSet::new()));
                    deeds.last_mut().expect("just pushed")
                }
            };
            factions.insert(&record.faction);
            deed.records.push(record.id);
            deed.office = deed.office.max(self.office_of(record));
            deed.felt = deed.felt.max(self.felt(record));
            deed.unpardoned |= record.kind == "murder" && self.was_head(record);
        }
        deeds.into_iter().map(|(deed, ..)| deed).collect()
    }

    /// The blood price of one record, by the victim's office, in copper.
    /// `None` for what is no matter for the law.
    pub(crate) fn price_of_record(&self, record: &CrimeRecord) -> Option<u32> {
        let (_, price, _) = SENTENCES.iter().find(|(kind, ..)| *kind == record.kind)?;
        let copper = price * ItemType::Silver.coin_value().unwrap_or_default();
        Some(copper.saturating_mul(self.office_of(record)).div_ceil(100))
    }

    /// What the victim's role in the faction weighs, in percent.
    fn office_of(&self, record: &CrimeRecord) -> u32 {
        let role = record.victim_role.as_ref();
        role.and_then(|role| Some(self.faction(&record.faction)?.role(role)?.weight))
            .unwrap_or(BASE_ROLE_WEIGHT)
    }

    pub(crate) fn was_head(&self, record: &CrimeRecord) -> bool {
        let faction = self.faction(&record.faction);
        faction.is_some_and(|faction| record.victim_role == Some(faction.head_role()))
    }

    /// What the law of `place` asks for everything the player has open
    /// there. `None` when it has nothing against them.
    pub fn sentence_at(&self, place: PlaceId) -> Option<Sentence> {
        let deeds = self.deeds_known_at(place);
        if deeds.is_empty() {
            return None;
        }
        let silver = ItemType::Silver.coin_value().unwrap_or_default();
        let (mut days, mut copper) = (0u32, 0u32);
        for deed in &deeds {
            let row = SENTENCES.iter().find(|(kind, ..)| *kind == deed.kind);
            let (_, price, held) = row.expect("only these are known to the law");
            let heavier = |value: u32| value.saturating_mul(deed.office).div_ceil(100);
            days = days.saturating_add(heavier(*held));
            copper = copper.saturating_add(heavier(price.saturating_mul(silver)));
        }
        Some(Sentence {
            days: days.min(LONGEST_HELD_DAYS as u32),
            copper: (!deeds.iter().any(|deed| deed.unpardoned)).then_some(copper),
            crimes: deeds.into_iter().flat_map(|deed| deed.records).collect(),
        })
    }

    /// The same, for someone who gives themselves up.
    pub fn halved_sentence_at(&self, place: PlaceId) -> Option<Sentence> {
        let full = self.sentence_at(place)?;
        Some(Sentence {
            days: halved(full.days),
            copper: full.copper.map(halved),
            crimes: full.crimes,
        })
    }

    /// Whether the guards of `place` would stop the player.
    pub fn is_wanted_at(&self, place: PlaceId) -> bool {
        let deeds = self.deeds_known_at(place);
        let anger = deeds.iter().fold(0u32, |sum, deed| sum + deed.felt);
        anger >= WANTED_AT
    }

    // ---- those who keep the law -------------------------------------------

    /// Whether the person holds `role` in a county.
    fn serves_a_county(&self, id: PersonId, role: &str) -> bool {
        let role = RoleId::new(role);
        let sheet = self.person(id).and_then(|p| p.sheet.as_ref());
        sheet.is_some_and(|sheet| {
            std::iter::once(&sheet.primary)
                .chain(&sheet.secondary)
                .any(|faction| {
                    self.faction(faction)
                        .is_some_and(|f| f.kind == FactionKind::County)
                        && self.has_role(id, faction, &role)
                })
        })
    }

    /// The county `id` is a guard or a magistrate of, while they are free to
    /// serve it.
    pub(crate) fn county_served_by(&self, id: PersonId) -> Option<FactionId> {
        let person = self.person(id).filter(|p| !p.in_party && !p.dead)?;
        let sheet = person.sheet.as_ref()?;
        let offices = [RoleId::new("guard"), RoleId::new("magistrate")];
        std::iter::once(&sheet.primary)
            .chain(&sheet.secondary)
            .filter(|f| {
                self.faction(f)
                    .is_some_and(|f| f.kind == FactionKind::County)
            })
            .find(|f| offices.iter().any(|role| self.has_role(id, f, role)))
            .cloned()
    }

    /// A guard first of all: someone whose own faction is the county. A
    /// tollman who only holds the office on the side stops nobody.
    fn is_town_guard(&self, id: PersonId) -> bool {
        let sheet = self.person(id).and_then(|p| p.sheet.as_ref());
        self.serves_a_county(id, "guard")
            && sheet.is_some_and(|sheet| {
                self.faction(&sheet.primary)
                    .is_some_and(|f| f.kind == FactionKind::County)
            })
    }

    /// The guards standing where the party has just come in.
    fn guards_here(&self) -> Vec<PersonId> {
        let site = self.party_site;
        site.map_or_else(Vec::new, |site| self.guards_at(self.party_at, site))
    }

    /// A gate of `place` with a guard at it now.
    pub(crate) fn guarded_gate(&self, place: PlaceId) -> Option<SiteId> {
        let sites = (0..self.place(place)?.sites.len() as u32).map(SiteId);
        sites
            .into_iter()
            .find(|site| !self.guards_at(place, *site).is_empty())
    }

    /// The guards at the gate `site`. Nobody, when it is no gate.
    fn guards_at(&self, place: PlaceId, site: SiteId) -> Vec<PersonId> {
        let gate = self
            .place(place)
            .and_then(|place| place.site(site))
            .is_some_and(|site| site.kind == SiteKind::Gate);
        if !gate {
            return Vec::new();
        }
        let here = Some((place, Some(site)));
        (0..self.people.len() as u32)
            .map(PersonId)
            .filter(|id| {
                self.person(*id).is_some_and(|person| {
                    let free = !person.in_party && person.captive.is_none();
                    !person.dead && free && self.current_site_of(person) == here
                })
            })
            .filter(|id| self.is_town_guard(*id))
            .collect()
    }

    /// Whether the player can give themselves up to this person: a guard or
    /// a magistrate of a county, in a town with something against them.
    pub(crate) fn takes_surrender(&self, id: PersonId) -> bool {
        !self.is_held()
            && self.journey.is_none()
            && self.off_road.is_none()
            && self.person(id).is_some_and(|p| !p.in_party && !p.dead)
            && (self.serves_a_county(id, "guard") || self.serves_a_county(id, "magistrate"))
            && !self.deeds_known_at(self.party_at).is_empty()
    }

    // ---- the gate ---------------------------------------------------------

    /// The party has come in at a gate from `from`: its guards stop them if
    /// they are wanted there.
    pub(crate) fn stop_at_gate(&mut self, from: PlaceId) -> Option<Event> {
        // Whoever comes in fighting is dealt with after.
        if self.fight.is_some() || !self.is_wanted_at(self.party_at) {
            return None;
        }
        let by = *self.guards_here().first()?;
        self.stop = Some(Stop {
            by,
            from,
            stage: StopStage::Asked,
        });
        Some(Event::StoppedByGuards {
            by,
            at: self.party_at,
        })
    }

    /// Whether the guards at a gate wait for an answer.
    pub fn is_stopped(&self) -> bool {
        let stop = self.stop.as_ref();
        stop.is_some_and(|stop| stop.stage == StopStage::Asked)
    }

    /// See [`Command::AnswerGuards`].
    pub(crate) fn answer_guards(&mut self, choice: LawChoice) -> Result<Vec<Event>, CommandError> {
        let stop = self.stop.clone().filter(|_| self.is_stopped());
        let stop = stop.ok_or(CommandError::NotStopped)?;
        match choice {
            LawChoice::GiveUp => {
                self.stop = None;
                Ok(self.give_up(stop.by))
            }
            LawChoice::Pay => {
                let sentence = self.sentence_at(self.party_at);
                let sentence = sentence.ok_or(CommandError::NotStopped)?;
                let events = self.pay_the_law(sentence)?;
                self.stop = None;
                Ok(events)
            }
            LawChoice::TurnBack => {
                self.stop = None;
                Ok(self.turn_back(stop.from))
            }
            LawChoice::Fight => {
                let guards = self.guards_here();
                let events =
                    self.begin_fight(FightCause::PlayerAttack { person: stop.by }, &guards)?;
                if let Some(stop) = self.stop.as_mut() {
                    stop.stage = StopStage::Fighting;
                }
                Ok(events)
            }
        }
    }

    /// The party goes back out on the road it came by.
    fn turn_back(&mut self, to: PlaceId) -> Vec<Event> {
        let from = self.party_at;
        let road = self.road_between(from, to);
        let Some((length, encounter_chance)) = road.map(|r| (r.length, r.encounter_chance)) else {
            return Vec::new();
        };
        let mut events: Vec<Event> = Vec::new();
        events.extend(self.end_ride(crate::caravan::RideOver::Left));
        events.extend(self.settle_animals());
        self.town_walk = None;
        self.party_site = None;
        self.party_pos = None;
        self.journey = Some(Journey {
            from,
            to,
            length,
            walked: crate::Distance::default(),
            encounter_chance,
            last_encounter_roll: Some(self.date),
        });
        events.push(Event::Departed {
            from,
            to,
            on: self.date,
        });
        events
    }

    /// A fight has ended. For the guards at a gate, it settles who goes in.
    pub(crate) fn gate_fight_over(&mut self, outcome: &Outcome) {
        if let Some(stop) = self.stop.as_mut() {
            if stop.stage == StopStage::Fighting {
                let won = *outcome == Outcome::Won(Side::PARTY);
                stop.stage = StopStage::Fought { won };
            }
        }
    }

    /// Closes a stop that is over: a party that beat the guards is in, and
    /// one that got away from them is back on the road. Asked after every
    /// command.
    pub(crate) fn settle_stop(&mut self, events: &mut Vec<Event>) {
        let Some(stop) = self.stop.clone() else {
            return;
        };
        match stop.stage {
            StopStage::Fought { won } => {
                self.stop = None;
                if !won && !self.is_held() && !self.pylgrym_dead() {
                    events.extend(self.turn_back(stop.from));
                }
            }
            StopStage::Fighting if self.fight.is_none() => self.stop = None,
            // Pardoned while they stood there, or moved by the dev menu.
            StopStage::Asked if !self.guards_here().contains(&stop.by) => self.stop = None,
            StopStage::Asked if self.sentence_at(self.party_at).is_none() => self.stop = None,
            _ => {}
        }
    }

    // ---- paying and serving -----------------------------------------------

    /// The player gives themselves up to `by`: half the days, alone. Their
    /// companions wait for them.
    fn give_up(&mut self, by: PersonId) -> Vec<Event> {
        let sentence = self.halved_sentence_at(self.party_at);
        self.hold(CaptorKind::Law, Some(by), Vec::new(), sentence)
    }

    /// Pays the price of a sentence and closes its crimes.
    pub(crate) fn pay_the_law(&mut self, sentence: Sentence) -> Result<Vec<Event>, CommandError> {
        let copper = sentence.copper.ok_or(CommandError::NeedsPardon)?;
        let (paid, spent) = self.party_pays(copper);
        if !paid {
            return Err(CommandError::CannotAfford);
        }
        let mut events = vec![Event::BloodPricePaid { copper }];
        events.extend(spent);
        events.extend(self.close_crimes(&sentence.crimes));
        Ok(events)
    }

    /// The player gives themselves up to `by` in a talk
    /// ([`crate::Action::AnswerToLaw`]).
    pub(crate) fn answer_to_law(
        &mut self,
        by: PersonId,
        pay: bool,
    ) -> Result<Vec<Event>, CommandError> {
        if !self.takes_surrender(by) {
            return Err(CommandError::NotWanted);
        }
        if !pay {
            return Ok(self.give_up(by));
        }
        let sentence = self.halved_sentence_at(self.party_at);
        self.pay_the_law(sentence.ok_or(CommandError::NotWanted)?)
    }

    /// The crimes have been answered for. One that no price closes stays in
    /// the books, but the law is done with it.
    pub(crate) fn close_crimes(&mut self, crimes: &[CrimeId]) -> Vec<Event> {
        let mut events = Vec::new();
        for id in crimes {
            let Some(record) = self.crimes.get(id.0 as usize) else {
                continue;
            };
            // Every record of the one deed goes the same way.
            let unpardoned = record.kind == "murder"
                && crimes
                    .iter()
                    .filter_map(|other| self.crimes.get(other.0 as usize))
                    .any(|other| {
                        (other.victim, other.at) == (record.victim, record.at)
                            && other.kind == record.kind
                            && self.was_head(other)
                    });
            if unpardoned {
                self.crimes[id.0 as usize].served = true;
            } else {
                events.extend(
                    self.resolve_crime(*id, CrimeStatus::Paid)
                        .unwrap_or_default(),
                );
            }
        }
        events
    }

    /// The player got away from the law: the crimes stay open, and there is
    /// one more. Where no county keeps the books, whoever the player already
    /// answers to writes it down.
    pub(crate) fn record_escape(&mut self, sentence: &Sentence) -> Vec<Event> {
        let known = self.crime_kinds.iter().any(|k| k.key == ESCAPED_THE_LAW);
        let Some(offender) = self.player_id().filter(|_| known) else {
            // A save from before the law has no such kind.
            return Vec::new();
        };
        let place = Some(self.party_at);
        let mut recorders = self.recording_factions(None, place);
        if recorders.is_empty() {
            let angry: BTreeSet<FactionId> = sentence
                .crimes
                .iter()
                .filter_map(|id| self.crimes.get(id.0 as usize))
                .map(|record| record.faction.clone())
                .collect();
            recorders = angry
                .into_iter()
                .map(|faction| (faction, None, BASE_ROLE_WEIGHT))
                .collect();
        }
        let report = CrimeReport {
            kind: ESCAPED_THE_LAW.to_string(),
            offender,
            victim: None,
            place,
        };
        self.record_crime_with(report, recorders)
            .unwrap_or_default()
    }

    // ---- words ------------------------------------------------------------

    /// The crimes of a sentence, to be read out: "theft and the murder of
    /// Orric".
    pub(crate) fn crimes_text(&self, crimes: &[CrimeId]) -> String {
        let mut names: Vec<String> = Vec::new();
        for id in crimes {
            let Some(record) = self.crimes.get(id.0 as usize) else {
                continue;
            };
            let kind = self.crime_kinds.iter().find(|k| k.key == record.kind);
            let kind = kind.map_or(record.kind.clone(), |k| k.name.to_lowercase());
            let name = match record.victim {
                Some(victim) if record.kind == "murder" => {
                    format!("the murder of {}", person_name(self, victim))
                }
                Some(victim) => format!("{kind} against {}", person_name(self, victim)),
                None => kind,
            };
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        list_text(&names)
    }

    /// What the screen shows while the guards wait for an answer.
    pub fn stop_page(&self) -> Option<CaptivePage> {
        let stop = self.stop.as_ref().filter(|_| self.is_stopped())?;
        let full = self.sentence_at(self.party_at)?;
        let given = self.halved_sentence_at(self.party_at)?;
        let town = self.place(self.party_at)?.name.clone();
        let mut lines = vec![
            format!("{} bars your way.", person_name(self, stop.by)),
            format!(
                "You are wanted in {town} for {}.",
                self.crimes_text(&full.crimes)
            ),
        ];
        if full.copper.is_none() {
            lines.push("No price answers for that. It takes a pardon.".to_string());
        }
        let days = match given.days {
            1 => "1 day".to_string(),
            days => format!("{days} days"),
        };
        let price = full.copper.unwrap_or_default();
        let option = |label: String, choice, why_not: Option<&str>| CaptiveOption {
            label,
            command: Command::AnswerGuards(choice),
            why_not: why_not.map(str::to_string),
        };
        let mut choices = vec![option(
            format!("Give yourself up ({days} in a cell)"),
            LawChoice::GiveUp,
            None,
        )];
        if full.copper.is_some() {
            let short = self.party_purse() < price;
            choices.push(option(
                format!("Pay the blood price ({})", coins_text(price)),
                LawChoice::Pay,
                short.then_some("The party does not have that."),
            ));
        }
        choices.push(option("Turn back".to_string(), LawChoice::TurnBack, None));
        choices.push(option("Fight".to_string(), LawChoice::Fight, None));
        Some(CaptivePage {
            title: "Stopped at the gate".to_string(),
            lines,
            choices,
        })
    }

    /// The page the player must answer before anything else, if there is
    /// one: held captive, stopped by the guards, held up by robbers, or
    /// asked to speak with one of the company.
    pub fn pressing_page(&self) -> Option<CaptivePage> {
        self.captive_page()
            .or_else(|| self.stop_page())
            .or_else(|| self.holdup_page())
            .or_else(|| self.asking_page())
    }
}

/// Whether a captivity that ended this way answered for its crimes, or left
/// the law still looking for the player.
pub(crate) fn settles(how: &Freedom) -> bool {
    matches!(
        how,
        Freedom::Ransomed { .. } | Freedom::Served | Freedom::Paid { .. }
    )
}
