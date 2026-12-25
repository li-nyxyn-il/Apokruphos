//! DEBUG: the dev menu's commands ([`DebugCommand`]).
//!
//! Each one bends a rule on purpose, so that anything play can reach can be
//! set up by hand and tested: jump the clock, stand the party anywhere, set
//! a stat, hand out items, end a fight. They go through [`World::apply`] and
//! the replay log like any other command, so a run that used them still
//! replays exactly. They are taken in a conversation or a fight, where the
//! world refuses everything else; the few that make no sense there say so.

use super::*;
use crate::calendar::DAYS_PER_YEAR;
use crate::combat::Wound;
use crate::favor::Beyond;
use crate::mob::OX;
use crate::mythos::Tone;
use crate::provisions::{wagons_needed, TENT};
use crate::skills::MAX_RANK;
use crate::stable::{Wagon, WAGON_OXEN};
use crate::tongues::{FLUENT, SCHOLAR};
use crate::trade::trade_book;
use crate::weather::SkyState;

/// A stat on a character sheet that [`DebugCommand::SetStat`] can set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stat {
    Health,
    Fatigue,
    Resilience,
    ResilienceMax,
    VitalityBonus,
    Level,
    Age,
}

impl Stat {
    pub const ALL: [Stat; 7] = [
        Stat::Health,
        Stat::Fatigue,
        Stat::Resilience,
        Stat::ResilienceMax,
        Stat::VitalityBonus,
        Stat::Level,
        Stat::Age,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Stat::Health => "Health",
            Stat::Fatigue => "Fatigue",
            Stat::Resilience => "Resilience",
            Stat::ResilienceMax => "Max resilience",
            Stat::VitalityBonus => "Vitality bonus",
            Stat::Level => "Level",
            Stat::Age => "Age",
        }
    }

    /// The stat's value on `sheet`.
    pub fn get(self, sheet: &Character) -> u32 {
        match self {
            Stat::Health => sheet.health,
            Stat::Fatigue => sheet.fatigue,
            Stat::Resilience => sheet.resilience,
            Stat::ResilienceMax => sheet.resilience_max,
            Stat::VitalityBonus => sheet.vitality_bonus,
            Stat::Level => sheet.level,
            Stat::Age => sheet.age,
        }
    }

    fn set(self, sheet: &mut Character, value: u32) {
        let field = match self {
            Stat::Health => &mut sheet.health,
            Stat::Fatigue => &mut sheet.fatigue,
            Stat::Resilience => &mut sheet.resilience,
            Stat::ResilienceMax => &mut sheet.resilience_max,
            Stat::VitalityBonus => &mut sheet.vitality_bonus,
            Stat::Level => &mut sheet.level,
            Stat::Age => &mut sheet.age,
        };
        *field = value;
    }
}

/// DEBUG: what the dev menu can do to the world. Each is applied as
/// [`Command::Debug`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DebugCommand {
    /// Travel in this mode, whatever animals the party owns. Refused with a
    /// caravan.
    SetTravelMode { mode: TravelMode },
    /// Run the clock forward `minutes`, as time spent: schedules, wounds,
    /// the sky and quests all move as they would. No road encounter stops
    /// it.
    AdvanceMinutes { minutes: u32 },
    /// Put the clock at `date`, `hour`:`minute`. With `simulate`, a time
    /// later than now is reached by running the clock there
    /// ([`DebugCommand::AdvanceMinutes`]); an earlier one, or any time
    /// without `simulate`, is set outright and nothing between happens.
    /// Walks under way in a town are dropped, since they were timed by the
    /// old clock.
    SetClock {
        date: Date,
        hour: u32,
        minute: u32,
        simulate: bool,
    },
    /// Stand the party at `place`, at `site` or else its first gate, off
    /// any road or camp. Followers come along. Any conversation ends.
    /// Refused in a fight.
    Teleport {
        place: PlaceId,
        site: Option<SiteId>,
    },
    /// Stand the party on `cell` of the town grid where it is, at once.
    /// Refused in a fight, on the road, off the grid and on a cell nobody
    /// can stand on.
    TeleportCell { cell: (u32, u32) },
    /// Set one stat on a person's sheet. Not held to any range.
    SetStat {
        person: PersonId,
        stat: Stat,
        value: u32,
    },
    /// Heal a person, or with `None` everyone in the party: wounds closed,
    /// and health, fatigue and resilience full.
    Heal { person: Option<PersonId> },
    /// Give a person a new open wound.
    AddWound {
        person: PersonId,
        severity: Severity,
    },
    /// Put an item in a person's pack, stacking as usual.
    GiveItem { person: PersonId, item: Item },
    /// Take up to `count` of the named stack from a person's pack. For a
    /// supply the name is its type's label ("Food", "Copper").
    TakeItem {
        person: PersonId,
        name: String,
        count: u32,
    },
    /// Bring someone into the party from wherever they are.
    JoinParty { person: PersonId },
    /// The player's own packs hold what the company eats, drinks and burns
    /// in `days`, and nobody else's any of it; and it has the tents, wagons
    /// and oxen it needs.
    Provision { days: u32 },
    /// Someone fights beside the player from now on, or never does.
    SetFights { person: PersonId, fights: bool },
    /// Put a follower in these spirits ([`crate::staying`]).
    SetSpirits { person: PersonId, spirits: u32 },
    /// Put this many hired people under a follower, in place of any already
    /// ([`crate::bands`]).
    SetBand {
        captain: PersonId,
        hands: u32,
        fighters: u32,
    },
    /// Do `act` before the company, and to `to` when it is personal.
    ShowAct {
        act: crate::cares::Act,
        to: PersonId,
    },
    /// Open the fireside talk with this key, whether or not it was told or
    /// fits the evening. Those it needs must be with the player.
    OpenTalk { talk: String },
    /// Every fireside talk can be told again.
    ForgetTalks,
    /// Give someone another reason to follow, or none.
    SetReason {
        person: PersonId,
        reason: Option<crate::staying::Reason>,
    },
    /// Send a follower away.
    LeaveParty { person: PersonId },
    /// Bring a dead person back, at 1 health or more.
    Revive { person: PersonId },
    /// Kill the Pylgrym where they stand, which ends the telling
    /// ([`crate::ending`]): at the hands of the other side when a fight is
    /// on, which ends too. [`DebugCommand::Revive`] undoes it.
    SlayPylgrym,
    /// Take the party captive where it stands ([`crate::captivity`]), held
    /// by `by`, with the companions in `away` having got away. Refused in a
    /// fight.
    Capture {
        kind: crate::captivity::CaptorKind,
        by: Option<PersonId>,
        away: Vec<PersonId>,
    },
    /// Let a held party go at once.
    LetGo,
    /// Stand the party at a gate of the town where it is, as if it had just
    /// come in, for the guards there to stop ([`crate::law`]). Refused when
    /// they would not.
    MeetGuards,
    /// Have robbers stop the party on the road it walks ([`crate::robbers`]).
    MeetRobbers,
    /// Make a person the party's captive ([`crate::captives`]), wherever they
    /// are. Refused when nobody could watch them.
    TakeCaptive { person: PersonId },
    /// Sell a person to a slaver ([`crate::slaver`]), with all that follows
    /// but the grave act.
    Sell { person: PersonId },
    /// Lay the body of `person` where the party is, killing them if they
    /// live ([`crate::burial`]). It is nobody's crime.
    LeaveBody { person: PersonId },
    /// Turn perilous roads on or off ([`World::perilous_roads`]).
    SetPerilousRoads { on: bool },
    /// Let nobody kill a person, or let anybody ([`crate::World::essential`]).
    SetEssential { person: PersonId, on: bool },
    /// Set or clear a world flag.
    SetFlag { flag: String, on: bool },
    /// Mark every open crime pardoned.
    PardonAllCrimes,
    /// Make a person know the litany and the names it speaks, or forget the
    /// litany alone.
    SetLitany { person: PersonId, on: bool },
    /// Set a skill's rank on a person's sheet, from 0 to [`MAX_RANK`],
    /// whatever their level and points.
    SetSkill {
        person: PersonId,
        skill: Skill,
        rank: u32,
    },
    /// Start a made-up tale of the player where the party is.
    StartTale { tone: Tone, size: u32 },
    /// Make everyone forget every tale.
    ForgetTales,
    /// Set the player's standing with a Beyond, from -1 to 3.
    SetFavor { beyond: Beyond, standing: i32 },
    /// Find the Apokruphal teaching of a Beyond.
    FindTeaching { beyond: Beyond },
    /// Find a text, by its key.
    FindText { text: String },
    /// Do the task that level 7 of a tongue asks for.
    ScholarTask { tongue: Tongue },
    /// Set how far a person has studied a tongue, from 0 to 7. What a linked
    /// tongue gives comes on top. Their last fluent tongue stays.
    SetTongue {
        person: PersonId,
        tongue: Tongue,
        level: u32,
    },
    /// Make a person know a spirit's name, or forget it.
    SetSpiritName {
        person: PersonId,
        mob: MobId,
        on: bool,
    },
    /// Pin the sky to a state, or with `None` give it back to the weather.
    SetWeather { sky: Option<SkyState> },
    /// Something meets the party now, as a road encounter does: `mob`, or
    /// with `None` whatever the road (or the ground underfoot) would draw
    /// today. A hostile group opens a fight. Refused in a fight.
    ForceEncounter { mob: Option<MobId> },
    /// End the fight at once, with no winner, as though it never went on:
    /// sheets keep what they had before it and the clock mode comes back.
    AbortFight,
}

impl World {
    pub(super) fn apply_debug(&mut self, debug: DebugCommand) -> Result<Vec<Event>, CommandError> {
        // A clock that is no time of day is refused before the note names
        // it, since the note writes out the date.
        if let DebugCommand::SetClock {
            date, hour, minute, ..
        } = &debug
        {
            check_clock(*date, *hour, *minute)?;
        }
        let note = debug_note(self, &debug);
        let mut events = match debug {
            DebugCommand::SetTravelMode { mode } => {
                if self.ride.is_some() {
                    return Err(CommandError::InCaravan);
                }
                self.change_travel_mode(mode)
            }
            DebugCommand::AdvanceMinutes { minutes } => {
                self.advance(minutes, AdvanceKind::Spend).events
            }
            DebugCommand::SetClock {
                date,
                hour,
                minute,
                simulate,
            } => self.debug_set_clock(date, hour, minute, simulate)?,
            DebugCommand::Teleport { place, site } => self.debug_teleport(place, site)?,
            DebugCommand::TeleportCell { cell } => self.debug_teleport_cell(cell)?,
            DebugCommand::SetStat {
                person,
                stat,
                value,
            } => {
                stat.set(self.debug_sheet(person)?, value);
                Vec::new()
            }
            DebugCommand::Heal { person } => {
                let who: Vec<PersonId> = match person {
                    Some(id) => vec![id],
                    None => self.party_ids(),
                };
                for id in who {
                    self.debug_sheet(id)?.rest_fully();
                }
                Vec::new()
            }
            DebugCommand::AddWound { person, severity } => {
                let sheet = self.debug_sheet(person)?;
                let wound = Wound::new(severity, sheet.resilience);
                sheet.wounds.push(wound);
                sheet.health = sheet.health.min(sheet.max_health());
                Vec::new()
            }
            DebugCommand::GiveItem { person, item } => {
                if item.name.trim().is_empty() {
                    return Err(CommandError::DebugRefused("the item has no name".into()));
                }
                self.debug_sheet(person)?.carry(item);
                Vec::new()
            }
            DebugCommand::TakeItem {
                person,
                name,
                count,
            } => {
                let sheet = self.debug_sheet(person)?;
                let supply = ItemType::ALL
                    .into_iter()
                    .find(|kind| kind.is_supply() && kind.label() == name);
                match supply {
                    Some(kind) => {
                        sheet.take(kind, count);
                    }
                    None => {
                        for _ in 0..count {
                            if sheet.take_named(&name).is_none() {
                                break;
                            }
                        }
                    }
                }
                Vec::new()
            }
            DebugCommand::Provision { days } => self.debug_provision(days)?,
            DebugCommand::SetFights { person, fights } => {
                self.person(person)
                    .ok_or(CommandError::UnknownPerson(person))?;
                self.people[person.index()].noncombatant = !fights;
                Vec::new()
            }
            DebugCommand::SetSpirits { person, spirits } => {
                self.set_spirits(person, spirits)?;
                Vec::new()
            }
            DebugCommand::SetBand {
                captain,
                hands,
                fighters,
            } => {
                self.set_band(captain, hands, fighters)?;
                Vec::new()
            }
            DebugCommand::ShowAct { act, to } => vec![Event::ActShown {
                done: crate::cares::Done { act, to: Some(to) },
            }],
            DebugCommand::OpenTalk { talk } => {
                if self.fight.is_some() || self.conversation.is_some() {
                    return Err(CommandError::DebugRefused("they are busy".into()));
                }
                self.open_talk(&talk)?
            }
            DebugCommand::ForgetTalks => {
                self.talks_told.clear();
                Vec::new()
            }
            DebugCommand::SetReason { person, reason } => {
                self.set_reason(person, reason)?;
                Vec::new()
            }
            DebugCommand::JoinParty { person } => {
                let p = self
                    .person(person)
                    .ok_or(CommandError::UnknownPerson(person))?;
                if p.is_player() {
                    return Err(CommandError::NotAnNpc);
                }
                if p.dead {
                    return Err(CommandError::DebugRefused("they are dead".into()));
                }
                if p.in_party {
                    return Err(CommandError::AlreadyInParty);
                }
                self.join_from_afar(person)?
            }
            DebugCommand::LeaveParty { person } => self.dismiss(person)?,
            DebugCommand::Revive { person } => {
                let p = self
                    .people
                    .get_mut(person.index())
                    .ok_or(CommandError::UnknownPerson(person))?;
                p.dead = false;
                p.died_on = None;
                self.bodies.retain(|body| body.person != person);
                self.marks.retain(|mark| mark.person != person);
                let p = &mut self.people[person.index()];
                let is_player = p.is_player();
                if let Some(sheet) = p.sheet.as_mut() {
                    sheet.health = sheet.health.max(1);
                }
                if is_player {
                    self.fallen = None;
                }
                Vec::new()
            }
            DebugCommand::SlayPylgrym => {
                let player = self.player_id().ok_or(CommandError::NoPlayer)?;
                if self.pylgrym_dead() {
                    return Err(CommandError::PylgrymDead);
                }
                let by = self
                    .fight
                    .as_ref()
                    .and_then(|active| crate::combat::winner_person(active, crate::combat::FOES));
                self.fallen = Some(self.how_the_pylgrym_fell(by, crate::combat::FOES));
                self.people[player.index()].dead = true;
                self.people[player.index()].died_on = Some(self.date);
                if let Some(active) = self.fight.take() {
                    self.time_mode = active.resume_mode;
                }
                vec![Event::Killed { person: player, by }]
            }
            DebugCommand::Capture { kind, by, away } => {
                if self.fight.is_some() {
                    return Err(CommandError::InFight);
                }
                if self.is_held() {
                    return Err(CommandError::Held);
                }
                let player = self.player_id();
                let with = self.going().into_iter();
                let with = with.filter(|id| Some(*id) != player && !away.contains(id));
                let with = with.collect();
                let sentence = self
                    .sentence_at(self.party_at)
                    .filter(|_| kind == crate::captivity::CaptorKind::Law);
                self.hold(kind, by, with, sentence)
            }
            DebugCommand::TakeCaptive { person } => {
                let guard = self.can_take_captive(person)?;
                self.bind(person, guard, false);
                let by = self.player_id();
                vec![Event::Captured { person, by }]
            }
            DebugCommand::Sell { person } => self.sell_to_someone(person)?,
            DebugCommand::LeaveBody { person } => {
                let known = self.person(person);
                let known = known.ok_or(CommandError::UnknownPerson(person))?;
                if known.is_player() {
                    return Err(CommandError::NotAnNpc);
                }
                if self.is_essential(person) {
                    return Err(CommandError::Essential(person));
                }
                let companion = known.in_party;
                let events = if known.dead {
                    Vec::new()
                } else {
                    self.die(person, None, false)
                };
                self.leave_body(person, companion, false);
                events
            }
            DebugCommand::MeetRobbers => {
                if self.fight.is_some() {
                    return Err(CommandError::InFight);
                }
                let journey = self.journey.ok_or(CommandError::NotOnARoad)?;
                let met = self.hold_up(journey.from, journey.to);
                met.ok_or(CommandError::DebugRefused("nobody robs here".into()))?
            }
            DebugCommand::MeetGuards => {
                let at = self.party_at;
                let from = self.neighbours(at).first().map(|(place, _)| *place);
                let from = from.ok_or(CommandError::NotWanted)?;
                let gate = self.guarded_gate(at).ok_or(CommandError::NotWanted)?;
                if !self.is_wanted_at(at) {
                    return Err(CommandError::NotWanted);
                }
                let mut events = self.debug_teleport(at, Some(gate))?;
                events.extend(self.stop_at_gate(from));
                events
            }
            DebugCommand::LetGo => {
                if !self.is_held() {
                    return Err(CommandError::NotHeld);
                }
                let mut events = Vec::new();
                self.go_free(crate::captivity::Freedom::LetGo, &mut events);
                events
            }
            DebugCommand::SetPerilousRoads { on } => {
                self.perilous_roads = on;
                Vec::new()
            }
            DebugCommand::SetEssential { person, on } => {
                let key = self
                    .person(person)
                    .ok_or(CommandError::UnknownPerson(person))?
                    .key
                    .clone();
                if on {
                    self.essential.insert(key);
                } else {
                    self.essential.remove(&key);
                }
                Vec::new()
            }
            DebugCommand::SetFlag { flag, on } => {
                let flag = flag.trim().to_string();
                if flag.is_empty() {
                    return Err(CommandError::DebugRefused("the flag has no name".into()));
                }
                if on {
                    self.flags.insert(flag);
                } else {
                    self.flags.remove(&flag);
                }
                Vec::new()
            }
            DebugCommand::SetLitany { person, on } => {
                let sheet = self.debug_sheet(person)?;
                if on {
                    sheet.learn_litany();
                } else {
                    sheet.litany = false;
                }
                Vec::new()
            }
            DebugCommand::SetSkill {
                person,
                skill,
                rank,
            } => {
                if rank > MAX_RANK {
                    return Err(CommandError::DebugRefused("there is no such rank".into()));
                }
                let skills = &mut self.debug_sheet(person)?.skills;
                if rank == 0 {
                    skills.remove(&skill);
                } else {
                    skills.insert(skill, rank);
                }
                Vec::new()
            }
            DebugCommand::StartTale { tone, size } => {
                let key = format!("debug-{}", self.tales.len());
                let at = self.party_at;
                Vec::from_iter(self.start_tale(&key, "did something of note", at, tone, size))
            }
            DebugCommand::ForgetTales => {
                self.tales.clear();
                Vec::new()
            }
            DebugCommand::SetFavor { beyond, standing } => {
                self.favor.pin(beyond, standing);
                Vec::new()
            }
            DebugCommand::FindText { text } => self.find_text(&text)?,
            DebugCommand::ScholarTask { tongue } => Vec::from_iter(self.do_scholar_task(tongue)),
            DebugCommand::FindTeaching { beyond } => self.find_teaching(beyond),
            DebugCommand::SetTongue {
                person,
                tongue,
                level,
            } => {
                if level > SCHOLAR {
                    return Err(CommandError::DebugRefused("there is no such level".into()));
                }
                let sheet = self.debug_sheet(person)?;
                if level < FLUENT && sheet.tongues == [tongue] {
                    return Err(CommandError::DebugRefused(
                        "that is the only tongue they speak".into(),
                    ));
                }
                sheet.set_tongue_level(tongue, level);
                Vec::new()
            }
            DebugCommand::SetSpiritName { person, mob, on } => {
                if !crate::mob::is_spirit(&mob) {
                    return Err(CommandError::DebugRefused("that is not a spirit".into()));
                }
                let sheet = self.debug_sheet(person)?;
                if on {
                    sheet.learn_spirit_name(mob);
                } else {
                    sheet.spirit_names.retain(|known| *known != mob);
                }
                Vec::new()
            }
            DebugCommand::PardonAllCrimes => {
                for crime in &mut self.crimes {
                    if crime.status == CrimeStatus::Open {
                        crime.status = CrimeStatus::Pardoned;
                    }
                }
                Vec::new()
            }
            DebugCommand::SetWeather { sky } => {
                self.weather_override = sky;
                Vec::new()
            }
            DebugCommand::ForceEncounter { mob } => self.debug_encounter(mob)?,
            DebugCommand::AbortFight => {
                let active = self.fight.take().ok_or(CommandError::DebugRefused(
                    "there is no fight to end".into(),
                ))?;
                self.time_mode = active.resume_mode;
                Vec::new()
            }
        };
        events.insert(0, Event::DebugApplied { what: note });
        Ok(events)
    }

    fn debug_provision(&mut self, days: u32) -> Result<Vec<Event>, CommandError> {
        let player = self.player_id().ok_or(CommandError::NoPlayer)?;
        let mut needs = self.camp_needs();
        needs.tents = u32::MAX;
        let supplies = [
            (ItemType::Food, needs.people, "ration"),
            (ItemType::Water, needs.people, "water"),
            (ItemType::Wood, needs.fires(), "firewood"),
        ];
        let goods = |key: &str, count: u32| {
            let mut item = trade_book().good(key)?.item.clone();
            item.count = count;
            (count > 0).then_some(item)
        };
        let mut given = Vec::new();
        for (kind, each, key) in supplies {
            for sheet in (self.people.iter_mut())
                .filter(|person| person.in_party)
                .filter_map(|person| person.sheet.as_mut())
            {
                sheet.take(kind, u32::MAX);
            }
            given.extend(goods(key, each.saturating_mul(days)));
        }
        given.extend(goods(
            TENT,
            needs.tents().saturating_sub(self.tents_carried()),
        ));
        for item in given {
            self.debug_sheet(player)?.carry(item);
        }
        let wagons = wagons_needed(needs.people);
        if wagons == 0 || self.ride.is_some() {
            return Ok(Vec::new());
        }
        for _ in self.wagons_at_hand()..wagons {
            self.wagons.push(Wagon {
                stands: Some(self.party_spot()),
                ..Wagon::default()
            });
        }
        for _ in self.party_animals(OX).count() as u32..wagons * WAGON_OXEN {
            self.give_animal(&MobId::new(OX), player);
        }
        Ok(self.change_travel_mode(TravelMode::Caravan))
    }

    fn debug_sheet(&mut self, id: PersonId) -> Result<&mut Character, CommandError> {
        self.people
            .get_mut(id.index())
            .ok_or(CommandError::UnknownPerson(id))?
            .sheet
            .as_mut()
            .ok_or(CommandError::DebugRefused(
                "they have no character sheet".into(),
            ))
    }

    fn debug_set_clock(
        &mut self,
        date: Date,
        hour: u32,
        minute: u32,
        simulate: bool,
    ) -> Result<Vec<Event>, CommandError> {
        let now = self.absolute_minute();
        let then = date.minute_of(hour, minute);
        if simulate && then > now {
            let mut events = Vec::new();
            let mut left = then - now;
            while left > 0 {
                let step = left.min(u64::from(u32::MAX)) as u32;
                events.extend(self.advance(step, AdvanceKind::Spend).events);
                left -= u64::from(step);
            }
            return Ok(events);
        }
        self.date = date;
        self.hour = hour;
        self.minute = minute;
        self.second = 0;
        self.walked_this_minute = false;
        self.town_walk = None;
        self.npc_walks.clear();
        let mut events = Vec::new();
        self.captivity_tick(&mut events);
        Ok(events)
    }

    fn debug_teleport(
        &mut self,
        place: PlaceId,
        site: Option<SiteId>,
    ) -> Result<Vec<Event>, CommandError> {
        if self.fight.is_some() {
            return Err(CommandError::InFight);
        }
        if self.is_held() {
            return Err(CommandError::Held);
        }
        let target = self.place(place).ok_or(CommandError::UnknownPlace(place))?;
        if let Some(site) = site {
            if target.site(site).is_none() {
                return Err(CommandError::UnknownSite(site));
            }
        }
        let site = site.or_else(|| target.gate_for(None));
        self.conversation = None;
        self.conversation_node = None;
        self.conversation_hub = None;
        self.end_ride(crate::caravan::RideOver::Left);
        self.journey = None;
        self.off_road = None;
        self.strike_camp();
        self.town_walk = None;
        self.party_at = place;
        for person in self.people.iter_mut().filter(|person| person.in_party) {
            person.at = place;
        }
        self.party_site = site;
        self.party_pos = None;
        self.party_pos = self.party_cell().map(CellPos::at_cell);
        let mut events = vec![Event::Arrived {
            at: place,
            on: self.date,
        }];
        for person in self.recruit_offers() {
            events.push(Event::RecruitOffered {
                person,
                at: place,
                on: self.date,
            });
        }
        Ok(events)
    }

    fn debug_teleport_cell(&mut self, cell: (u32, u32)) -> Result<Vec<Event>, CommandError> {
        if self.fight.is_some() {
            return Err(CommandError::InFight);
        }
        if self.journey.is_some() || self.off_road.is_some() {
            return Err(CommandError::OnTheRoad);
        }
        let place = self
            .place(self.party_at)
            .ok_or(CommandError::UnknownPlace(self.party_at))?;
        let grid = place.grid.as_ref().ok_or(CommandError::NoTownGrid)?;
        if cell.0 >= grid.width() || cell.1 >= grid.depth() {
            return Err(CommandError::OffGrid);
        }
        if !grid.walkable(cell.0, cell.1) {
            return Err(CommandError::NotWalkable);
        }
        let site = place.site_at_cell(cell);
        self.town_walk = None;
        self.party_pos = Some(CellPos::at_cell(cell));
        self.party_site = site;
        Ok(Vec::new())
    }

    fn debug_encounter(&mut self, mob: Option<MobId>) -> Result<Vec<Event>, CommandError> {
        if self.fight.is_some() {
            return Err(CommandError::InFight);
        }
        let (from, to) = match (self.journey, self.off_road) {
            (_, Some(off)) => (off.left.from, off.left.to),
            (Some(journey), None) => (journey.from, journey.to),
            (None, None) => (self.party_at, self.party_at),
        };
        let met = match mob {
            Some(id) => {
                let def = crate::mob::mob(&id).ok_or(CommandError::UnknownMob(id.clone()))?;
                let (fewest, most) = def.group;
                Some((def, fewest.max(1).min(most.max(1))))
            }
            None => self.road_mobs(u64::from(from.0), u64::from(to.0)),
        };
        let mut events = vec![Event::RoadEncounter {
            from,
            to,
            on: self.date,
        }];
        let Some((def, count)) = met else {
            return Ok(events);
        };
        events.push(Event::MobsMet {
            mob: def.id.clone(),
            count,
            hostile: def.hostile,
        });
        if def.hostile {
            // A fight breaks off a conversation, as a teleport does.
            self.conversation = None;
            self.conversation_node = None;
            self.conversation_hub = None;
            let cause = FightCause::Encounter {
                mob: def.id.clone(),
            };
            events.extend(self.begin_mob_fight(cause, def, Some(count))?);
        }
        Ok(events)
    }
}

/// Refuses a clock that is no day of the year or no time of day.
fn check_clock(date: Date, hour: u32, minute: u32) -> Result<(), CommandError> {
    if date.day_of_year >= DAYS_PER_YEAR {
        return Err(CommandError::DebugRefused(format!(
            "day {} is past the end of the year",
            date.day_of_year
        )));
    }
    if hour >= HOURS_PER_DAY || minute >= MINUTES_PER_HOUR {
        return Err(CommandError::DebugRefused(format!(
            "{hour}:{minute:02} is not a time of day"
        )));
    }
    Ok(())
}

/// A line for the log saying what the dev menu did, named before it
/// changes anything.
fn debug_note(world: &World, debug: &DebugCommand) -> String {
    let who = |id: &PersonId| {
        world
            .person(*id)
            .map_or_else(|| format!("person {}", id.0), |p| p.name.clone())
    };
    match debug {
        DebugCommand::AdvanceMinutes { minutes } => format!("clock run on {minutes} minutes"),
        DebugCommand::SetClock {
            date,
            hour,
            minute,
            simulate,
        } => format!(
            "clock set to {date} {hour:02}:{minute:02}{}",
            if *simulate && date.minute_of(*hour, *minute) > world.absolute_minute() {
                " (simulated)"
            } else {
                ""
            }
        ),
        DebugCommand::Teleport { place, .. } => {
            format!("party moved to {}", world.place_name(*place))
        }
        DebugCommand::TeleportCell { cell } => format!("party moved to cell {:?}", cell),
        DebugCommand::SetStat {
            person,
            stat,
            value,
        } => format!("{}'s {} set to {value}", who(person), stat.name()),
        DebugCommand::Heal { person: Some(id) } => format!("{} healed", who(id)),
        DebugCommand::Heal { person: None } => "party healed".into(),
        DebugCommand::AddWound { person, severity } => {
            format!("{} given a {severity:?} wound", who(person))
        }
        DebugCommand::SetTravelMode { mode } => format!("the party travels {}", mode.name()),
        DebugCommand::GiveItem { person, item } => {
            format!("{} given {} {}", who(person), item.count, item.name)
        }
        DebugCommand::TakeItem {
            person,
            name,
            count,
        } => format!("{count} {name} taken from {}", who(person)),
        DebugCommand::Provision { days } => format!("the company has stores for {days} days"),
        DebugCommand::SetFights { person, fights } => {
            let verb = if *fights { "fights" } else { "never fights" };
            format!("{} {verb}", who(person))
        }
        DebugCommand::SetSpirits { person, spirits } => {
            format!("{}'s spirits set to {spirits}", who(person))
        }
        DebugCommand::SetBand {
            captain,
            hands,
            fighters,
        } => format!("{hands} hands and {fighters} guards under {}", who(captain)),
        DebugCommand::OpenTalk { talk } => format!("the talk {talk} opened"),
        DebugCommand::ForgetTalks => "every talk can be told again".into(),
        DebugCommand::ShowAct { act, to } => format!("{}, before {}", act.name(), who(to)),
        DebugCommand::SetReason { person, reason } => {
            let reason = reason.as_ref().map(|reason| format!("{reason:?}"));
            let reason = reason.unwrap_or_else(|| "nothing".to_string());
            format!("{} follows for {reason}", who(person))
        }
        DebugCommand::JoinParty { person } => format!("{} joins the party", who(person)),
        DebugCommand::LeaveParty { person } => format!("{} leaves the party", who(person)),
        DebugCommand::Revive { person } => format!("{} revived", who(person)),
        DebugCommand::SlayPylgrym => "the Pylgrym slain".into(),
        DebugCommand::Capture { kind, .. } => format!("held: {}", kind.name().to_lowercase()),
        DebugCommand::LetGo => "let go".into(),
        DebugCommand::TakeCaptive { person } => format!("{} taken captive", who(person)),
        DebugCommand::Sell { person } => format!("{} sold", who(person)),
        DebugCommand::LeaveBody { person } => format!("the body of {} laid here", who(person)),
        DebugCommand::MeetRobbers => "met robbers".into(),
        DebugCommand::MeetGuards => "met the guards at the gate".into(),
        DebugCommand::SetPerilousRoads { on: true } => "perilous roads on".into(),
        DebugCommand::SetPerilousRoads { on: false } => "perilous roads off".into(),
        DebugCommand::SetEssential { person, on: true } => {
            format!("nobody may kill {}", who(person))
        }
        DebugCommand::SetEssential { person, on: false } => {
            format!("anyone may kill {}", who(person))
        }
        DebugCommand::SetFlag { flag, on: true } => format!("flag {flag} set"),
        DebugCommand::SetFlag { flag, on: false } => format!("flag {flag} cleared"),
        DebugCommand::SetLitany { person, on: true } => {
            format!("{} knows the litany", who(person))
        }
        DebugCommand::SetLitany { person, on: false } => {
            format!("{} forgets the litany", who(person))
        }
        DebugCommand::SetSkill {
            person,
            skill,
            rank,
        } => format!("{} set to rank {rank} in {}", who(person), skill.name()),
        DebugCommand::StartTale { tone, size } => {
            format!("a tale of size {size}, {}, started here", tone.name())
        }
        DebugCommand::SetFavor { beyond, standing } => {
            format!("standing with {} set to {standing}", beyond.title())
        }
        DebugCommand::FindText { text } => format!("the text \"{text}\" found"),
        DebugCommand::ScholarTask { tongue } => {
            format!("the Scholar's task of {} done", tongue.name())
        }
        DebugCommand::FindTeaching { beyond } => {
            format!("the Apokruphal teaching of {} found", beyond.title())
        }
        DebugCommand::ForgetTales => "every tale forgotten".into(),
        DebugCommand::SetTongue {
            person,
            tongue,
            level,
        } => format!("{} set to {level} in {}", who(person), tongue.name()),
        DebugCommand::SetSpiritName { person, mob, on } => format!(
            "{} {} the name of {}",
            who(person),
            if *on { "knows" } else { "forgets" },
            mob.name()
        ),
        DebugCommand::PardonAllCrimes => "every open crime pardoned".into(),
        DebugCommand::SetWeather { sky: Some(sky) } => format!("sky pinned to {sky:?}"),
        DebugCommand::SetWeather { sky: None } => "sky given back to the weather".into(),
        DebugCommand::ForceEncounter { mob: Some(mob) } => {
            format!("encounter forced: {}", mob.name())
        }
        DebugCommand::ForceEncounter { mob: None } => "encounter forced".into(),
        DebugCommand::AbortFight => "fight ended".into(),
    }
}
