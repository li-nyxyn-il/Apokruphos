//! Stepping through a bubble: on foot, in camp, on the road, in town, through a gate and across country.

use super::*;

impl Bubble {
    /// Steps the party one cell, to the next-door cell `to`, and moves the
    /// world with it (C2 step 35).
    ///
    /// The party walks where the ground lets it, and which road it is on
    /// follows from the cell it stands on:
    ///
    /// - **Along a road**, the step's new place along the road's line, as a
    ///   walk-minute of the road ([`Bubble::walked`]), goes to the world as
    ///   [`Command::WalkRoad`]: a step further along walks on, a step back
    ///   turns the party around, and a step onto the gate at either end
    ///   arrives. Most steps stay inside the same walk-minute and spend no
    ///   time; the minute is spent on the step that reaches the next one, so
    ///   a whole road walked cell by cell spends just the minutes, fatigue
    ///   and daily encounter rolls of fast-travelling it.
    /// - **Where roads meet**, a step onto a cell that only another road
    ///   runs through takes that road ([`Command::JoinRoad`]). While roads
    ///   share their cells, the party counts as on the first of them.
    /// - **Off the road** and across open country, a step is a
    ///   [`Command::StepOffRoad`], and a step onto any road takes it.
    /// - **In a town**, a step is a [`Command::StepInTown`]. A town is
    ///   entered and left by its gates.
    /// - **Riding** goes as walking does, and spends less time on the same
    ///   ground. A caravan keeps to orders on the map.
    /// - **In a camp** the party has pitched, a step goes anywhere in it that
    ///   nothing stands. The world hears nothing of it and no time passes.
    /// - **In a fight in real time** nothing holds the party back: one that
    ///   is camped, rides or has a caravan goes as in a camp, and as far as it
    ///   likes. The world still has it where the fight began.
    ///
    /// Then the bubble follows the party: when it steps into another chunk,
    /// that chunk becomes the middle, the chunks still in reach are kept and
    /// the new ones generated. If the world refuses the walk, the party does
    /// not move.
    pub fn step(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        to: WorldCell,
    ) -> Result<Vec<Event>, BubbleError> {
        self.step_paying(world, gen, to, None)
    }

    /// [`Bubble::step`], paying `quarters` of game time for a step off the
    /// road or across country in place of one whole cell's
    /// ([`step_quarters`]), when given. A front end walking freely pays for
    /// the distance it walked, so a diagonal costs what its straight length
    /// does, not the two cells it crosses. Steps along the road are paid by
    /// how far along the road's line they reach, as before.
    pub fn step_paying(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        to: WorldCell,
        quarters: Option<u32>,
    ) -> Result<Vec<Event>, BubbleError> {
        // The step's minutes pass for the clock, not for people's legs, or
        // they would hurry whenever the party walks ([`crate::idle`]).
        world.stepping = true;
        let stepped = self.take_step(world, gen, to, quarters);
        world.stepping = false;
        stepped
    }

    pub(super) fn take_step(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        to: WorldCell,
        quarters: Option<u32>,
    ) -> Result<Vec<Event>, BubbleError> {
        let on_foot = world.ride.is_none() && world.travel_mode == TravelMode::OnFoot;
        let fights = world.fights_live() && !on_foot && self.grid_cell(world, to).is_none();
        if world.camped || fights {
            return self.step_in_camp(world, gen, to, quarters);
        }
        if self.catch_up(world, gen)? {
            return Ok(Vec::new());
        }
        let here = self.party;
        if here.x.abs_diff(to.x) + here.y.abs_diff(to.y) != 1 {
            return Err(BubbleError::NotNextDoor);
        }
        // Every step is refused off foot, also those that cover no whole
        // walk-minute and so send the world nothing.
        // A walk inside a town is on foot whatever the party travels by.
        if self.grid_cell(world, to).is_none() {
            if world.ride.is_some() {
                return Err(BubbleError::Refused(CommandError::InCaravan));
            }
            if world.travel_mode == TravelMode::Caravan {
                return Err(BubbleError::Refused(CommandError::NotOnFoot));
            }
        }
        let (Some(from_cell), Some(to_cell)) = (self.cell(here), self.cell(to)) else {
            return Err(BubbleError::CannotStep(to));
        };
        if !cells_join(self.stood_on(here, from_cell), to_cell) {
            return Err(BubbleError::CannotStep(to));
        }
        // A rider pays less for the same ground.
        let rides = world.travel_mode == TravelMode::Horse && self.grid_cell(world, to).is_none();
        let quarters = if rides {
            let terrain = step_terrain(to_cell.1, gen.field().terrain(to.map_cell()));
            quarters
                .or_else(|| self.step_cost(gen, to))
                .map(|on_foot| quarters_by(TravelMode::Horse, terrain, on_foot))
        } else {
            quarters
        };
        let mut events = if world.off_road.is_some() {
            self.step_across_country(world, gen, to_cell, to, quarters)?
        } else {
            match self.road.clone() {
                Some(spot) => self.step_on_road(world, gen, &spot, to, to_cell, quarters)?,
                None => self.step_from_place(world, gen, to, to_cell, quarters)?,
            }
        };
        // The creatures live through the step at its price, on the road too,
        // where the world's own clock moves only on whole minutes.
        let passed = quarters
            .or_else(|| self.step_cost(gen, to))
            .unwrap_or_default();
        self.follow(world, gen);
        // One surprise a step: when the world stopped the party on the road,
        // the creatures wait.
        let stopped = events
            .iter()
            .any(|e| matches!(e, Event::RoadEncounter { .. } | Event::FightBegan { .. }));
        if !stopped {
            // Refused, the attacker is still there for the next step; the
            // party's own step stands.
            events.extend(self.live(world, passed).unwrap_or_default());
        }
        Ok(events)
    }

    pub(super) fn step_in_camp(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        to: WorldCell,
        quarters: Option<u32>,
    ) -> Result<Vec<Event>, BubbleError> {
        let here = self.party;
        if here.x.abs_diff(to.x) + here.y.abs_diff(to.y) != 1 {
            return Err(BubbleError::NotNextDoor);
        }
        let (Some(from_cell), Some(to_cell)) = (self.cell(here), self.cell(to)) else {
            return Err(BubbleError::CannotStep(to));
        };
        let camp = world.camp.as_ref();
        let taken = camp.is_some_and(|camp| camp.solid().any(|cell| cell == to));
        if taken || !cells_join(self.stood_on(here, from_cell), to_cell) {
            return Err(BubbleError::CannotStep(to));
        }
        let (halted, _) = party_cell(world, gen)?;
        let inside = |cell: WorldCell| match camp {
            Some(camp) => camp.in_its_grounds(cell),
            // A rough halt, or a camp from before camps were laid out.
            None => {
                let (x, y) = (cell.x - halted.x, cell.y - halted.y);
                x.pow(2) + y.pow(2) <= CAMP_GROUNDS.pow(2)
            }
        };
        // A chase leads out of the camp. From there the way is back, or round
        // whatever stands in it.
        let off = |cell: WorldCell| cell.x.abs_diff(halted.x).max(cell.y.abs_diff(halted.y));
        let back = !inside(here) && off(to) <= off(here);
        if !inside(to) && !back && !world.fights_live() {
            return Err(BubbleError::LeavesCamp);
        }
        let passed = quarters
            .or_else(|| self.step_cost(gen, to))
            .unwrap_or_default();
        self.party = to;
        self.follow(world, gen);
        self.live(world, passed)
    }

    /// The party's own cell as it stands on it. Travel across country and
    /// an old save know nothing of props, so either can leave the party in a
    /// tree's cell; it can always step out of one.
    pub(super) fn stood_on(&self, here: WorldCell, (height, flags): (i16, u8)) -> (i16, u8) {
        let (x, y) = here.in_chunk();
        let in_a_prop = self.chunk(here).is_some_and(|c| c.prop(x, y).is_some());
        (height, if in_a_prop { flags & !BLOCKED } else { flags })
    }

    pub(super) fn step_on_road(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        spot: &RoadSpot,
        to: WorldCell,
        to_cell: (i16, u8),
        quarters: Option<u32>,
    ) -> Result<Vec<Event>, BubbleError> {
        let on_road = to_cell.1 & ROAD != 0;
        let journey = world.journey.ok_or(BubbleError::Stale)?;
        if journey.from != spot.from || journey.to != spot.to {
            return Err(BubbleError::Stale);
        }
        let (track, reversed) = journey_track(world, gen, spot.from, spot.to)?;
        let (start, end) = track.ends();
        let (from_gate, to_gate) = if reversed { (end, start) } else { (start, end) };
        if to != from_gate && to != to_gate {
            if to_cell.1 & STAMP != 0 {
                if self.party != from_gate {
                    return self.enter_by_gate(world, gen, to);
                }
                // Back into the town the party has only just set out from.
                let mut events = world
                    .apply(Command::WalkRoad {
                        to: spot.from,
                        walked: journey.length,
                    })
                    .map_err(BubbleError::Refused)?;
                self.road = None;
                if !world.is_barred() {
                    events.extend(self.step_in_town(world, to, quarters)?);
                }
                return Ok(events);
            }
            let own = world_line(world, gen, spot.from, spot.to)?;
            if !on_road || !own.touches(to) {
                let others = if on_road {
                    open_lines(world, lines_at(world, gen, to))?
                } else {
                    Vec::new()
                };
                return match others.first() {
                    Some(line) => self.take_road(world, line, to),
                    None => self.step_off(world, gen, to_cell, to, quarters),
                };
            }
        }
        let line_length = track.length();
        let length = journey.length;
        let (along, target) = if to == to_gate {
            (line_length, length)
        } else if to == from_gate {
            (0, Distance::ZERO)
        } else {
            let near = if reversed {
                line_length - spot.along
            } else {
                spot.along
            };
            let on_line = track.along_of(to, near);
            let along = if reversed {
                line_length - on_line
            } else {
                on_line
            };
            (along, walked_for(along, line_length, length))
        };
        // A rider covers two walk-minutes of road in a minute, so an odd one
        // waits for the next.
        let ends = to == from_gate || to == to_gate;
        let behind = target
            .walk_minutes()
            .abs_diff(journey.walked.walk_minutes());
        let target = if world.travel_mode == TravelMode::Horse && !ends && behind == 1 {
            journey.walked
        } else {
            target
        };
        let command = if to == from_gate {
            // Back through the gate the party left by: turn around and walk
            // the rest of the way back.
            Some(Command::WalkRoad {
                to: spot.from,
                walked: length,
            })
        } else if target > journey.walked {
            Some(Command::WalkRoad {
                to: spot.to,
                walked: target,
            })
        } else if target < journey.walked {
            Some(Command::WalkRoad {
                to: spot.from,
                walked: length - target,
            })
        } else {
            None
        };
        let events = match command {
            Some(command) => world.apply(command).map_err(BubbleError::Refused)?,
            None => Vec::new(),
        };
        self.party = to;
        self.road = world.journey.map(|now| RoadSpot {
            from: now.from,
            to: now.to,
            along: if now.from == spot.from {
                along
            } else {
                line_length - along
            },
        });
        Ok(events)
    }

    /// Puts the bubble right when the world has moved the party without it:
    /// turned away at a gate, walked across the town by an order, or taken
    /// somewhere. Says whether the party stands somewhere else now.
    pub(super) fn catch_up(&mut self, world: &World, gen: &WorldGen) -> Result<bool, BubbleError> {
        let same_road = match (&self.road, world.journey) {
            (Some(spot), Some(now)) => (spot.from, spot.to) == (now.from, now.to),
            (None, None) => true,
            _ => false,
        };
        let in_a_grid = !world.away()
            && world
                .place(world.party_at)
                .is_some_and(|p| p.grid.is_some());
        if same_road && !in_a_grid && world.off_road.is_none() {
            return Ok(false);
        }
        let (cell, road) = party_cell(world, gen)?;
        self.road = road;
        if cell == self.party {
            return Ok(false);
        }
        self.party = cell;
        self.follow(world, gen);
        Ok(true)
    }

    /// The cell of the party's town grid that `cell` is, when the party is
    /// in a town and `cell` lies inside it.
    pub(super) fn grid_cell(&self, world: &World, cell: WorldCell) -> Option<(u32, u32)> {
        if world.away() {
            return None;
        }
        cell_of_grid(world.place(world.party_at)?.grid.as_ref()?, cell)
    }

    /// One step inside the party's town.
    pub(super) fn step_in_town(
        &mut self,
        world: &mut World,
        to: WorldCell,
        quarters: Option<u32>,
    ) -> Result<Vec<Event>, BubbleError> {
        let cell = self
            .grid_cell(world, to)
            .ok_or(BubbleError::CannotStep(to))?;
        let events = world
            .apply(Command::StepInTown {
                cell,
                quarters: quarters.unwrap_or(step_quarters(Terrain::Road)),
            })
            .map_err(BubbleError::Refused)?;
        self.party = to;
        Ok(events)
    }

    /// A step while at a place: across its town, or out of it. Out of a town
    /// is by a gate only. The step takes a road that leaves here if it goes
    /// onto one, and otherwise goes out into open country, with the first
    /// road out by this gate as the one it left.
    pub(super) fn step_from_place(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        to: WorldCell,
        to_cell: (i16, u8),
        quarters: Option<u32>,
    ) -> Result<Vec<Event>, BubbleError> {
        if self.grid_cell(world, to).is_some() {
            return self.step_in_town(world, to, quarters);
        }
        let here = self.party;
        let from = world.party_at;
        let place = world.place(from).ok_or(BubbleError::NotInWorld(from))?;
        let from_key = place.key.clone();
        let gate = match &place.grid {
            Some(grid) => Some(
                cell_of_grid(grid, here)
                    .and_then(|cell| gate_at(place, cell))
                    .ok_or(BubbleError::CannotStep(to))?,
            ),
            None => None,
        };
        let on_road = if to_cell.1 & ROAD != 0 {
            lines_at(world, gen, to)
        } else {
            Vec::new()
        };
        // The roads out of here that run through the cell. A town's start at
        // the gate the party stands in.
        let leaving: Vec<&RoadLine> = on_road
            .iter()
            .copied()
            .filter(|line| match gate {
                Some(_) => {
                    (line.from == from_key && line.start() == here)
                        || (line.to == from_key && line.end() == here)
                }
                None => line.from == from_key || line.to == from_key,
            })
            .collect();
        if !leaving.is_empty() {
            let line = open_lines(world, leaving)?[0];
            let (track, reversed) = (RoadTrack::of(line), line.from != from_key);
            let toward = if reversed { &line.from } else { &line.to };
            let dest = place_id(world, toward).ok_or(BubbleError::NotInWorld(from))?;
            let line_length = track.length();
            let on_line = track.along_of(to, if reversed { line_length } else { 0 });
            let along = if reversed {
                line_length - on_line
            } else {
                on_line
            };
            let length = world
                .road_between(from, dest)
                .ok_or(BubbleError::NoRoadShape { from, to: dest })?
                .length;
            let walked = walked_for(along, line_length, length);
            let events = world
                .apply(Command::WalkRoad { to: dest, walked })
                .map_err(BubbleError::Refused)?;
            self.party = to;
            self.road = world.journey.map(|now| RoadSpot {
                from: now.from,
                to: now.to,
                along,
            });
            return Ok(events);
        }
        // Open country, or a road that only passes by.
        let dest = world
            .neighbours(from)
            .into_iter()
            .map(|(other, _)| other)
            .find(|&other| {
                let key = world.place(other).map(|p| p.key.as_str());
                gate.is_none() || place.gate_for(key) == gate
            })
            .ok_or(BubbleError::CannotStep(to))?;
        // Both commands or neither, so a refused step leaves the party in
        // the town.
        let (mut after, mut moved) = (world.clone(), self.clone());
        let mut events = after
            .apply(Command::WalkRoad {
                to: dest,
                walked: Distance::ZERO,
            })
            .map_err(BubbleError::Refused)?;
        events.extend(moved.step_off(&mut after, gen, to_cell, to, quarters)?);
        if let Some(line) = on_road.first() {
            if after.fight.is_none() {
                events.extend(moved.take_road(&mut after, line, to)?);
            }
        }
        (*world, *self) = (after, moved);
        Ok(events)
    }

    /// Takes the road of `line` at `to`, one of its cells: from open country,
    /// or from the road under way. The party walks on the way it was going:
    /// along the line as it ran when it was on it already, otherwise away
    /// from the nearer end. At either end of the line the party arrives.
    pub(super) fn take_road(
        &mut self,
        world: &mut World,
        line: &RoadLine,
        to: WorldCell,
    ) -> Result<Vec<Event>, BubbleError> {
        let track = RoadTrack::of(line);
        let line_length = track.length();
        let on_line = track.nearest(to);
        let before = line
            .touches(self.party)
            .then(|| track.nearest(self.party))
            .filter(|&before| before != on_line);
        let forward = before.map_or(2 * on_line <= line_length, |before| before < on_line);
        let end = |key: &str| place_id(world, key).ok_or(BubbleError::CannotStep(to));
        let (start_id, end_id) = (end(&line.from)?, end(&line.to)?);
        let (from, toward, along) = if forward {
            (start_id, end_id, on_line)
        } else {
            (end_id, start_id, line_length - on_line)
        };
        let length = world
            .road_between(from, toward)
            .ok_or(BubbleError::NoRoadShape { from, to: toward })?
            .length;
        let mut events = world
            .apply(Command::JoinRoad {
                from,
                to: toward,
                walked: walked_for(along, line_length, length),
            })
            .map_err(BubbleError::Refused)?;
        let arriving = [(line.start(), start_id), (line.end(), end_id)]
            .into_iter()
            .find_map(|(cell, id)| (cell == to).then_some(id));
        if let Some(at) = arriving {
            // Too tired for the last minute, the party stands at the end of
            // the road without having come in.
            events.extend(
                world
                    .apply(Command::WalkRoad {
                        to: at,
                        walked: length,
                    })
                    .unwrap_or_default(),
            );
        }
        self.party = to;
        self.road = world.journey.map(|now| RoadSpot {
            from: now.from,
            to: now.to,
            along: if now.from == from {
                along
            } else {
                line_length - along
            },
        });
        Ok(events)
    }

    /// Into a town from outside, when `to` is one of its gates: by the last
    /// minute of a road that comes in there.
    pub(super) fn enter_by_gate(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        to: WorldCell,
    ) -> Result<Vec<Event>, BubbleError> {
        let (at, gate) = (0..world.places.len() as u32)
            .map(PlaceId)
            .find_map(|id| {
                let place = world.place(id)?;
                let cell = cell_of_grid(place.grid.as_ref()?, to)?;
                Some((id, gate_at(place, cell)?))
            })
            .ok_or(BubbleError::CannotStep(to))?;
        let mut roads: Vec<PlaceId> = world
            .neighbours(at)
            .into_iter()
            .map(|(other, _)| other)
            .filter(|&other| {
                let key = world.place(other).map(|p| p.key.as_str());
                world.place(at).and_then(|p| p.gate_for(key)) == Some(gate)
            })
            .collect();
        // The road the party is on or left, when it comes in here.
        let last = world.journey.or(world.off_road.map(|off| off.left));
        roads.sort_by_key(|&other| !last.is_some_and(|j| j.from == other || j.to == other));
        let mut refused = BubbleError::CannotStep(to);
        for from in roads {
            if let Some(closed) = world.closed_crossing(from, at) {
                refused = BubbleError::Refused(closed);
                continue;
            }
            let length = world
                .road_between(from, at)
                .map_or(1, |r| r.length.walk_minutes());
            let mut after = world.clone();
            let mut events = after
                .apply(Command::JoinRoad {
                    from,
                    to: at,
                    walked: Distance::from_walk_minutes(length.saturating_sub(1)),
                })
                .map_err(BubbleError::Refused)?;
            events.extend(
                after
                    .apply(Command::WalkRoad {
                        to: at,
                        walked: Distance::from_walk_minutes(length),
                    })
                    .map_err(BubbleError::Refused)?,
            );
            *world = after;
            let (cell, road) = party_cell(world, gen)?;
            (self.party, self.road) = (cell, road);
            return Ok(events);
        }
        Err(refused)
    }

    /// Sets out from the party's town on the road to `toward`, as
    /// [`Command::WalkRoad`] does with nothing walked yet: walking to the
    /// gate that faces the road first if the party is not standing at it.
    /// The party then stands on the road's first cell, its gate. Needed
    /// where roads leave a town by the same gate along the same cells, and
    /// open to any road with a shape.
    pub fn set_out(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        toward: PlaceId,
    ) -> Result<Vec<Event>, BubbleError> {
        if self.road.is_some() || world.journey.is_some() {
            return Err(BubbleError::Stale);
        }
        let from = world.party_at;
        let (track, reversed) = journey_track(world, gen, from, toward)?;
        let (start, end) = track.ends();
        let events = world
            .apply(Command::WalkRoad {
                to: toward,
                walked: Distance::ZERO,
            })
            .map_err(BubbleError::Refused)?;
        self.party = if reversed { end } else { start };
        self.road = world.journey.map(|now| RoadSpot {
            from: now.from,
            to: now.to,
            along: 0,
        });
        self.follow(world, gen);
        Ok(events)
    }

    /// One step off the road or across country, paid at the pace of the
    /// cell entered ([`crate::offroad`]).
    pub(super) fn step_off(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        to_cell: (i16, u8),
        to: WorldCell,
        quarters: Option<u32>,
    ) -> Result<Vec<Event>, BubbleError> {
        let terrain = step_terrain(to_cell.1, gen.field().terrain(to.map_cell()));
        let events = world
            .apply(Command::StepOffRoad {
                cell: to,
                quarters: quarters.unwrap_or(step_quarters(terrain)),
                terrain,
            })
            .map_err(BubbleError::Refused)?;
        self.party = to;
        self.road = None;
        Ok(events)
    }

    /// A step while off the road (step 36): on across country, onto any road
    /// anywhere along it, or into a town by its gate.
    pub(super) fn step_across_country(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        to_cell: (i16, u8),
        to: WorldCell,
        quarters: Option<u32>,
    ) -> Result<Vec<Event>, BubbleError> {
        let left = world.off_road.ok_or(BubbleError::Stale)?.left;
        if to_cell.1 & STAMP != 0 {
            return self.enter_by_gate(world, gen, to);
        }
        let mut roads = if to_cell.1 & ROAD != 0 {
            open_lines(world, lines_at(world, gen, to))?
        } else {
            Vec::new()
        };
        // Back onto the road it left, where that is one of them.
        let own = world_line(world, gen, left.from, left.to).ok();
        roads.sort_by_key(|&line| Some(line) != own);
        let mut events = self.step_off(world, gen, to_cell, to, quarters)?;
        // Something met on the last step is settled first; the next step
        // along the road takes it.
        if let (Some(line), None) = (roads.first(), &world.fight) {
            events.extend(self.take_road(world, line, to)?);
        }
        Ok(events)
    }
}
