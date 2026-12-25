//! Advancing the clock in minutes and seconds, waiting, and its modes.

use super::*;

impl World {
    /// The one place the date, hour, or minute changes.
    ///
    /// `minutes` is how far the caller asked the clock to move.
    /// [`AdvanceKind::Elapsed`] does nothing in turn-based mode, and nothing
    /// while the clock is paused. Nothing moves it once the Pylgrym is dead.
    /// [`AdvanceKind::Spend`] and
    /// [`AdvanceKind::Pass`] always spend time. A pass on the road stops at a
    /// road encounter and does not spend the rest. [`World::pause_hook`] is
    /// where a later event stops this same function.
    ///
    /// Every minute that moves also walks the party along the town walk in
    /// progress, [`WALK_CELLS_PER_MINUTE`] cells a minute, and finishes the
    /// walk with [`Event::Walked`] or [`Event::ReachedCell`] when it arrives.
    /// NPCs walking across a town move at the same pace, and on each new
    /// hour the NPCs whose schedule moves them to another site set off. The
    /// rest idle where they are ([`crate::idle`]).
    pub fn advance(&mut self, minutes: u32, kind: AdvanceKind) -> ClockAdvance {
        if minutes == 0 || self.elapsed_is_idle(kind) || self.pylgrym_dead() {
            return ClockAdvance {
                minutes: 0,
                events: Vec::new(),
                stopped: false,
            };
        }
        self.start_journey(self.date);
        if matches!(kind, AdvanceKind::Spend | AdvanceKind::Pass) {
            self.clock_paused = false;
        }

        let mut left = minutes;
        let mut moved = 0;
        let mut events = Vec::new();
        let mut stopped = false;
        while left > 0 {
            let step = self.minutes_before_pause_check(kind, left);
            self.pass_minutes(step, &mut events);
            moved += step;
            left -= step;
            if let Some(event) = self.pause_hook(kind) {
                let robbers = match &event {
                    Event::RoadEncounter { from, to, .. } => self.robbers_turn_up(*from, *to),
                    _ => None,
                };
                if let Some(robbers) = robbers {
                    events.push(event);
                    events.extend(robbers);
                    self.clock_paused = true;
                    stopped = true;
                    break;
                }
                let met = match &event {
                    Event::RoadEncounter { from, to, .. } => {
                        self.road_mobs(u64::from(from.0), u64::from(to.0))
                    }
                    _ => None,
                };
                events.push(event);
                self.clock_paused = true;
                stopped = true;
                if let Some((def, count)) = met {
                    events.push(Event::MobsMet {
                        mob: def.id.clone(),
                        count,
                        hostile: def.hostile,
                    });
                    if def.hostile && self.guarded_by_caravan() {
                        events.push(Event::CaravanDefended {
                            mob: def.id.clone(),
                            count,
                        });
                    } else if def.hostile {
                        let cause = FightCause::Encounter {
                            mob: def.id.clone(),
                        };
                        if let Ok(began) = self.begin_mob_fight(cause, def, Some(count)) {
                            events.extend(began);
                        }
                    }
                }
                break;
            }
            // A haunting spirit that has come back attacks once the night
            // is over (combat spec 9.1).
            if let Some(attack) = self.haunt_attack() {
                events.extend(attack);
                self.clock_paused = true;
                stopped = true;
                break;
            }
        }
        if !self.in_command {
            let more = self.run_quests(&events);
            events.extend(more);
            let deeds = self.record_deeds(&events);
            events.extend(deeds);
        }
        ClockAdvance {
            minutes: moved,
            events,
            stopped,
        }
    }

    /// True when this call is passive time that the mode or the pause ignores.
    pub(super) fn elapsed_is_idle(&self, kind: AdvanceKind) -> bool {
        match kind {
            AdvanceKind::Elapsed => self.time_mode != TimeMode::RealTime || self.clock_paused,
            AdvanceKind::Spend | AdvanceKind::Pass => false,
        }
    }

    /// How many of the next `within` minutes to move before [`World::pause_hook`].
    ///
    /// On a road, travel and wait check at midnight, which is once for each
    /// calendar day the order spends there. A later event can stop sooner by
    /// returning a smaller step from here.
    pub(super) fn minutes_before_pause_check(&self, kind: AdvanceKind, within: u32) -> u32 {
        let on_the_road = match kind {
            AdvanceKind::Pass => self.journey.is_some() || self.off_road.is_some(),
            AdvanceKind::Elapsed | AdvanceKind::Spend => false,
        };
        if on_the_road {
            within.min(self.minutes_until_midnight())
        } else {
            within
        }
    }

    /// An event that needs the player at the current moment, if one is due.
    ///
    /// A road encounter during travel or wait is the one event that stops the
    /// clock today. A later event stops this same function by returning here.
    pub(super) fn pause_hook(&mut self, kind: AdvanceKind) -> Option<Event> {
        if let Some(event) = self.road_encounter_pause(kind) {
            return Some(event);
        }
        None
    }

    /// Adds minutes to the clock. Crossing 60 rolls the hour. Crossing 24
    /// hours rolls the date and records [`Event::DayPassed`]. Reaching noon
    /// turns the sky to the coming night. Callers do not bump the date or the
    /// hour themselves.
    pub(super) fn add_minutes(&mut self, minutes: u32, events: &mut Vec<Event>) {
        if minutes == 0 {
            return;
        }
        let day = u64::from(HOURS_PER_DAY) * u64::from(MINUTES_PER_HOUR);
        let now = u64::from(self.hour) * u64::from(MINUTES_PER_HOUR) + u64::from(self.minute);
        let total = now + u64::from(minutes);
        for _ in 0..noons_crossed(now, total) {
            self.sky.turn();
        }
        let days = (total / day) as u32;
        let rest = total % day;
        self.hour = (rest / u64::from(MINUTES_PER_HOUR)) as u32;
        self.minute = (rest % u64::from(MINUTES_PER_HOUR)) as u32;
        for _ in 0..days {
            self.date = self.date.next_day();
            events.push(Event::DayPassed { date: self.date });
            self.payday(events);
            self.camp_day();
            self.strangers_forget();
            self.heal_wounds(1, None, events);
            self.settle_seats(events);
            self.count_mountain_night();
        }
        self.spoil_carcasses(events);
        if let Some(missed) = self.miss_caravan() {
            events.push(missed);
            events.extend(self.settle_animals());
        }
        events.extend(self.lose_wagons());
        self.captivity_tick(events);
        self.camp_tick(events);
        self.settle_bands(events);
    }

    /// Moves the clock `minutes`, at most to the next hour at a time, and
    /// everyone walking in a town with it. On each new hour the NPCs whose
    /// schedule now puts them at another site set off for it. Splitting at
    /// the hours adds no pause checks and draws no random numbers.
    pub(super) fn pass_minutes(&mut self, minutes: u32, events: &mut Vec<Event>) {
        // If real-time seconds already finished a town walk earlier in this
        // minute, charge that minute's walking fatigue before clearing it.
        if std::mem::take(&mut self.walked_this_minute) && self.town_walk.is_none() {
            self.accrue_fatigue(
                Activity::Travel {
                    mode: TravelMode::OnFoot,
                    terrain: Terrain::Road,
                },
                self.world_time(),
                1,
            );
        }
        let mut left = minutes;
        while left > 0 {
            let chunk = left.min(MINUTES_PER_HOUR - self.minute);
            let from = self.world_time();
            self.add_minutes(chunk, events);
            self.accrue_fatigue(self.activity, from, chunk);
            // Walking across a town is walking: on foot, as on a road.
            let walking = self.town_walk_minutes_left().min(chunk);
            self.accrue_fatigue(
                Activity::Travel {
                    mode: TravelMode::OnFoot,
                    terrain: Terrain::Road,
                },
                from,
                walking,
            );
            self.walk_for(chunk, events);
            // While the party steps over the ground a front end moves people.
            if !self.stepping {
                self.people_move(chunk * SECONDS_PER_MINUTE);
            }
            left -= chunk;
            if self.minute == 0 {
                self.start_npc_walks();
            }
        }
    }

    /// Real time to the second: moves the clock `seconds` game seconds,
    /// already scaled by the host, and every town walk with it, second by
    /// second. Each time the seconds make a minute, the minute passes as
    /// [`World::advance`] would pass it, except that the walking in it was
    /// done already: the party's fatigue for the minute, and the NPCs who
    /// set off on a new hour.
    ///
    /// Like [`AdvanceKind::Elapsed`], this does nothing in turn-based mode
    /// or while the clock is paused. Seconds split over many calls make the
    /// same world as the same seconds in one call.
    pub fn advance_seconds(&mut self, seconds: u32) -> ClockAdvance {
        let mut events = Vec::new();
        let mut minutes = 0;
        if self.elapsed_is_idle(AdvanceKind::Elapsed) || self.pylgrym_dead() {
            return ClockAdvance {
                minutes,
                events,
                stopped: false,
            };
        }
        if seconds > 0 {
            self.start_journey(self.date);
        }
        let mut left = seconds;
        while left > 0 {
            // Up to the end of this minute. A save that holds a second past
            // the minute still ends it on the next second.
            let room = SECONDS_PER_MINUTE.saturating_sub(self.second).max(1);
            let chunk = left.min(room);
            self.walk_seconds(chunk, &mut events);
            self.second += chunk;
            left -= chunk;
            if self.second >= SECONDS_PER_MINUTE {
                self.second = 0;
                self.end_walked_minute(&mut events);
                minutes += 1;
            }
        }
        if !self.in_command && (minutes > 0 || !events.is_empty()) {
            let more = self.run_quests(&events);
            events.extend(more);
            let deeds = self.record_deeds(&events);
            events.extend(deeds);
        }
        ClockAdvance {
            minutes,
            events,
            stopped: false,
        }
    }

    /// Jump the clock forward. Refuses 0 and anything above 24 without
    /// changing the world. On the road, [`World::advance`] stops at a road
    /// encounter and the remaining hours are not spent.
    pub(super) fn wait(&mut self, hours: u32) -> Result<Vec<Event>, CommandError> {
        if !(MIN_WAIT_HOURS..=MAX_WAIT_HOURS).contains(&hours) {
            return Err(CommandError::BadWait);
        }
        let moved = self.advance(hours_as_minutes(hours), AdvanceKind::Pass);
        let spent = moved.minutes / MINUTES_PER_HOUR;
        let mut events = moved.events;
        events.push(Event::Waited {
            hours: spent,
            on: self.date,
            hour: self.hour,
            minute: self.minute,
        });
        Ok(events)
    }

    /// Pass one hour. Turn-based time uses this when no other command spends it.
    pub(super) fn step(&mut self) -> Result<Vec<Event>, CommandError> {
        let moved = self.advance(hours_as_minutes(STEP_HOURS), AdvanceKind::Spend);
        let mut events = moved.events;
        events.push(Event::Stepped {
            on: self.date,
            hour: self.hour,
            minute: self.minute,
        });
        Ok(events)
    }

    pub(super) fn set_time_mode(&mut self, mode: TimeMode) -> Result<Vec<Event>, CommandError> {
        self.time_mode = mode;
        Ok(vec![Event::TimeModeChanged { mode }])
    }

    pub(super) fn set_time_scale(&mut self, scale: u32) -> Result<Vec<Event>, CommandError> {
        if !(MIN_TIME_SCALE..=MAX_TIME_SCALE).contains(&scale) {
            return Err(CommandError::BadTimeScale);
        }
        if self.time_scale == scale {
            return Ok(Vec::new());
        }
        self.time_scale = scale;
        Ok(vec![Event::TimeScaleChanged { scale }])
    }
}
