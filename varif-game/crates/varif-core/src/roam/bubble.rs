//! The bubble's creatures: spawning, roaming, fleeing and fighting near the party.

use super::*;

impl Bubble {
    /// Draws the creatures of `coords`, chunks that have just come into the
    /// bubble, and adds each group there is room for ([`Bubble::admit`]).
    pub(crate) fn fill_with_mobs(&mut self, world: &World, gen: &WorldGen, coords: &[ChunkCoord]) {
        let day = day_number(world.date);
        for coord in coords {
            let Some(chunk) = self.chunks.get(coord) else {
                continue;
            };
            if is_cleared(world, *coord) {
                continue;
            }
            let Some(table) = table_of(chunk, gen) else {
                continue;
            };
            let hour = world.hour as u8;
            let group = spawn_chunk(self.seed, day, chunk, table, hour);
            let game = spawn_game(self.seed, day, chunk, table, hour);
            for mut found in [group, game] {
                found.retain(|m| !world.has_tamed(WildId(m.uid.0)));
                self.admit(found);
            }
        }
    }

    /// Adds a group that is clear of the party ([`SPAWN_CLEARANCE`],
    /// [`SPAWN_CLEARANCE_SMALL`]), fits
    /// under [`MAX_ROAMING`] and is not here already.
    pub(super) fn admit(&mut self, group: Vec<MobInstance>) {
        let here = |uid: MobUid| self.mobs.iter().any(|m| m.uid == uid);
        let clear = group.iter().all(|m| {
            !within(m.cell, self.party, clearance(&m.def))
                && !here(m.uid)
                && !self.occupied(m.cell, None)
        });
        if clear && self.mobs.len() + group.len() <= MAX_ROAMING {
            self.mobs.extend(group);
        }
    }

    /// Sends every wraith away when they may not walk
    /// ([`World::wraiths_abroad`]), and otherwise draws those of `coords`,
    /// chunks new to the bubble or to the hour.
    pub(crate) fn call_wraiths(&mut self, world: &World, gen: &WorldGen, coords: &[ChunkCoord]) {
        let any = self.mobs.iter().any(|m| is_wraith(&m.def));
        if (coords.is_empty() && !any) || !world.wraiths_abroad() {
            if any {
                self.mobs.retain(|m| !is_wraith(&m.def));
            }
            return;
        }
        let hour = absolute_hour(world.world_time());
        for coord in coords {
            if let Some(chunk) = self
                .chunks
                .get(coord)
                .filter(|_| !is_cleared(world, *coord))
            {
                self.admit(spawn_wraiths(self.seed, hour, chunk, &gen.maps.table));
            }
        }
    }

    /// Whether the party, a person or a creature other than `but` stands on
    /// `cell`.
    pub(super) fn occupied(&self, cell: WorldCell, but: Option<MobUid>) -> bool {
        self.party == cell
            || self.people.iter().any(|&(_, at)| at == cell)
            || self
                .mobs
                .iter()
                .any(|m| m.cell == cell && Some(m.uid) != but)
    }

    /// Whether the creature `uid` can step from `from` to `to` next door.
    pub(super) fn mob_can_step(&self, uid: MobUid, from: WorldCell, to: WorldCell) -> bool {
        let (Some(a), Some(b)) = (self.cell(from), self.cell(to)) else {
            return false;
        };
        can_stand(b.1) && cells_join(a, b) && !self.occupied(to, Some(uid))
    }

    /// Lets `quarters` quarter-seconds of game time pass for the creatures
    /// ([`ROAM_TICK`] a step), up to the moment one of them reaches the
    /// party. The time left over of a step is kept for the next call, so
    /// many short calls come to the same as one long one. Longer than
    /// [`CATCH_UP_MINUTES`] is cut to that. While the party fights or talks
    /// they stand as they are. The world is not changed: the caller opens
    /// the fight.
    pub fn advance_mobs(&mut self, world: &World, quarters: u32) -> Option<MobContact> {
        if world.fight.is_some() || world.conversation.is_some() {
            return None;
        }
        let sheltered = self.cell(self.party).is_some_and(|(_, f)| f & STAMP != 0);
        self.roam(
            quarters,
            Senses {
                daylight: world.is_daylight(),
                camped: world.camped,
                warded: world.camp_is_warded(),
                sheltered,
            },
        )
    }

    pub(super) fn roam(&mut self, quarters: u32, senses: Senses) -> Option<MobContact> {
        let most = CATCH_UP_MINUTES as u32 * crate::offroad::QUARTERS_PER_MINUTE;
        let tick = u64::from(ROAM_TICK);
        let before = self.mob_quarters / tick;
        let after = self.mob_quarters + u64::from(quarters.min(most));
        // The party stands still while the time passes.
        let mut ways = None;
        for step in before..after / tick {
            for i in 0..self.mobs.len() {
                if self.mob_step(i, step, senses, &mut ways) {
                    self.mob_quarters = (step + 1) * tick;
                    return Some(self.contact(i));
                }
            }
        }
        self.mob_quarters = after;
        None
    }

    /// The group of attacker `i`: the pack comes at the party together,
    /// those still on their way too.
    pub(super) fn contact(&self, i: usize) -> MobContact {
        let MobInstance { def, home, .. } = &self.mobs[i];
        MobContact {
            mob: def.clone(),
            count: self.group_size(*home, def),
            home: *home,
        }
    }

    /// How many of the group of `def` from `home` are in the bubble.
    pub(super) fn group_size(&self, home: ChunkCoord, def: &MobId) -> u8 {
        let group = |m: &&MobInstance| m.home == home && m.def == *def;
        self.mobs.iter().filter(group).count() as u8
    }

    /// Lets time pass on the ground while the party stands still: the
    /// bubble keeps up with the world's clock and its creatures live on. The
    /// events of the fight, when one of them comes at the party.
    pub fn pass_time(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        quarters: u32,
    ) -> Result<Vec<Event>, BubbleError> {
        self.follow(world, gen);
        self.live(world, quarters)
    }

    /// Time for the creatures, and the fight if they reach the party.
    pub(crate) fn live(
        &mut self,
        world: &mut World,
        quarters: u32,
    ) -> Result<Vec<Event>, BubbleError> {
        match self.advance_mobs(world, quarters) {
            Some(MobContact { mob, count, home }) => {
                let command = Command::MeetMobs {
                    mob: mob.clone(),
                    count,
                };
                self.meet(world, home, &mob, command)
            }
            None => Ok(Vec::new()),
        }
    }

    /// The party goes after the group of creature `uid`, which it can see
    /// ([`HUNT_SIGHT`]): [`Command::Hunt`], with as many as there are.
    pub fn hunt(&mut self, world: &mut World, uid: MobUid) -> Result<Vec<Event>, BubbleError> {
        let prey = self
            .mobs
            .iter()
            .find(|m| m.uid == uid && within(m.cell, self.party, HUNT_SIGHT))
            .ok_or(BubbleError::OutOfSight)?;
        let (mob, home) = (prey.def.clone(), prey.home);
        let hunt = Command::Hunt {
            count: Some(self.group_size(home, &mob)),
            mob: mob.clone(),
        };
        self.meet(world, home, &mob, hunt)
    }

    /// The party goes after some of the great herd nearest it, if one of its
    /// animals is in sight ([`HUNT_SIGHT`]): as many as come to a fight. The
    /// rest of the herd runs, and is there still when the fight is over.
    pub fn hunt_herd(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
    ) -> Result<Vec<Event>, BubbleError> {
        let (mob, _) = self
            .herd_in_sight(world, gen)
            .ok_or(BubbleError::OutOfSight)?;
        let hunt = Command::Hunt {
            count: crate::mob::mob(&mob).map(|def| def.group.1),
            mob,
        };
        world.apply(hunt).map_err(BubbleError::Refused)
    }

    /// The species of the nearest animal of a great herd that the party can
    /// see to hunt, and the square of its distance in cells.
    pub fn herd_in_sight(&self, world: &World, gen: &WorldGen) -> Option<(MobId, i64)> {
        herds_near(gen, world.absolute_minute(), self.party, HUNT_SIGHT)
            .into_iter()
            .filter(|herd| mob(&herd.mob).is_some_and(MobDef::huntable))
            .filter_map(|herd| {
                let far = (herd.animals().into_iter())
                    .map(|place| squared(herd.cell_of(place), self.party))
                    .min()?;
                (far <= i64::from(HUNT_SIGHT).pow(2)).then_some((herd.mob, far))
            })
            .min_by_key(|&(_, far)| far)
    }

    /// Opens the fight with the group of `def` from `home`, which leaves the bubble
    /// for it. Refused, everything stays as it was.
    pub(super) fn meet(
        &mut self,
        world: &mut World,
        home: ChunkCoord,
        def: &MobId,
        command: Command,
    ) -> Result<Vec<Event>, BubbleError> {
        let events = world.apply(command).map_err(BubbleError::Refused)?;
        if let Some(fight) = world.fight.as_mut() {
            fight.roamed_from = Some(home);
            let group = self.mobs.iter().filter(|m| m.home == home);
            fight.mobs_stood = group.map(|m| m.cell).collect();
        }
        self.mobs.retain(|m| m.home != home || m.def != *def);
        Ok(events)
    }

    /// The nearest creature stalking or coming at the party that the player
    /// has noticed: within [`STALKER_NOTICED`] cells, and more with
    /// Baldyro's gift.
    pub fn stalker(&self, world: &World) -> Option<&MobInstance> {
        let sight = STALKER_NOTICED + world.favor.gift(Beyond::Baldyro) as i32;
        let far = |m: &MobInstance| {
            let (x, y) = (m.cell.x - self.party.x, m.cell.y - self.party.y);
            i64::from(x).pow(2) + i64::from(y).pow(2)
        };
        self.mobs
            .iter()
            .filter(|m| matches!(m.state, MobState::Stalk | MobState::Attack))
            .filter(|m| within(m.cell, self.party, sight))
            .min_by_key(|m| (far(m), m.uid))
    }

    /// What creature `i` makes of the party: the state it puts it in, or
    /// `None` when it goes about its day.
    pub(super) fn response(&self, i: usize, senses: Senses) -> Option<MobState> {
        let MobInstance {
            cell, home, state, ..
        } = self.mobs[i];
        let def = mob(&self.mobs[i].def)?;
        let notice = match def.family {
            Family::SmallGame => NOTICE_SMALL,
            _ if senses.daylight => NOTICE_DAY,
            _ => NOTICE_NIGHT,
        };
        if senses.sheltered || !within(cell, self.party, notice) {
            return None;
        }
        let shy = || {
            // It watches from afar and runs from nearer. One that runs stops
            // to look back once it has twice as much ground between them
            // (Casimir, 31 Dec 2026: "They should stop running").
            let (bolts, stops) = match def.family {
                Family::SmallGame => (NOTICE_SMALL / 2, NOTICE_SMALL),
                _ => (notice / 3, notice * 2 / 3),
            };
            let runs = state == MobState::Flee;
            let near = within(cell, self.party, if runs { stops } else { bolts });
            Some(if near {
                MobState::Flee
            } else {
                MobState::Alert
            })
        };
        match def.temperament {
            Temperament::Tame => None,
            Temperament::Bound => Some(MobState::Alert),
            Temperament::Passive => within(cell, self.party, LOOKS_UP).then_some(MobState::Alert),
            // A pack waits round the camp and does not run from it.
            Temperament::Hunting
                if def.hostile && senses.camped && (senses.warded || !is_wraith(&def.id)) =>
            {
                Some(if within(cell, self.party, KEEPS_OFF) {
                    MobState::Flee
                } else {
                    MobState::Alert
                })
            }
            Temperament::Territorial if senses.camped => shy(),
            Temperament::Hunting if def.hostile => {
                let strikes = state == MobState::Attack || within(cell, self.party, STRIKE_RANGE);
                Some(if strikes {
                    MobState::Attack
                } else {
                    MobState::Stalk
                })
            }
            Temperament::Territorial if def.hostile => {
                Some(if within(middle_of(home), self.party, TERRITORY) {
                    MobState::Attack
                } else {
                    MobState::Alert
                })
            }
            _ => shy(),
        }
    }

    /// One [`ROAM_TICK`], number `step`, of creature `i`. True when it is
    /// attacking and stands next to the party.
    pub(super) fn mob_step(
        &mut self,
        i: usize,
        step: u64,
        senses: Senses,
        ways: &mut Option<Ways>,
    ) -> bool {
        let pace = mob(&self.mobs[i].def).map_or(1, |def| cells_run(def, step));
        match self.response(i, senses) {
            Some(MobState::Flee) => {
                self.mobs[i].state = MobState::Flee;
                for _ in 0..pace {
                    self.run_from_party(i);
                }
                false
            }
            Some(state @ (MobState::Stalk | MobState::Attack)) => {
                if ways.is_none() {
                    *ways = Some(Ways::to_party(self));
                }
                let ways = ways.as_ref().expect("worked out above");
                if ways.from(self.mobs[i].cell) == NO_WAY {
                    // It sees the party and cannot get to it.
                    self.mobs[i].state = MobState::Alert;
                    return false;
                }
                self.mobs[i].state = state;
                let attacks = state == MobState::Attack;
                for _ in 0..if attacks { pace } else { pace.min(1) } {
                    self.close_in(i, ways);
                }
                attacks && ways.from(self.mobs[i].cell) == 1
            }
            Some(state) => {
                self.mobs[i].state = state;
                false
            }
            None => {
                if is_wraith(&self.mobs[i].def) {
                    self.descend(i, step, pace);
                } else {
                    self.mind_itself(i, step);
                }
                false
            }
        }
    }

    /// Creature `i` takes the step that brings it farthest from the party,
    /// if any does.
    pub(super) fn run_from_party(&mut self, i: usize) {
        let MobInstance { uid, cell, .. } = self.mobs[i];
        let party = self.party;
        let to = next_door(cell)
            .into_iter()
            .filter(|&c| {
                squared(c, party) > squared(cell, party) && self.mob_can_step(uid, cell, c)
            })
            .max_by_key(|&c| squared(c, party));
        if let Some(to) = to {
            self.mobs[i].cell = to;
        }
    }

    /// Creature `i` takes a step nearer the party along the ways to it.
    pub(super) fn close_in(&mut self, i: usize, ways: &Ways) {
        let MobInstance { uid, cell, .. } = self.mobs[i];
        let to = next_door(cell)
            .into_iter()
            .filter(|&c| ways.from(c) < ways.from(cell) && self.mob_can_step(uid, cell, c))
            .min_by_key(|&c| ways.from(c));
        if let Some(to) = to {
            self.mobs[i].cell = to;
        }
    }

    /// Wraith `i` drifts downhill by the lowest ground next to it, or along
    /// its heading where the ground is level, until it is [`DESCENT`] cells
    /// from where it came.
    pub(super) fn descend(&mut self, i: usize, step: u64, pace: u64) {
        let MobInstance {
            uid, cell, home, ..
        } = self.mobs[i];
        let middle = middle_of(home);
        let height = |c: WorldCell| self.cell(c).map_or(i16::MAX, |(height, _)| height);
        let open = |&c: &WorldCell| {
            height(c) <= height(cell)
                && away(c, middle) <= DESCENT.max(away(cell, middle) - 1)
                && self.mob_can_step(uid, cell, c)
        };
        let heading = derive(
            self.seed,
            DOMAIN_ROAM,
            &[ROAM_HEADING, uid.0, step / HEADING_STEPS],
        ) % 4;
        let level = next_door(cell)[heading as usize];
        let to = next_door(cell)
            .into_iter()
            .filter(open)
            .min_by_key(|&c| (height(c), c != level))
            .filter(|&c| height(c) < height(cell) || c == level);
        let mob = &mut self.mobs[i];
        mob.state = MobState::Wander;
        if let Some(to) = to.filter(|_| pace > 0) {
            mob.cell = to;
        }
    }

    /// Creature `i` goes about its day: rests, feeds, wanders or walks home.
    pub(super) fn mind_itself(&mut self, i: usize, step: u64) {
        let MobInstance {
            uid,
            cell,
            home,
            state,
            ..
        } = self.mobs[i];
        let draw = |field: u64, n: u64| derive(self.seed, DOMAIN_ROAM, &[field, uid.0, n]);
        let middle = middle_of(home);
        let strayed = away(cell, middle);
        let roused = matches!(
            state,
            MobState::Alert | MobState::Flee | MobState::Stalk | MobState::Attack
        );
        let state = if strayed > HOME_RANGE {
            MobState::Return
        } else if state == MobState::Return {
            if strayed > HOME_NEAR {
                MobState::Return
            } else {
                MobState::Idle
            }
        } else if roused {
            MobState::Idle
        } else if draw(ROAM_DECIDE, step).is_multiple_of(DECIDE_EVERY) {
            let family = mob(&self.mobs[i].def).map(|def| def.family);
            let feeds = !matches!(family, Some(Family::Predator | Family::SmallPredator));
            let plods = family == Some(Family::SmallGame)
                && mob(&self.mobs[i].def).is_some_and(|def| def.walk < PLODS);
            // PLACEHOLDER shares of the day. Small game is seldom still.
            match draw(ROAM_STATE, step) % 100 {
                _ if plods => MobState::Forage,
                0..15 if family == Some(Family::SmallGame) => MobState::Idle,
                15..45 if family == Some(Family::SmallGame) => MobState::Forage,
                _ if family == Some(Family::SmallGame) => MobState::Wander,
                0..40 => MobState::Idle,
                40..75 if feeds => MobState::Forage,
                40..75 => MobState::Idle,
                _ => MobState::Wander,
            }
        } else {
            state
        };
        let heading = (draw(ROAM_HEADING, step / HEADING_STEPS) % 4) as usize;
        // Each kind goes at its own walk, and one slower than a person stands
        // for a step now and then.
        let walk = mob(&self.mobs[i].def).map_or(PERSON_WALKS, |def| u64::from(def.walk));
        let walks = walk * (step + 1) / PERSON_WALKS > walk * step / PERSON_WALKS;
        let to = match state {
            MobState::Wander | MobState::Return if !walks => None,
            MobState::Wander => Some(next_door(cell)[heading]),
            MobState::Forage => draw(ROAM_GRAZE, step)
                .is_multiple_of(GRAZE_EVERY)
                .then(|| next_door(cell)[heading]),
            // Home by any step that brings it nearer, or, where the ground
            // allows none, a step along its heading to find a way round.
            MobState::Return => next_door(cell)
                .into_iter()
                .filter(|&c| {
                    squared(c, middle) < squared(cell, middle) && self.mob_can_step(uid, cell, c)
                })
                .min_by_key(|&c| squared(c, middle))
                .or(Some(next_door(cell)[heading])),
            _ => None,
        };
        let to = to.filter(|&to| self.mob_can_step(uid, cell, to));
        let mob = &mut self.mobs[i];
        mob.state = state;
        if let Some(to) = to {
            mob.cell = to;
        }
    }
}
