//! An evening in camp and the work done in it (Companions and the Camp, step
//! T7).
//!
//! Making camp opens the evening, and sleeping ends it. It goes on one thing:
//! a lesson in a tongue ([`crate::tongues`]), hearing out someone who
//! would leave ([`crate::staying`]), or a talk ([`crate::talks`]). A night
//! under a roof has an evening too, and a rough halt has none.
//!
//! Four kinds of work ([`Job`]) are done while the rest sit by the fire, one
//! to a person:
//!
//! - **Watch.** As many as there are fires, or it is not kept. It costs the
//!   watcher their night's rest.
//! - **Cook.** Raises everyone's spirits, given food for all and a fire.
//! - **Tend.** Whoever has the worst wound mends half a day faster.
//! - **Scout.** Says in the morning what the day's road holds, for half a
//!   night's rest.
//!
//! The cook and the healer keep their work from camp to camp. The other two
//! cost something, so they are asked anew each time.
//!
//! Every number and every word here is a PLACEHOLDER.

use serde::{Deserialize, Serialize};

use crate::calendar::HOURS_PER_DAY;
use crate::captivity::{CaptiveOption, CaptivePage};
use crate::character::ItemType;
use crate::command::{Command, CommandError, Event};
use crate::ids::PersonId;
use crate::provisions::Night;
use crate::quest::{QuestDef, QuestKind};
use crate::robbers::robbers;
use crate::skills::Skill;
use crate::text::person_name;
use crate::tongues::Teacher;
use crate::weather::{absolute_hour, climates, weather_at, SkyState, DEFAULT_CLIMATE};
use crate::world::{SiteKind, World};

/// What a cooked meal does for the spirits of everyone who eats it.
pub const COOKED_MEAL: u32 = 2;
/// Tenths of a day that a night's tending takes off a wound.
pub const TENDED_TENTHS: u32 = 5;
/// How long an evening stays spent for someone who does not sleep after it.
const EVENING_MINUTES: u64 = 12 * 60;
/// How many hours after the scout is back each sky they tell of is.
const FORECAST_HOURS: [u64; 2] = [2, 10];

/// Work someone does in camp of an evening.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Job {
    Watch,
    Cook,
    Tend,
    Scout,
}

impl Job {
    pub const ALL: [Job; 4] = [Job::Watch, Job::Cook, Job::Tend, Job::Scout];

    /// Whether whoever has it keeps it at the next camp.
    fn is_kept(self) -> bool {
        matches!(self, Job::Cook | Job::Tend)
    }

    /// What a person does who has it, after their name.
    pub fn does(self) -> &'static str {
        match self {
            Job::Watch => "keeps the watch",
            Job::Cook => "cooks",
            Job::Tend => "tends the wounded",
            Job::Scout => "scouts the road",
        }
    }

    /// What comes of it.
    fn gain(self) -> &'static str {
        match self {
            Job::Watch => "keeps wraiths off and captives in, and gets no sleep",
            Job::Cook => "a hot meal lifts everyone's spirits",
            Job::Tend => "the worst wound heals half a day faster",
            Job::Scout => "tells you in the morning of the day's road, for half a night's sleep",
        }
    }
}

/// What a scout has seen of the road that the party is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoadAhead {
    Quiet,
    /// Something is about, and not robbers.
    Stirring,
    Robbers,
}

impl World {
    /// Whether there is an evening to spend here: in a camp that is more than
    /// a rough halt, or under a roof where one can sleep.
    pub fn has_evening(&self) -> bool {
        if self.camped {
            return !self.rough_halt;
        }
        if self.away() {
            return false;
        }
        let site = self.party_site;
        let place = self.place(self.party_at);
        let kind = place.zip(site).and_then(|(place, site)| place.site(site));
        kind.is_some_and(|site| matches!(site.kind, SiteKind::Inn | SiteKind::Residence))
    }

    /// Whether the evening has gone on something already.
    pub fn evening_is_spent(&self) -> bool {
        self.evening_spent_at
            .is_some_and(|at| self.absolute_minute() < at + EVENING_MINUTES)
    }

    /// The evening here goes on something.
    pub(crate) fn spend_evening(&mut self) {
        if self.has_evening() {
            self.evening_spent_at = Some(self.absolute_minute());
        }
    }

    /// Those of the party who have `job`.
    pub fn working(&self, job: Job) -> Vec<PersonId> {
        let mut party = self.party_members();
        party.retain(|id| self.people[id.index()].camp_job == Some(job));
        party
    }

    /// Everyone who sits up tonight, as long as there is a camp.
    pub fn watchers(&self) -> Vec<PersonId> {
        if self.camped {
            self.working(Job::Watch)
        } else {
            Vec::new()
        }
    }

    /// The first of them.
    pub fn watching(&self) -> Option<PersonId> {
        self.watchers().first().copied()
    }

    /// How many it takes to watch the camp: one for each fire there is wood
    /// for. A band watches by its own fires.
    pub fn watchers_needed(&self) -> u32 {
        let wood = self.party_holding(ItemType::Wood);
        self.fires_lit_by(self.mouths().saturating_sub(self.banded(false)))
            .min(wood.max(1))
    }

    /// Whether every fire has someone by it.
    pub fn watch_is_kept(&self) -> bool {
        let watchers = self.watchers().len() as u32;
        watchers > 0 && watchers >= self.watchers_needed()
    }

    /// How many can have `job` at once.
    fn places_for(&self, job: Job) -> usize {
        match job {
            Job::Watch => self.watchers_needed() as usize,
            _ => 1,
        }
    }

    /// See [`Command::SetJob`].
    pub(crate) fn set_job(
        &mut self,
        person: PersonId,
        job: Option<Job>,
    ) -> Result<Vec<Event>, CommandError> {
        if !self.camped {
            return Err(CommandError::NotCamped);
        }
        if !self.party_members().contains(&person) {
            return Err(CommandError::NotInParty(person));
        }
        if let Some(job) = job {
            if job == Job::Watch && !self.can_burn_a_fire() {
                return Err(CommandError::WatchNeedsFire);
            }
            if self.rough_halt {
                return Err(CommandError::NoEvening);
            }
            let mut have = self.fit_for(job);
            have.retain(|&id| id != person && self.people[id.index()].camp_job == Some(job));
            // Whoever was asked first makes room.
            let over = (have.len() + 1).saturating_sub(self.places_for(job));
            for id in have.into_iter().take(over) {
                self.people[id.index()].camp_job = None;
            }
        }
        self.people[person.index()].camp_job = job;
        Ok(vec![Event::JobSet { person, job }])
    }

    /// See [`Command::SetWatch`].
    pub(crate) fn set_watch(
        &mut self,
        watcher: Option<PersonId>,
    ) -> Result<Vec<Event>, CommandError> {
        if !self.camped {
            return Err(CommandError::NotCamped);
        }
        if let Some(id) = watcher {
            self.may_watch(id)?;
        }
        for id in self.working(Job::Watch) {
            self.people[id.index()].camp_job = None;
        }
        if let Some(id) = watcher {
            self.people[id.index()].camp_job = Some(Job::Watch);
        }
        Ok(vec![Event::WatchSet { watcher }])
    }

    /// Whether `id` could sit up by a fire tonight.
    fn may_watch(&self, id: PersonId) -> Result<(), CommandError> {
        if !self.party_members().contains(&id) {
            return Err(CommandError::NotInParty(id));
        }
        if !self.can_burn_a_fire() {
            return Err(CommandError::WatchNeedsFire);
        }
        Ok(())
    }

    /// The camp is struck: the work that costs something is over.
    pub(crate) fn end_work(&mut self) {
        self.evening_spent_at = None;
        for person in &mut self.people {
            person.camp_job = person.camp_job.filter(|job| job.is_kept());
        }
    }

    /// Whoever has a word for the player says it before anyone sleeps.
    /// `None` when nobody does.
    pub(crate) fn evening_word(&mut self) -> Option<Vec<Event>> {
        let mut events = Vec::new();
        if self.has_evening() {
            self.someone_asks(&mut events);
        }
        (!events.is_empty()).then_some(events)
    }

    /// The cook and the healer at their work, after a night that took `night`
    /// from the stores.
    pub(crate) fn work_the_night(&mut self, night: Night, events: &mut Vec<Event>) {
        if self.rough_halt {
            return;
        }
        let hot = night.food.is_full() && night.wood.had > 0;
        if let Some(cook) = self.working(Job::Cook).first().filter(|_| hot) {
            let party = self.party_members();
            self.feel_meal(&party);
            self.bands_feel(false, COOKED_MEAL, 0);
            events.push(Event::Cooked { by: *cook });
        }
        if let Some(by) = self.working(Job::Tend).first().copied() {
            self.tend_the_worst(by, events);
        }
    }

    /// `by` tends whoever else in the party has the wound that would take
    /// longest to heal.
    fn tend_the_worst(&mut self, by: PersonId, events: &mut Vec<Event>) {
        let longest = |id: PersonId| {
            let sheet = self.people[id.index()].sheet.as_ref()?;
            sheet.wounds.iter().map(|wound| wound.days_left).max()
        };
        let party = self.party_members().into_iter().filter(|id| *id != by);
        let worst = party
            .filter_map(|id| Some((longest(id)?, std::cmp::Reverse(id))))
            .max();
        let Some((_, std::cmp::Reverse(person))) = worst else {
            return;
        };
        events.push(Event::Tended { by, person });
        let Some(sheet) = self.people[person.index()].sheet.as_mut() else {
            return;
        };
        sheet.wounds.retain_mut(|wound| {
            let open = wound.tend(TENDED_TENTHS);
            if !open {
                events.push(Event::WoundHealed {
                    person,
                    severity: wound.severity,
                });
            }
            open
        });
    }

    /// The scout is back in the morning with what they saw.
    pub(crate) fn scout_reports(&self) -> Option<Event> {
        let by = *self.working(Job::Scout).first()?;
        if self.rough_halt {
            return None;
        }
        Some(Event::Scouted {
            by,
            skies: FORECAST_HOURS.map(|hours| self.sky_in(hours)),
            road: self.road_ahead(),
        })
    }

    /// The sky where the party is, `hours` from now.
    fn sky_in(&self, hours: u64) -> SkyState {
        if let Some(sky) = self.weather_override {
            return sky;
        }
        let region = self.party_region();
        let key = region.map_or(DEFAULT_CLIMATE, |region| region.climate());
        let Some(climate) = climates().climate(key) else {
            return SkyState::Clear;
        };
        let place = region.map_or("", |region| region.key.key());
        let hour = absolute_hour(self.world_time()) + hours;
        debug_assert!(hours < u64::from(HOURS_PER_DAY));
        weather_at(self.game_seed(), climate, place, hour).sky
    }

    /// What today's stretch of the road would bring the party, by day. `None`
    /// when it is on no road.
    pub fn road_ahead(&self) -> Option<RoadAhead> {
        let journey = self.journey?;
        let rolled = journey.last_encounter_roll == Some(self.date);
        let (from, to) = (journey.from, journey.to);
        let met = !rolled
            && self.road_encounter_roll(
                u64::from(from.0),
                u64::from(to.0),
                journey.encounter_chance,
            );
        Some(if !met {
            RoadAhead::Quiet
        } else if self.robbers_wait(from, to, robbers().night.1.into()) {
            RoadAhead::Robbers
        } else {
            RoadAhead::Stirring
        })
    }

    /// Who could take `job`, the likeliest first.
    fn fit_for(&self, job: Job) -> Vec<PersonId> {
        let player = self.player_id();
        let sheet = |id: PersonId| self.people[id.index()].sheet.as_ref();
        let mut fit = self.party_members();
        fit.retain(|id| {
            self.people[id.index()]
                .camp_job
                .is_none_or(|has| has == job)
        });
        fit.sort_by_key(|&id| {
            // Those who never fight have the evening's work to be good at.
            let fights = !self.people[id.index()].noncombatant;
            let ranked = match job {
                Job::Watch => u32::MAX - sheet(id).map_or(0, |sheet| sheet.fatigue),
                Job::Cook => u32::from(fights),
                Job::Tend => u32::MAX - sheet(id).map_or(0, |sheet| sheet.skill(Skill::Tending)),
                Job::Scout => u32::from(!fights),
            };
            (Some(id) == player, ranked, id)
        });
        fit
    }

    /// Who the work passes to next: another to share it while there is room,
    /// and then whoever comes after the last who has it. After everyone has
    /// had a turn they are let off again.
    /// `None` when everyone has other work.
    fn next_for(&self, job: Job) -> Option<(PersonId, Option<Job>)> {
        let fit = self.fit_for(job);
        let has = |id: &PersonId| self.people[id.index()].camp_job == Some(job);
        // In the order they were asked.
        let last = fit.iter().rposition(has);
        match fit.get(last.map_or(0, |at| at + 1)) {
            Some(next) => Some((*next, Some(job))),
            None => Some((fit.into_iter().find(has)?, None)),
        }
    }

    /// The talks the evening could go on.
    fn talk_choices(&self) -> Vec<CaptiveOption> {
        if self.evening_is_spent() {
            return Vec::new();
        }
        let sits = self.who_would_talk().into_iter().map(|person| {
            let name = person_name(self, person);
            let label = format!("Sit with {name}, who has something to say");
            (label, Command::SitWith { person })
        });
        let listens = self.has_fireside_talk().then(|| {
            let label = match self.mourned_tonight() {
                Some(dead) => format!(
                    "Sit with the others and remember {}",
                    person_name(self, dead)
                ),
                None => "Listen at the fire".to_string(),
            };
            (label, Command::ListenAtFire)
        });
        let choices = sits.chain(listens).map(|(label, command)| CaptiveOption {
            label,
            command,
            why_not: None,
        });
        choices.collect()
    }

    /// What the quests under way would let the evening go on.
    fn night_deeds(&self) -> Vec<CaptiveOption> {
        if !self.free_for_deeds() {
            return Vec::new();
        }
        let running = self.quests.iter().filter(|quest| self.deeds_offered(quest));
        let deeds = running.flat_map(|quest| {
            let at = &self.quest_states[&quest.key].stage;
            let deeds = quest.stage(at).map_or(&[][..], |stage| &stage.evening);
            deeds.iter().map(move |deed| (&quest.key, deed))
        });
        deeds
            .filter(|(_, deed)| deed.when.holds_for(self, None))
            .map(|(quest, deed)| CaptiveOption {
                label: deed.label.clone(),
                command: Command::DoAtNight {
                    quest: quest.clone(),
                    deed: deed.key.clone(),
                },
                why_not: None,
            })
            .collect()
    }

    /// Whether a quest's deeds are open to the player: it goes on, and a
    /// follower's own quest has them at the fire.
    fn deeds_offered(&self, quest: &QuestDef) -> bool {
        let here = match &quest.kind {
            QuestKind::Follower(key) => self.is_with_us(key),
            QuestKind::Between(one, other) => self.is_with_us(one) && self.is_with_us(other),
            _ => true,
        };
        here && self.quest_goes_on(&quest.key)
    }

    fn is_with_us(&self, key: &str) -> bool {
        self.person_by_key(key)
            .is_some_and(|id| self.party_members().contains(&id))
    }

    /// Whether the evening is still the player's own.
    fn free_for_deeds(&self) -> bool {
        self.has_evening() && !self.evening_is_spent() && self.mourned_tonight().is_none()
    }

    /// See [`Command::DoAtNight`].
    pub(crate) fn do_at_night(
        &mut self,
        quest: &str,
        deed: &str,
    ) -> Result<Vec<Event>, CommandError> {
        if !self.has_evening() {
            return Err(CommandError::NoEvening);
        }
        if self.evening_is_spent() {
            return Err(CommandError::EveningSpent);
        }
        let found = self
            .quest(quest)
            .filter(|quest| self.free_for_deeds() && self.deeds_offered(quest))
            .and_then(|def| def.stage(&self.quest_states[quest].stage))
            .and_then(|stage| stage.evening.iter().find(|one| one.key == deed))
            .filter(|deed| deed.when.holds_for(self, None))
            .ok_or(CommandError::NothingNew)?;
        let says = found.says.clone();
        self.spend_evening();
        Ok(vec![
            Event::DoneAtNight { says },
            Event::QuestSignal {
                quest: quest.to_string(),
                name: deed.to_string(),
            },
        ])
    }

    /// What the screen shows of an evening: how it is spent, and in camp who
    /// does what, and what could be changed.
    pub fn evening_page(&self) -> Option<CaptivePage> {
        if !self.has_evening() {
            return None;
        }
        let mut choices = self.talk_choices();
        let mut lines = vec![if self.evening_is_spent() {
            "The evening is spent. There is only sleep left.".to_string()
        } else {
            "There is time this evening for one thing.".to_string()
        }];
        if choices.is_empty() && !self.evening_is_spent() {
            lines.push("Nobody has anything new to say tonight.".to_string());
        }
        lines.extend(self.stores().lines());
        let lessons = self.lessons().into_iter().filter_map(|lesson| {
            let Teacher::Companion(teacher) = lesson.teacher else {
                return None;
            };
            Some(CaptiveOption {
                label: format!(
                    "Study {} with {}",
                    lesson.tongue.name(),
                    person_name(self, teacher)
                ),
                command: Command::Study {
                    tongue: lesson.tongue,
                },
                why_not: None,
            })
        });
        choices.extend(lessons);
        choices.extend(self.night_deeds());
        let jobs = Job::ALL.into_iter().filter(|_| self.camped);
        for job in jobs {
            lines.push(self.job_line(job));
            let Some((person, takes)) = self.next_for(job) else {
                continue;
            };
            let name = self.called(person);
            let label = match takes {
                Some(_) => format!("{}: ask {name}", job.title()),
                None => format!("{}: let {name} off", job.title()),
            };
            let command = Command::SetJob { person, job: takes };
            let cold = job == Job::Watch && !self.can_burn_a_fire();
            choices.push(CaptiveOption {
                label,
                command,
                why_not: cold.then(|| CommandError::WatchNeedsFire.to_string()),
            });
        }
        Some(CaptivePage {
            title: "The evening".to_string(),
            lines,
            choices,
        })
    }

    /// `id` as the page names them.
    fn called(&self, id: PersonId) -> &str {
        if Some(id) == self.player_id() {
            "yourself"
        } else {
            person_name(self, id)
        }
    }

    fn job_line(&self, job: Job) -> String {
        let have = self.working(job);
        let names: Vec<&str> = have.iter().map(|id| person_name(self, *id)).collect();
        let short = match job {
            Job::Watch if !have.is_empty() && !self.watch_is_kept() => format!(
                ", but there are {} fires to watch, and it takes one of you for each",
                self.watchers_needed()
            ),
            _ => String::new(),
        };
        if names.is_empty() {
            format!("Nobody {} ({}).", job.does(), job.gain())
        } else {
            format!("{} {}{short}.", names.join(", "), job.does())
        }
    }
}

impl Job {
    fn title(self) -> &'static str {
        match self {
            Job::Watch => "Night watch",
            Job::Cook => "Cook",
            Job::Tend => "Healer",
            Job::Scout => "Scout",
        }
    }
}

/// A sky as a scout tells it.
fn sky_words(sky: SkyState) -> &'static str {
    match sky {
        SkyState::Clear => "clear skies",
        SkyState::Haze => "haze",
        SkyState::Overcast => "cloud",
        SkyState::Rain => "rain",
        SkyState::Storm => "a storm",
        SkyState::Snow => "snow",
        SkyState::Fog => "fog",
    }
}

/// What the scout `name` says.
pub(crate) fn scout_words(name: &str, skies: [SkyState; 2], road: Option<RoadAhead>) -> String {
    let [soon, later] = skies.map(sky_words);
    let sky = if soon == later {
        format!("{soon} all day")
    } else {
        format!("{soon} to begin with, and {later} later")
    };
    let road = match road {
        None => "",
        Some(RoadAhead::Quiet) => " The road is quiet.",
        Some(RoadAhead::Stirring) => " Something is stirring by the road.",
        Some(RoadAhead::Robbers) => " There are robbers waiting on the road today.",
    };
    format!("{name} is back from scouting. Expect {sky}.{road}")
}
