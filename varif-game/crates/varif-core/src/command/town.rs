//! Walking between sites and cells in a town, for the party and NPCs.

use super::*;

impl World {
    pub(super) fn walk(&mut self, to: SiteId) -> Result<Vec<Event>, CommandError> {
        if self.camped {
            return Err(CommandError::StillCamped);
        }
        let at = self.party_at;
        let place = self.place(at).ok_or(CommandError::UnknownPlace(at))?;
        if place.sites.is_empty() {
            return Err(CommandError::NowhereToWalk);
        }
        if place.site(to).is_none() {
            return Err(CommandError::UnknownSite(to));
        }
        if let Some(cell) = place.site_cell(to) {
            return self.walk_across(cell, Some(to));
        }
        let from = self.party_site;
        if from == Some(to) {
            return Err(CommandError::AlreadyThere);
        }
        // ASSUMPTION: in a place with no town grid there is no distance to
        // walk, so walking between its sites takes no time on the calendar.
        self.party_site = Some(to);
        Ok(vec![Event::Walked {
            at,
            from,
            to,
            on: self.date,
        }])
    }

    pub(super) fn move_to(&mut self, cell: (u32, u32)) -> Result<Vec<Event>, CommandError> {
        if self.camped {
            return Err(CommandError::StillCamped);
        }
        let at = self.party_at;
        let place = self.place(at).ok_or(CommandError::UnknownPlace(at))?;
        if place.grid.is_none() {
            return Err(CommandError::NoTownGrid);
        }
        self.walk_across(cell, None)
    }

    /// One step to a next-door cell of the town grid:
    /// [`Command::StepInTown`]. The step is walked at once and paid in
    /// quarter-seconds, which pass as they add up to whole minutes.
    pub(super) fn step_in_town(
        &mut self,
        cell: (u32, u32),
        quarters: u32,
    ) -> Result<Vec<Event>, CommandError> {
        if self.camped {
            return Err(CommandError::StillCamped);
        }
        let at = self.party_at;
        let place = self.place(at).ok_or(CommandError::UnknownPlace(at))?;
        let grid = place.grid.as_ref().ok_or(CommandError::NoTownGrid)?;
        if cell.0 >= grid.width() || cell.1 >= grid.depth() {
            return Err(CommandError::OffGrid);
        }
        if !grid.walkable(cell.0, cell.1) {
            return Err(CommandError::NotWalkable);
        }
        let here = self.party_cell().ok_or(CommandError::Unreachable)?;
        if !grid.connects(here, cell) {
            return Err(CommandError::Unreachable);
        }
        let site = place.site_at_cell(cell);
        let mut events = self.cross_cliff(here, cell)?;
        let from = std::mem::replace(&mut self.party_site, site);
        self.town_walk = None;
        self.party_pos = Some(CellPos::at_cell(cell));
        let total = self.town_carry + quarters;
        self.town_carry = total % crate::offroad::QUARTERS_PER_MINUTE;
        self.activity = Activity::Travel {
            mode: TravelMode::OnFoot,
            terrain: Terrain::Road,
        };
        let moved = self.advance(
            total / crate::offroad::QUARTERS_PER_MINUTE,
            AdvanceKind::Spend,
        );
        self.activity = Activity::Idle;
        events.extend(moved.events);
        if let Some(to) = site {
            events.push(Event::Walked {
                at,
                from,
                to,
                on: self.date,
            });
        }
        Ok(events)
    }

    /// Sets the party walking across the town grid to `cell`. `site` is the
    /// site the walk was ordered to; with none, the site on the cell, if any.
    ///
    /// Turn-based, the walk's minutes are spent here and the party arrives.
    /// In real time the walk is left for [`World::advance`] to carry out.
    pub(super) fn walk_across(
        &mut self,
        cell: (u32, u32),
        site: Option<SiteId>,
    ) -> Result<Vec<Event>, CommandError> {
        let at = self.party_at;
        let place = self.place(at).ok_or(CommandError::UnknownPlace(at))?;
        let grid = place.grid.as_ref().ok_or(CommandError::NoTownGrid)?;
        if cell.0 >= grid.width() || cell.1 >= grid.depth() {
            return Err(CommandError::OffGrid);
        }
        if !grid.walkable(cell.0, cell.1) {
            return Err(CommandError::NotWalkable);
        }
        let start = self
            .party_cell()
            .or_else(|| place.gate_for(None).and_then(|gate| place.site_cell(gate)))
            .ok_or(CommandError::Unreachable)?;
        if start == cell && self.town_walk.is_none() {
            return Err(CommandError::AlreadyThere);
        }
        let path = grid.path(start, cell).ok_or(CommandError::Unreachable)?;
        let to = site.or_else(|| place.site_at_cell(cell));
        let from = match &self.town_walk {
            Some(walk) => walk.from,
            None => self.party_site,
        };

        let walk = TownWalk {
            path,
            walked: 0,
            from,
            to,
            carry: 0,
        };
        let cells = walk.steps();
        let minutes = walk_minutes(cells);
        let mut events = self.cross_cliff(start, cell)?;
        self.town_walk = Some(walk);
        self.party_site = None;
        self.party_pos = Some(CellPos::at_cell(start));
        events.extend(match self.time_mode {
            _ if cells == 0 => self.finish_town_walk(),
            TimeMode::TurnBased => self.advance(minutes, AdvanceKind::Spend).events,
            TimeMode::RealTime => vec![Event::WalkStarted {
                at,
                to: cell,
                cells,
                minutes,
            }],
        });
        Ok(events)
    }

    /// Moves the party's town walk and every NPC's `seconds` along, and
    /// finishes the party's walk when it arrives.
    pub(super) fn walk_seconds(&mut self, seconds: u32, events: &mut Vec<Event>) {
        if let Some(walk) = self.town_walk.as_mut() {
            walk.walk_seconds(seconds);
            self.party_pos = Some(walk.position());
            self.walked_this_minute = true;
            if walk.walked >= walk.length() {
                events.extend(self.finish_town_walk());
            }
        }
        self.npc_walks.retain(|_, walk| {
            walk.walk_seconds(seconds);
            walk.walked < walk.length()
        });
    }

    /// The end of a minute counted second by second: the clock, the
    /// party's fatigue for the minute, a minute of walking if the party
    /// walked in it, and on a new hour the NPCs who set off.
    pub(super) fn end_walked_minute(&mut self, events: &mut Vec<Event>) {
        let from = self.world_time();
        self.add_minutes(1, events);
        self.accrue_fatigue(self.activity, from, 1);
        let walking = u32::from(std::mem::take(&mut self.walked_this_minute));
        self.accrue_fatigue(
            Activity::Travel {
                mode: TravelMode::OnFoot,
                terrain: Terrain::Road,
            },
            from,
            walking,
        );
        if self.minute == 0 {
            self.start_npc_walks();
        }
    }

    /// Whole game minutes the party's town walk still needs, rounded up.
    pub(super) fn town_walk_minutes_left(&self) -> u32 {
        let pace = WALK_CELLS_PER_MINUTE * SUBCELLS_PER_CELL as u32;
        self.town_walk
            .as_ref()
            .map_or(0, |walk| (walk.length() - walk.walked).div_ceil(pace))
    }

    /// Moves every NPC walk `minutes` along and drops the walks that arrive.
    pub(super) fn npcs_walk_for(&mut self, minutes: u32) {
        let pace = WALK_CELLS_PER_MINUTE * SUBCELLS_PER_CELL as u32;
        self.npc_walks.retain(|_, walk| {
            walk.walked = walk
                .walked
                .saturating_add(minutes.saturating_mul(pace))
                .min(walk.length());
            walk.walked < walk.length()
        });
    }

    /// On the hour: each NPC whose schedule has just moved them from one site
    /// to another in the same place with a grid walks there from where they
    /// stand. Any other change has no walk; they are simply there.
    pub(super) fn start_npc_walks(&mut self) {
        let hour = self.absolute_hour();
        let Some(last_hour) = hour.checked_sub(1) else {
            return;
        };
        for index in 0..self.people.len() {
            let id = PersonId(index as u32);
            let person = &self.people[index];
            if person.in_party {
                self.npc_walks.remove(&id);
                continue;
            }
            let before = self.site_at_hour(person, last_hour);
            let after = self.site_at_hour(person, hour);
            if before == after {
                continue;
            }
            match self.npc_walk_between(id, before, after) {
                Some(walk) => {
                    self.npc_walks.insert(id, walk);
                }
                None => {
                    self.npc_walks.remove(&id);
                }
            }
        }
    }

    /// The walk for an NPC moved from `before` to `after`, when both are
    /// sites of one place with a grid and the two cells differ.
    pub(super) fn npc_walk_between(
        &self,
        id: PersonId,
        before: Option<(PlaceId, Option<SiteId>)>,
        after: Option<(PlaceId, Option<SiteId>)>,
    ) -> Option<TownWalk> {
        let (Some((from_place, Some(from))), Some((at, Some(to)))) = (before, after) else {
            return None;
        };
        if from_place != at {
            return None;
        }
        let place = self.place(at)?;
        let grid = place.grid.as_ref()?;
        let start = match self.npc_walks.get(&id) {
            Some(walk) => walk.position().cell(),
            None => place.site_cell(from)?,
        };
        let path = grid.path(start, place.site_cell(to)?)?;
        (path.len() > 1).then_some(TownWalk {
            path,
            walked: 0,
            from: Some(from),
            to: Some(to),
            carry: 0,
        })
    }

    /// Moves the party `minutes` of walking along the town walk in progress,
    /// and finishes the walk when it reaches the end.
    pub(super) fn walk_for(&mut self, minutes: u32, events: &mut Vec<Event>) {
        let Some(walk) = self.town_walk.as_mut() else {
            return;
        };
        let pace = WALK_CELLS_PER_MINUTE * SUBCELLS_PER_CELL as u32;
        walk.walked = walk
            .walked
            .saturating_add(minutes.saturating_mul(pace))
            .min(walk.length());
        self.party_pos = Some(walk.position());
        if walk.walked >= walk.length() {
            events.extend(self.finish_town_walk());
        }
    }

    /// Ends the town walk in progress on its last cell. Standing on a site's
    /// cell is standing at the site.
    pub(super) fn finish_town_walk(&mut self) -> Vec<Event> {
        let Some(walk) = self.town_walk.take() else {
            return Vec::new();
        };
        let at = self.party_at;
        let cell = *walk.path.last().expect("a path holds both of its ends");
        self.party_pos = Some(CellPos::at_cell(cell));
        self.party_site = walk.to;
        match walk.to {
            Some(to) => vec![Event::Walked {
                at,
                from: walk.from,
                to,
                on: self.date,
            }],
            None => vec![Event::ReachedCell {
                at,
                cell,
                on: self.date,
            }],
        }
    }
}
