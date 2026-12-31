//! Journeys along roads, and the encounters that stop them.

use super::*;

impl World {
    pub(super) fn travel(
        &mut self,
        to: PlaceId,
        ordered: GameMinutes,
    ) -> Result<Vec<Event>, CommandError> {
        if ordered.is_zero() {
            return Err(CommandError::NoHours);
        }
        let (journey, starting) = self.journey_toward(to)?;
        let left = journey.length - journey.walked;
        let mode = self.travel_mode;
        // The order stops at the destination, so it is never longer than the
        // time the rest of the road takes in this mode.
        let time = ordered.min(mode.time_for(Terrain::Road, left));
        if time.is_zero() && starting {
            return Err(CommandError::AlreadyThere);
        }
        // Turned around at the very start of the road, no time passes: the
        // party is back at the gate.
        self.go_along(journey, starting, time, left)
    }

    /// Walks the road toward `to` until `target` of it is walked (C2 step
    /// 35): [`Command::WalkRoad`].
    pub(super) fn walk_road(
        &mut self,
        to: PlaceId,
        target: Distance,
    ) -> Result<Vec<Event>, CommandError> {
        if self.ride.is_some() {
            return Err(CommandError::InCaravan);
        }
        if self.travel_mode != TravelMode::OnFoot {
            return Err(CommandError::NotOnFoot);
        }
        let (journey, starting) = self.journey_toward(to)?;
        if target > journey.length || target < journey.walked {
            return Err(CommandError::NotAlongRoad);
        }
        if target == journey.walked {
            if !starting {
                if target == journey.length {
                    // Turned around at the very start of the road: back
                    // through the gate, with no distance to cover.
                    return self.go_along(journey, false, GameMinutes::new(0), Distance::ZERO);
                }
                return Err(CommandError::AlreadyThere);
            }
            // Out through the gate onto the road, no distance yet.
            let mut events = self.set_out(&journey)?;
            if self.town_walk.is_some() {
                return Ok(events);
            }
            self.party_site = None;
            self.party_pos = None;
            self.journey = Some(journey);
            events.push(Event::Departed {
                from: journey.from,
                to: journey.to,
                on: self.date,
            });
            return Ok(events);
        }
        let distance = target - journey.walked;
        let time = self.travel_mode.time_for(Terrain::Road, distance);
        self.go_along(journey, starting, time, distance)
    }

    /// Steps off the road, or on across country (C2 step 36):
    /// [`Command::StepOffRoad`].
    pub(super) fn step_off_road(
        &mut self,
        cell: crate::space::WorldCell,
        quarters: u32,
        terrain: Terrain,
    ) -> Result<Vec<Event>, CommandError> {
        if self.ride.is_some() {
            return Err(CommandError::InCaravan);
        }
        if self.travel_mode != TravelMode::OnFoot {
            return Err(CommandError::NotOnFoot);
        }
        if self.camped {
            return Err(CommandError::StillCamped);
        }
        let per_minute = crate::offroad::QUARTERS_PER_MINUTE;
        let mut off = match (self.off_road, self.journey) {
            (Some(off), _) => off,
            (None, Some(journey)) => crate::world::OffRoad {
                cell,
                stepped_off: Some(cell),
                left: journey,
                carry: 0,
                last_encounter_roll: journey.last_encounter_roll,
            },
            (None, None) => return Err(CommandError::NotOnARoad),
        };
        let total = off.carry + quarters;
        let minutes = total / per_minute;
        let activity = Activity::Travel {
            mode: TravelMode::OnFoot,
            terrain,
        };
        if !self.can_afford_fatigue(activity, minutes) {
            return Err(CommandError::TooTired);
        }
        off.cell = cell;
        off.carry = total % per_minute;
        self.journey = None;
        self.off_road = Some(off);
        self.activity = activity;
        let moved = self.advance(minutes, AdvanceKind::Pass);
        self.activity = Activity::Idle;
        Ok(moved.events)
    }

    /// Takes a road from open country, or from the road under way where the
    /// two meet: [`Command::JoinRoad`]. The day's encounter roll carries
    /// over, so changing roads never rolls a second one.
    pub(super) fn join_road(
        &mut self,
        from: PlaceId,
        to: PlaceId,
        walked: Distance,
    ) -> Result<Vec<Event>, CommandError> {
        if self.ride.is_some() {
            return Err(CommandError::InCaravan);
        }
        if self.camped {
            return Err(CommandError::StillCamped);
        }
        let last_encounter_roll = match (self.off_road, self.journey) {
            (Some(off), _) => off.last_encounter_roll,
            (None, Some(journey)) => journey.last_encounter_roll,
            (None, None) => return Err(CommandError::NotOffRoad),
        };
        let road = *self
            .road_between(from, to)
            .ok_or(CommandError::NoRoad { from, to })?;
        if walked >= road.length {
            return Err(CommandError::NotAlongRoad);
        }
        self.journey = Some(Journey {
            from,
            to,
            length: road.length,
            walked,
            encounter_chance: road.encounter_chance,
            last_encounter_roll,
        });
        self.off_road = None;
        Ok(Vec::new())
    }

    /// The first crossing on the road between two places that the party's
    /// mode cannot use now, as a refusal.
    pub(crate) fn closed_crossing(&self, a: PlaceId, b: PlaceId) -> Option<CommandError> {
        self.crossings_on(a, b)
            .find(|crossing| !crossing.open_to(self.travel_mode))
            .map(|closed| CommandError::CrossingClosed(closed.key.clone()))
    }

    /// The journey an order toward `to` walks: the one under way, or a new
    /// one from the party's place, and whether it is new. An order toward
    /// the place the journey set out from turns it around. Nothing is
    /// changed.
    pub(super) fn journey_toward(&self, to: PlaceId) -> Result<(Journey, bool), CommandError> {
        if self.camped {
            return Err(CommandError::StillCamped);
        }
        if self.place(to).is_none() {
            return Err(CommandError::UnknownPlace(to));
        }
        if let Some(journey) = self.journey {
            if journey.to == to {
                return Ok((journey, false));
            }
            if journey.from == to {
                if self.ride.is_some() {
                    return Err(CommandError::InCaravan);
                }
                return Ok((
                    Journey {
                        from: journey.to,
                        to: journey.from,
                        walked: journey.length - journey.walked,
                        ..journey
                    },
                    false,
                ));
            }
            return Err(CommandError::OnTheRoad);
        }
        let here = self.party_at;
        if here == to {
            return Err(CommandError::AlreadyThere);
        }
        if self.ride.is_some() && self.next_caravan_stop() != Some(to) {
            return Err(CommandError::InCaravan);
        }
        // `Road` is `Copy`, so this takes a copy and stops borrowing `self`.
        let road = *self
            .road_between(here, to)
            .ok_or(CommandError::NoRoad { from: here, to })?;
        // ASSUMPTION: only setting out is checked; a crossing that
        // closes while the party is on the road does not stop it yet.
        if let Some(closed) = self.closed_crossing(here, to) {
            return Err(closed);
        }
        // Only setting out is checked, never a journey under way, so losing
        // a companion or a horse on the road strands nobody.
        let (load, limit) = (self.party_load(), self.party_load_limit());
        if load > limit {
            return Err(CommandError::Overloaded { load, limit });
        }
        Ok((
            Journey {
                from: here,
                to,
                length: road.length,
                walked: Distance::ZERO,
                encounter_chance: road.encounter_chance,
                last_encounter_roll: None,
            },
            true,
        ))
    }

    /// Before a journey sets out: walks the party, in game time, to the
    /// gate of its town that faces the road, if it is not standing there
    /// (Casimir, 10 Dec 2026: travel starts only from a gate or a road
    /// cell). In a place with no grid, or with no gate on the road's side,
    /// the party sets out from where it is.
    pub(super) fn set_out(&mut self, journey: &Journey) -> Result<Vec<Event>, CommandError> {
        let to_key = self.place(journey.to).map(|place| place.key.clone());
        let Some(place) = self.place(journey.from) else {
            return Ok(Vec::new());
        };
        let Some(grid) = place.grid.as_ref() else {
            return Ok(Vec::new());
        };
        let Some(gate) = place.gate_for(to_key.as_deref()) else {
            return Ok(Vec::new());
        };
        let Some(gate_cell) = place.site_cell(gate) else {
            return Ok(Vec::new());
        };
        let Some(start) = self.party_cell() else {
            return Ok(Vec::new());
        };
        if start == gate_cell && self.town_walk.is_none() {
            return Ok(Vec::new());
        }
        let path = grid
            .path(start, gate_cell)
            .ok_or(CommandError::Unreachable)?;
        let walk = TownWalk {
            path,
            walked: 0,
            from: match &self.town_walk {
                Some(walk) => walk.from,
                None => self.party_site,
            },
            to: Some(gate),
            carry: 0,
        };
        let minutes = walk_minutes(walk.steps());
        let mut events = self.cross_cliff(start, gate_cell)?;
        self.town_walk = Some(walk);
        self.party_site = None;
        self.party_pos = Some(CellPos::at_cell(start));
        events.extend(match minutes {
            0 => self.finish_town_walk(),
            _ => self.advance(minutes, AdvanceKind::Spend).events,
        });
        Ok(events)
    }

    /// Moves the party along `journey` for `time`, at most `limit` further:
    /// sets out first if the journey is new, then spends the time with
    /// fatigue by the minute, and arrives if the road's end is reached. A
    /// road encounter stops it early.
    pub(super) fn go_along(
        &mut self,
        journey: Journey,
        starting: bool,
        time: GameMinutes,
        limit: Distance,
    ) -> Result<Vec<Event>, CommandError> {
        let mode = self.travel_mode;
        let activity = Activity::Travel {
            mode,
            terrain: Terrain::Road,
        };
        if !self.can_afford_fatigue(activity, time.minutes()) {
            return Err(CommandError::TooTired);
        }
        let Journey {
            from,
            to,
            length,
            walked,
            ..
        } = journey;

        let mut events = Vec::new();
        if starting {
            self.hold_caravan();
            events.extend(self.set_out(&journey)?);
            if self.town_walk.is_some() {
                // Something stopped the walk to the gate; the party has not
                // set out.
                return Ok(events);
            }
            events.push(Event::Departed {
                from,
                to,
                on: self.date,
            });
            self.party_site = None;
            self.party_pos = None;
            self.town_walk = None;
        }
        // The journey is stored before the clock moves, so the pause hook
        // can see the road this order is walking.
        self.journey = Some(journey);

        // Fatigue accrues by the minute while the clock moves, so a pause
        // that stops the order early pays only for the minutes travelled.
        self.activity = activity;
        let moved = self.advance(time.minutes(), AdvanceKind::Pass);
        self.activity = Activity::Idle;
        let spent_time = GameMinutes::new(moved.minutes);
        let fatigue = self.member_fatigue();
        events.extend(moved.events);

        let distance = mode.distance_in(Terrain::Road, spent_time).min(limit);
        let walked = walked + distance;
        let left = length - walked;
        let reached: Vec<Distance> = self
            .leaguestones_along(journey)
            .filter(|&at| journey.walked < at && at <= walked)
            .collect();
        for at in reached {
            events.push(Event::LeaguestoneReached { back: walked - at });
        }
        events.push(Event::Traveled {
            from,
            to,
            distance,
            left,
            time: spent_time,
            on: self.date,
            hour: self.hour,
            minute: self.minute,
            fatigue,
        });

        if !left.is_zero() {
            if let Some(journey) = self.journey.as_mut() {
                journey.walked = walked;
            }
            return Ok(events);
        }

        self.journey = None;
        self.party_at = to;
        for person in self.people.iter_mut().filter(|person| person.in_party) {
            person.at = to;
        }
        events.push(Event::Arrived {
            at: to,
            on: self.date,
        });
        let from_key = self.place(from).map(|place| place.key.clone());
        self.party_site = self
            .place(to)
            .and_then(|place| place.gate_for(from_key.as_deref()));
        self.party_pos = self.party_cell().map(CellPos::at_cell);
        if let Some(gate) = self.party_site {
            events.push(Event::EnteredBy {
                at: to,
                gate,
                on: self.date,
            });
        }
        events.extend(self.stop_at_gate(from));
        if self.ride.is_some_and(|ride| ride.to == to) {
            events.extend(self.end_ride(crate::caravan::RideOver::Arrived));
            events.extend(self.settle_animals());
        } else {
            self.hold_caravan();
        }
        for person in self.recruit_offers() {
            events.push(Event::RecruitOffered {
                person,
                at: to,
                on: self.date,
            });
        }
        Ok(events)
    }

    /// The daily chance out of 100 of an encounter where the party stands
    /// off the road: its biome table's `wild_chance`, or
    /// [`crate::offroad::OFF_ROAD_ENCOUNTER_CHANCE`].
    pub fn off_road_chance(&self) -> u32 {
        self.off_road_biome()
            .and_then(|biome| crate::encounter::encounter_tables().get(biome))
            .and_then(|table| table.wild_chance)
            .unwrap_or(crate::offroad::OFF_ROAD_ENCOUNTER_CHANCE)
    }

    /// Once for each calendar day a travel or wait spends on the road.
    pub(super) fn road_encounter_pause(&mut self, kind: AdvanceKind) -> Option<Event> {
        match kind {
            AdvanceKind::Pass => {}
            AdvanceKind::Elapsed | AdvanceKind::Spend => return None,
        }
        // One thing at a time: whoever fights as they walk meets nobody else.
        if self.fight.is_some() {
            return None;
        }
        if let Some(off) = self.off_road {
            // Off the road (C2 step 36): the same one roll a day, at the
            // biome's wild chance. ASSUMPTION: it is reported as an
            // encounter on the road the party left; what is met comes from
            // the biome under the party (World::road_mobs).
            if off.last_encounter_roll == Some(self.date) {
                return None;
            }
            if let Some(o) = self.off_road.as_mut() {
                o.last_encounter_roll = Some(self.date);
            }
            return self
                .road_encounter_roll(
                    u64::from(off.left.from.0),
                    u64::from(off.left.to.0),
                    self.off_road_chance(),
                )
                .then_some(Event::RoadEncounter {
                    from: off.left.from,
                    to: off.left.to,
                    on: self.date,
                });
        }
        let journey = self.journey?;
        if journey.last_encounter_roll == Some(self.date) {
            return None;
        }
        if let Some(j) = self.journey.as_mut() {
            j.last_encounter_roll = Some(self.date);
        }
        if self.road_encounter_roll(
            u64::from(journey.from.0),
            u64::from(journey.to.0),
            journey.encounter_chance,
        ) {
            Some(Event::RoadEncounter {
                from: journey.from,
                to: journey.to,
                on: self.date,
            })
        } else {
            None
        }
    }
}
