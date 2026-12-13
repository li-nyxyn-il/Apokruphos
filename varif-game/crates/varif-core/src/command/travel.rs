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
        if self.camped {
            return Err(CommandError::StillCamped);
        }
        if self.place(to).is_none() {
            return Err(CommandError::UnknownPlace(to));
        }

        let (from, length, walked, encounter_chance, last_encounter_roll, starting) =
            if let Some(journey) = self.journey {
                if journey.to != to {
                    return Err(CommandError::OnTheRoad);
                }
                (
                    journey.from,
                    journey.length,
                    journey.walked,
                    journey.encounter_chance,
                    journey.last_encounter_roll,
                    false,
                )
            } else {
                let here = self.party_at;
                if here == to {
                    return Err(CommandError::AlreadyThere);
                }
                // `Road` is `Copy`, so this takes a copy and stops borrowing `self`.
                let road = *self
                    .road_between(here, to)
                    .ok_or(CommandError::NoRoad { from: here, to })?;
                // ASSUMPTION: only setting out is checked; a crossing that
                // closes while the party is on the road does not stop it yet.
                if let Some(closed) = self
                    .crossings_on(here, to)
                    .find(|crossing| !crossing.open_to(self.travel_mode))
                {
                    return Err(CommandError::CrossingClosed(closed.key.clone()));
                }
                (
                    here,
                    road.length,
                    Distance::ZERO,
                    road.encounter_chance,
                    None,
                    true,
                )
            };

        let left = length - walked;
        let mode = self.travel_mode;
        // The order stops at the destination, so it is never longer than the
        // time the rest of the road takes in this mode.
        let time = ordered.min(mode.time_for(Terrain::Road, left));
        if time.is_zero() {
            return Err(CommandError::AlreadyThere);
        }
        let activity = Activity::Travel {
            mode,
            terrain: Terrain::Road,
        };
        if !self.can_afford_fatigue(activity, time.minutes()) {
            return Err(CommandError::TooTired);
        }

        let mut events = Vec::new();
        if starting {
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
        self.journey = Some(Journey {
            from,
            to,
            length,
            walked,
            encounter_chance,
            last_encounter_roll,
        });

        // Fatigue accrues by the minute while the clock moves, so a pause
        // that stops the order early pays only for the minutes travelled.
        self.activity = activity;
        let moved = self.advance(time.minutes(), AdvanceKind::Pass);
        self.activity = Activity::Idle;
        let spent_time = GameMinutes::new(moved.minutes);
        let fatigue = self.member_fatigue();
        events.extend(moved.events);

        let distance = mode.distance_in(Terrain::Road, spent_time).min(left);
        let walked = walked + distance;
        let left = length - walked;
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
        for person in self.recruit_offers() {
            events.push(Event::RecruitOffered {
                person,
                at: to,
                on: self.date,
            });
        }
        Ok(events)
    }

    /// Once for each calendar day a travel or wait spends on the road.
    pub(super) fn road_encounter_pause(&mut self, kind: AdvanceKind) -> Option<Event> {
        match kind {
            AdvanceKind::Pass => {}
            AdvanceKind::Elapsed | AdvanceKind::Spend => return None,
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
