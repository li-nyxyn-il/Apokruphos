//! The debug commands, by family: each family applies its own.

use super::*;

impl World {
    /// Applies a debug command that sets the travel mode, the clock or where the party is.
    pub(super) fn debug_time_and_place(
        &mut self,
        debug: DebugCommand,
    ) -> Result<Vec<Event>, CommandError> {
        Ok(match debug {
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
            _ => unreachable!("debug_time_and_place is only called for its own commands"),
        })
    }

    /// Applies a debug command that changes a sheet, wounds, items, provisions, fights, spirits or a band.
    pub(super) fn debug_sheet_and_gear(
        &mut self,
        debug: DebugCommand,
    ) -> Result<Vec<Event>, CommandError> {
        Ok(match debug {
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
            _ => unreachable!("debug_sheet_and_gear is only called for its own commands"),
        })
    }

    /// Applies a debug command about talk, the party, captivity, robbers, guards or who is essential.
    pub(super) fn debug_people(&mut self, debug: DebugCommand) -> Result<Vec<Event>, CommandError> {
        Ok(match debug {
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
            _ => unreachable!("debug_people is only called for its own commands"),
        })
    }

    /// Applies a debug command about flags, litanies, skills, tales, favour, texts, tongues, crimes, the weather or a fight.
    pub(super) fn debug_knowledge_and_world(
        &mut self,
        debug: DebugCommand,
    ) -> Result<Vec<Event>, CommandError> {
        Ok(match debug {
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
            _ => unreachable!("debug_knowledge_and_world is only called for its own commands"),
        })
    }
}
