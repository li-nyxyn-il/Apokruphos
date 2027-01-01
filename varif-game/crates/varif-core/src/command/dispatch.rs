//! Handing each command to the code that applies it.

use super::*;

impl World {
    pub(super) fn apply_command(&mut self, command: Command) -> Result<Vec<Event>, CommandError> {
        let command = match command {
            Command::Debug(debug) => return self.apply_debug(debug),
            // Before the checks below, as any of them means it has started.
            Command::ConfigurePlayer(setup) => return self.configure_player(setup),
            other => other,
        };
        if self.pylgrym_dead() {
            return Err(CommandError::PylgrymDead);
        }
        if self.fight.is_some() {
            let hands = matches!(command, Command::Equip { .. } | Command::Unequip { .. });
            if hands && self.fight_goes_on_live() {
                return self.change_hands(command);
            }
            let open = match command {
                Command::SubmitPlans { .. } | Command::AutoResolve => !self.fights_live(),
                Command::ChooseFate { .. } | Command::PayBloodPrice => true,
                Command::RememberFlag { .. } => true,
                // In real time the party fights where it walks.
                Command::WalkRoad { .. }
                | Command::JoinRoad { .. }
                | Command::StepOffRoad { .. }
                | Command::StepInTown { .. } => self.fights_live(),
                _ => false,
            };
            if !open {
                return Err(CommandError::InFight);
            }
        }
        // A deal is struck while talking to the merchant, and a party can put
        // something down to make room for what it buys.
        if let Some(speaker) = self.conversation {
            let allowed = match &command {
                Command::Say { .. }
                | Command::EndConversation
                | Command::Drop { .. }
                | Command::RememberFlag { .. } => true,
                Command::Trade { person, .. } => *person == speaker,
                _ => false,
            };
            if !allowed {
                return Err(CommandError::InConversation);
            }
        }
        if self.is_barred() && !open_while_barred(&command) {
            return Err(CommandError::Stopped);
        }
        // Being held stands in for the checks of the road below: the party
        // can be held on one.
        if self.is_held() {
            if !open_to_a_captive(&command) {
                return Err(CommandError::Held);
            }
        } else if self.off_road.is_some()
            && matches!(command, Command::Travel { .. } | Command::WalkRoad { .. })
        {
            return Err(CommandError::OffTheRoad);
        }
        if !self.is_held()
            && (self.journey.is_some() || self.off_road.is_some())
            && !matches!(
                command,
                Command::Travel { .. }
                    | Command::WalkRoad { .. }
                    | Command::StepOffRoad { .. }
                    | Command::JoinRoad { .. }
                    | Command::MakeCamp
                    | Command::PitchCamp { .. }
                    | Command::RoughHalt
                    | Command::Rest
                    | Command::Study { .. }
                    | Command::StudyText { .. }
                    | Command::BecomeScholar { .. }
                    | Command::RaiseSkill { .. }
                    | Command::Adhere { .. }
                    | Command::PackUp
                    | Command::Wait { .. }
                    | Command::Step
                    | Command::SetTimeMode { .. }
                    | Command::SetTimeScale { .. }
                    | Command::SetTravelMode { .. }
                    | Command::LeaveCaravan
                    | Command::SetHostility { .. }
                    | Command::SetFactionHead { .. }
                    | Command::AssignRole { .. }
                    | Command::RemoveRole { .. }
                    | Command::SetFactionActive { .. }
                    | Command::RecordCrime(..)
                    | Command::ResolveCrime { .. }
                    | Command::SetAttitude { .. }
                    | Command::Equip { .. }
                    | Command::Unequip { .. }
                    | Command::Use { .. }
                    | Command::Drop { .. }
                    | Command::Reveal { .. }
                    | Command::Unmark { .. }
                    | Command::SetCrossingState { .. }
                    | Command::SetSchedule { .. }
                    | Command::JoinFaction { .. }
                    | Command::LeaveFaction { .. }
                    | Command::FormFaction { .. }
                    | Command::Kill { .. }
                    | Command::Attack { .. }
                    | Command::StartQuest { .. }
                    | Command::SetQuestStage { .. }
                    | Command::AbandonQuest { .. }
                    // A fight met on the road is fought there (C5), and
                    // the party can hunt along the way.
                    | Command::SubmitPlans { .. }
                    | Command::AutoResolve
                    | Command::ChooseFate { .. }
                    | Command::Hunt { .. }
                    | Command::MeetMobs { .. }
                    | Command::Gather { .. }
                    | Command::FillFlasks
                    | Command::CatchRain
                    | Command::ReadLeaguestone { .. }
                    | Command::Harvest { .. }
                    | Command::Tame { .. }
                    | Command::Ride { .. }
                    | Command::LiftHaunt { .. }
                    | Command::SpeakRite { .. }
                    | Command::SetWatch { .. }
                    | Command::SetJob { .. }
                    | Command::SitWith { .. }
                    | Command::ListenAtFire
                    | Command::DoAtNight { .. }
                    // Only the company is near on a road.
                    | Command::Interact { .. }
                    | Command::Say { .. }
                    | Command::EndConversation
                    | Command::GoWith { .. }
                    | Command::SendOut { .. }
                    | Command::PlanErrand { .. }
                    | Command::MeetErrands
                    | Command::WaitForErrand
                    | Command::LetBandGo { .. }
                    | Command::HandBandOver { .. }
                    | Command::Captive(..)
                    | Command::AnswerGuards(..)
                    | Command::AnswerRobbers(..)
                    | Command::AnswerCompanion(..)
                    | Command::Captives { .. }
                    | Command::TendDead { .. }
                    | Command::LeaveCamp { .. }
                    | Command::JoinCamp
                    | Command::SendForCamp
                    | Command::PutInCharge { .. }
                    | Command::RememberFlag { .. }
            )
        {
            return Err(CommandError::OnTheRoad);
        }
        match command {
            Command::Travel { to, time } => self.travel(to, time),
            Command::WalkRoad { to, walked } => self.walk_road(to, walked),
            Command::StepOffRoad {
                cell,
                quarters,
                terrain,
            } => self.step_off_road(cell, quarters, terrain),
            Command::JoinRoad { from, to, walked } => self.join_road(from, to, walked),
            Command::StepInTown { cell, quarters } => self.step_in_town(cell, quarters),
            Command::SetTravelMode { mode } => {
                if self.ride.is_some() {
                    return Err(CommandError::InCaravan);
                }
                if let Some(missing) = self.missing_for(mode) {
                    return Err(CommandError::CannotTravel(missing));
                }
                Ok(self.change_travel_mode(mode))
            }
            Command::LeaveCaravan => self.leave_caravan(),
            Command::Walk { to } => self.walk(to),
            Command::MoveTo { cell } => self.move_to(cell),
            Command::MakeCamp => self.make_camp(),
            Command::PitchCamp { layout } => self.pitch_camp(layout),
            Command::RoughHalt => self.halt_rough(),
            Command::Rest => self.rest(),
            Command::Sleep => self.sleep(),
            Command::Study { tongue } => self.study(tongue),
            Command::StudyText { text } => {
                let events = self.study_text(&text)?;
                Ok(self.pass_hours(events, TEXT_HOURS))
            }
            Command::BecomeScholar { tongue } => {
                let events = self.become_scholar(tongue)?;
                Ok(self.pass_hours(events, SCHOLAR_HOURS))
            }
            Command::DoPenance => self.do_penance(),
            Command::Adhere { beyond } => self.adhere(beyond),
            Command::Renounce => {
                let (events, hours) = self.renounce()?;
                Ok(self.pass_hours(events, hours))
            }
            Command::PerformProfaneRite { beyond } => {
                let events = self.perform_profane_rite(beyond)?;
                Ok(self.pass_hours(events, RITE_HOURS))
            }
            Command::RaiseSkill { skill } => {
                let raised = self.raise_player_skill(skill);
                raised
                    .map(|event| vec![event])
                    .map_err(CommandError::SkillLocked)
            }
            Command::PackUp => self.pack_up(),
            Command::WriteJournal { text } => self.write_journal(text),
            Command::AddPlace { name, length } => self.add_place(name, length),
            Command::Recruit { person } => self.recruit(person),
            Command::SetHostility {
                from,
                toward,
                index,
            } => self.set_hostility(from, toward, index),
            Command::SetFactionHead { faction, person } => self.set_faction_head(faction, person),
            Command::AssignRole {
                faction,
                role,
                person,
            } => self.assign_role(faction, role, person),
            Command::RemoveRole {
                faction,
                role,
                person,
            } => self.remove_role(faction, role, person),
            Command::SetFactionActive { faction, active } => {
                self.set_faction_active(faction, active)
            }
            Command::RecordCrime(report) => self.record_crime(report),
            Command::ResolveCrime { id, status } => self.resolve_crime(id, status),
            Command::SetAttitude { person, index } => self.set_attitude(person, index),
            Command::Equip { item, slot, who } => self.equip(item, slot, who),
            Command::Unequip { slot, who } => self.unequip(slot, who),
            Command::Drop { item, count } => self.drop_item(item, count),
            Command::Use { item } => self.use_item(item),
            Command::Reveal { knowledge } => self.learn(&knowledge, RevealSource::Direct),
            Command::Unmark { key } => self.unmark(&key),
            Command::SetCrossingState { crossing, state } => {
                self.set_crossing_state(crossing, state)
            }
            Command::Interact { person } => self.interact(person),
            Command::Trade { person, buy, sell } => self.trade(person, buy, sell),
            Command::Say { line } => self.say(line),
            Command::EndConversation => self.end_conversation(),
            Command::SetSchedule { person, schedule } => self.set_schedule(person, schedule),
            Command::Wait { hours } => self.wait(hours),
            Command::Step => self.step(),
            Command::SetTimeMode { mode } => self.set_time_mode(mode),
            Command::SetTimeScale { scale } => self.set_time_scale(scale),
            Command::JoinFaction { faction, role } => self.join_faction(faction, role),
            Command::LeaveFaction { faction } => self.leave_faction(faction),
            Command::FormFaction {
                key,
                name,
                kind,
                parent,
            } => self.form_faction(key, name, kind, parent),
            Command::Kill { person, by } => self.kill(person, by),
            Command::Attack { person, by } => self.attack(person, by),
            Command::BeginFight { person } => self.player_attacks(person),
            Command::SubmitPlans { plans } => self.submit_plans(plans),
            Command::AutoResolve => self.auto_resolve(),
            Command::ChooseFate { fighter, fate } => self.choose_fate(fighter, fate),
            Command::PayBloodPrice => self.pay_blood_price(),
            Command::Hunt { mob, count } => self.hunt(&mob, count),
            Command::MeetMobs { mob, count } => self.meet_mobs(&mob, count),
            Command::Gather { cell, prop, supply } => self.gather(cell, &prop, supply),
            Command::FillFlasks => self.fill_flasks(),
            Command::CatchRain => self.catch_rain(),
            Command::ReadLeaguestone { key } => self.read_leaguestone(&key),
            Command::Harvest { carcass } => self.harvest(carcass),
            Command::Tame { mob, who } => self.tame(&mob, who),
            Command::Ride { name } => self.ride_animal(&name),
            Command::LiftHaunt { spirit } => self.lift_haunt(spirit),
            Command::SetWatch { watcher } => self.set_watch(watcher),
            Command::SetJob { person, job } => self.set_job(person, job),
            Command::SitWith { person } => self.spend_on_talk(Some(person)),
            Command::ListenAtFire => self.spend_on_talk(None),
            Command::DoAtNight { quest, deed } => self.do_at_night(&quest, &deed),
            Command::GoWith { people } => self.choose_who_goes(&people),
            Command::SendOut { people, task } => self.send_out(&people, task),
            Command::PlanErrand { leader, plan } => self.plan_errand(leader, plan),
            Command::MeetErrands => Ok(Vec::new()),
            Command::WaitForErrand => self.wait_for_errand(),
            Command::SpeakRite { speaker, spirit } => self.speak_rite(speaker, spirit),
            Command::Captive(choice) => self.captive(choice),
            Command::AnswerGuards(choice) => self.answer_guards(choice),
            Command::AnswerRobbers(choice) => self.answer_robbers(choice),
            Command::AnswerCompanion(answer) => self.answer_companion(answer),
            Command::Captives { person, deal } => self.deal_with_captive(person, deal),
            Command::TendDead { person, tend } => self.tend_dead(person, tend),
            Command::LeaveCamp { split } => self.leave_camp(split),
            Command::JoinCamp => self.join_camp(),
            Command::SendForCamp => self.send_for_camp(),
            Command::PutInCharge { person } => self.put_in_charge(person),
            Command::Hire {
                captain,
                hands,
                fighters,
            } => self.hire(captain, hands, fighters),
            Command::LetBandGo { captain } => self.let_band_go(captain),
            Command::HandBandOver { from, to } => self.hand_band_over(from, to),
            Command::StartQuest { quest } => self.start_quest(&quest),
            Command::SetQuestStage { quest, stage } => self.set_quest_stage(&quest, &stage),
            Command::AbandonQuest { quest } => self.abandon_quest(&quest),
            Command::RememberFlag { flag } => {
                let flag = flag.trim();
                if !flag.is_empty() {
                    self.flags.insert(flag.to_string());
                }
                Ok(Vec::new())
            }
            // Taken off before the checks above, in `apply_command`.
            Command::ConfigurePlayer(_) => unreachable!("setting up the player returns early"),
            Command::Debug(_) => unreachable!("debug commands return early"),
        }
    }
}
