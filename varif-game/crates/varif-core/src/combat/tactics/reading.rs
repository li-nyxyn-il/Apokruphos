//! Reading the field: scoring targets and cells for one fighter.

use super::*;

/// What one side reads off the fight before anyone plans.
pub struct Reading<'a> {
    pub fight: &'a Fight,
    pub side: Side,
    pub zones: BTreeMap<ActorKey, Zone>,
    pub scenarios: BTreeMap<ActorKey, Scenarios>,
    pub seen: BTreeMap<ActorKey, Combatant>,
    pub intent: Intent,
    /// Paths already found this planning, which many candidates share.
    paths: RefCell<PathCache>,
}

pub(super) fn allies(fight: &Fight, side: Side) -> impl Iterator<Item = &Combatant> {
    fight
        .fighters
        .values()
        .filter(move |f| f.is_up() && f.side == side)
}

pub(super) fn opponents(fight: &Fight, side: Side) -> impl Iterator<Item = &Combatant> {
    fight
        .fighters
        .values()
        .filter(move |f| f.is_up() && f.side != side)
}

/// The ally nearest to `cell`, ties to the lower key.
pub(super) fn nearest_of(fight: &Fight, side: Side, cell: Cell) -> Option<&Combatant> {
    allies(fight, side).min_by_key(|a| (a.cell.distance(cell), a.key))
}

/// The cells of `route` up to the first one within `band` of `aim`.
pub(super) fn route_until(grid: &FightGrid, from: Cell, aim: Cell, band: RangeBand) -> Vec<Cell> {
    if band.reaches(from, aim) {
        return Vec::new();
    }
    let mut route = grid.path(from, aim).unwrap_or_default();
    if let Some(i) = route.iter().position(|c| band.reaches(*c, aim)) {
        route.truncate(i + 1);
    }
    route
}

/// The three scenarios for opponent `p` against `side` (AI design 4.4,
/// step 5).
pub(super) fn scenarios(fight: &Fight, side: Side, p: &Combatant, zone: &Zone) -> Scenarios {
    let speed = p.speed();
    let hold = [p.cell; STEPS + 1];
    let close = match nearest_of(fight, side, p.cell) {
        Some(a) => {
            let band = if p.weapon.is_ranged() {
                p.weapon.reach
            } else {
                RangeBand::Engaged
            };
            walk(
                p.cell,
                speed,
                &route_until(&fight.grid, p.cell, a.cell, band),
            )
        }
        None => hold,
    };
    let far = |cell: Cell| {
        allies(fight, side)
            .map(|a| a.cell.distance(cell))
            .min()
            .unwrap_or(0)
    };
    // Distance counts a diagonal as 1, so many cells tie on it. The
    // shortest step among them is the one straight back, and a keyed draw
    // picks between two just as good (left or right of someone in line with
    // us). The cell's own order must not decide: it prefers the lowest x,
    // and whoever fought from the left won even fights two to one.
    let step = |cell: Cell| (cell.x - p.cell.x).pow(2) + (cell.y - p.cell.y).pow(2);
    // A step back: the cell farthest from us it can reach in
    // RETREAT_SUB_STEPS, not a run for the edge.
    let retreat_to = zone
        .arrive
        .iter()
        .filter(|(_, at)| **at <= RETREAT_SUB_STEPS)
        .max_by_key(|(cell, at)| {
            (
                far(**cell),
                std::cmp::Reverse(**at),
                std::cmp::Reverse(step(**cell)),
                ai_draw(fight, p.key, D_RETREAT_BASE + cell.key()),
                std::cmp::Reverse(**cell),
            )
        })
        .map(|(cell, _)| *cell)
        .unwrap_or(p.cell);
    let retreat = walk(
        p.cell,
        speed,
        &fight.grid.path(p.cell, retreat_to).unwrap_or_default(),
    );
    let engaged = allies(fight, side).any(|a| RangeBand::Engaged.reaches(a.cell, p.cell));
    // PLACEHOLDER weights.
    let (mut h, mut c, mut r) = if engaged {
        (50, 25, 25)
    } else if p.weapon.is_ranged() {
        (25, 25, 50)
    } else {
        (25, 50, 25)
    };
    // Half the weight comes from what it actually did in the last rounds
    // (AI design 4.4, step 5; Decided: a 2-round memory).
    let memory = &fight.ai;
    let habit = memory.habit.get(&p.key).filter(|moves| !moves.is_empty());
    if let (Prediction::ReachHabit, Some(moves)) = (memory.difficulty.prediction, habit) {
        let len = moves.len() as i64;
        let share = |kind: Move| 50 * moves.iter().filter(|m| **m == kind).count() as i64 / len;
        h = h / 2 + share(Move::Held);
        c = c / 2 + share(Move::Closed);
        r = 100 - h - c;
    }
    Scenarios {
        hold: (h, hold),
        close: (c, close),
        retreat: (r, retreat),
    }
}

/// How much `me` wants to go for `o` (AI design 5.3), before the side's
/// intent.
pub(super) fn target_score(me: &Combatant, def: &ArchetypeDef, seen: &Combatant) -> i64 {
    let distance = i64::from(me.cell.distance(seen.cell));
    let base = match def.focus {
        Focus::Nearest => (100 - 10 * distance).max(0),
        Focus::Weakest => 40 * (3 - i64::from(pool_band(me, seen))) + (60 - 6 * distance).max(0),
    };
    // How dangerous it is to us.
    base + strike_value(seen, me, false) / 100
}

pub(super) fn eligible(profile: &AiProfile, def: &ArchetypeDef, o: &Combatant) -> bool {
    def.leash
        .is_none_or(|leash| profile.post.distance(o.cell) <= leash)
}

impl<'a> Reading<'a> {
    pub fn new(fight: &'a Fight, side: Side) -> Reading<'a> {
        let mut zones = BTreeMap::new();
        let mut scenario_map = BTreeMap::new();
        let mut seen = BTreeMap::new();
        for p in opponents(fight, side) {
            let z = zone(&fight.grid, p);
            scenario_map.insert(p.key, scenarios(fight, side, p, &z));
            zones.insert(p.key, z);
            seen.insert(p.key, seen_with(fight.ai.difficulty.perception, p));
        }
        let mut reading = Reading {
            fight,
            side,
            zones,
            scenarios: scenario_map,
            seen,
            intent: Intent::default(),
            paths: RefCell::new(BTreeMap::new()),
        };
        if fight.ai.difficulty.coordination != Coordination::Off {
            reading.intent = reading.side_intent();
        }
        reading
    }

    fn side_intent(&self) -> Intent {
        let memory = &self.fight.ai;
        let members: Vec<(&Combatant, AiProfile, ArchetypeDef)> = allies(self.fight, self.side)
            .filter(|m| !memory.broken.contains(&m.key))
            .map(|m| {
                let profile = memory.profile(m);
                (m, profile, memory.def(profile.archetype))
            })
            .collect();
        let mut totals: BTreeMap<ActorKey, i64> = BTreeMap::new();
        for (m, profile, def) in &members {
            for o in self.seen.values() {
                if eligible(profile, def, o) && m.can_harm(o) {
                    *totals.entry(o.key).or_default() += target_score(m, def, o);
                }
            }
        }
        let Some(focus) = totals
            .iter()
            .max_by_key(|(key, total)| (**total, std::cmp::Reverse(**key)))
            .map(|(key, _)| *key)
        else {
            return Intent::default();
        };
        let target = &self.seen[&focus];
        let mut attackers: Vec<&(&Combatant, AiProfile, ArchetypeDef)> = members
            .iter()
            .filter(|(_, profile, def)| eligible(profile, def, target))
            .collect();
        attackers.sort_by_key(|(m, _, _)| (m.cell.distance(target.cell), m.key));
        // Health in hundredths, times the cutoff share out of 100. A side
        // of spirits wears down resilience instead (C7).
        let pool = if members.iter().any(|(m, _, _)| m.drains()) {
            target.resilience
        } else {
            target.health
        };
        let cutoff = i64::from(pool) * i64::from(self.fight.ai.difficulty.overkill_pct);
        let mut intent = Intent {
            focus: Some(focus),
            ..Intent::default()
        };
        let pairs = self.fight.ai.difficulty.coordination == Coordination::Pairs;
        let mut committed = 0i64;
        let mut taken: BTreeSet<Cell> = allies(self.fight, self.side)
            .chain(opponents(self.fight, self.side))
            .map(|f| f.cell)
            .collect();
        for (m, _, _) in attackers {
            if committed >= cutoff || (pairs && intent.committed.len() >= 2) {
                intent.spill.insert(m.key);
                continue;
            }
            // Two strikes a round, in hundredths.
            committed += 2 * strike_value(m, target, false);
            intent.committed.insert(m.key);
            if pairs || m.weapon.is_ranged() || RangeBand::Engaged.reaches(m.cell, target.cell) {
                continue;
            }
            let costs = self.fight.grid.costs_from(m.cell, u32::MAX / 4);
            let slot = neighbours(target.cell)
                .filter(|c| self.fight.grid.walkable(*c) && !taken.contains(c))
                .filter_map(|c| costs.get(&c).map(|cost| (*cost, c)))
                .min();
            if let Some((_, cell)) = slot {
                taken.insert(cell);
                intent.slots.insert(m.key, cell);
            }
        }
        intent
    }

    fn path(&self, from: Cell, to: Cell) -> Option<Vec<Cell>> {
        let grid = &self.fight.grid;
        self.paths
            .borrow_mut()
            .entry(from)
            .or_insert_with(|| grid.paths_from(from))
            .path_to(grid, to)
    }

    /// How likely opponent `p` is to go for `me`, out of 100 (AI design
    /// 4.4, step 4).
    fn likelihood(&self, p: &Combatant, me: &Combatant) -> i64 {
        let nearest = nearest_of(self.fight, self.side, p.cell).map(|a| a.key);
        let engaged = RangeBand::Engaged.reaches(p.cell, me.cell);
        let hurt_by_me = self.fight.ai.hurt_by.get(&p.key) == Some(&me.key);
        if nearest == Some(me.key) || engaged || hurt_by_me {
            100
        } else {
            40
        }
    }

    /// Plans `me` by scoring candidates. `morale` is its morale at planning.
    pub fn plan(&self, me: &Combatant, profile: &AiProfile, morale: i32) -> ActorPlan {
        let def = self.fight.ai.def(profile.archetype);
        let likely: BTreeMap<ActorKey, i64> = self
            .seen
            .values()
            .map(|p| (p.key, self.likelihood(p, me)))
            .collect();
        let candidates = self.candidates(me, profile, &def, &likely);
        let difficulty = &self.fight.ai.difficulty;
        let mut best: Option<(i64, usize)> = None;
        for (i, candidate) in candidates.iter().enumerate() {
            let mut score = self.score(me, profile, &def, morale, candidate, &likely);
            if difficulty.jitter_pct > 0 && score > FORBIDDEN {
                let span = 2 * u64::from(difficulty.jitter_pct) + 1;
                let draw = ai_draw(self.fight, me.key, D_JITTER_BASE + i as u64);
                let j = (draw % span) as i64 - i64::from(difficulty.jitter_pct);
                score += score.abs() * j / 100;
            }
            if best.is_none_or(|(b, _)| score > b) {
                best = Some((score, i));
            }
        }
        let chosen = &candidates[best.map(|(_, i)| i).unwrap_or(0)];
        ActorPlan {
            plan: Plan::of(chosen.orders.clone()),
            reason: chosen.reason,
        }
    }

    fn candidates(
        &self,
        me: &Combatant,
        profile: &AiProfile,
        def: &ArchetypeDef,
        likely: &BTreeMap<ActorKey, i64>,
    ) -> Vec<Candidate> {
        let grid = &self.fight.grid;
        let costs = grid.costs_from(me.cell, u32::MAX / 4);
        let speed = me.speed();
        let arrive = |cell: &Cell| costs.get(cell).map(|c| sub_steps_for(*c, speed));
        let mut targets: Vec<&Combatant> = self
            .seen
            .values()
            .filter(|o| eligible(profile, def, o) && me.can_harm(o))
            .collect();
        targets.sort_by_key(|o| (costs.get(&o.cell).copied().unwrap_or(u32::MAX), o.key));
        let focus = self.intent.focus;
        let mut chosen: Vec<&Combatant> = targets.iter().take(3).copied().collect();
        if let Some(f) = focus.and_then(|f| targets.iter().find(|o| o.key == f)) {
            if !chosen.iter().any(|o| o.key == f.key) {
                chosen.push(f);
            }
        }

        let mut out = Vec::new();
        for t in &chosen {
            let strike = Order::Attack {
                target: t.key,
                heavy: false,
            };
            let band = if me.weapon.is_ranged() {
                me.weapon.reach
            } else {
                RangeBand::Engaged
            };
            let target = Some(t.key);
            out.push(Candidate::new(target, ReasonTag::Strike, vec![strike; 3]));
            // A follow goes wherever the target goes, so a leashed fighter
            // only moves to cells it chose.
            if def.leash.is_none() {
                out.push(Candidate::new(
                    target,
                    ReasonTag::Pursue,
                    vec![
                        Order::MoveToActor {
                            target: t.key,
                            band,
                        },
                        strike,
                        strike,
                    ],
                ));
            }
            out.push(Candidate::new(
                target,
                ReasonTag::Defend,
                vec![Order::Defend, strike, strike, Order::Defend],
            ));
            out.push(Candidate::new(
                target,
                ReasonTag::Defend,
                vec![Order::Defend, Order::Defend, strike, strike],
            ));
            // Intercept: a cell in reach of where the target is predicted to
            // be by sub-step 4, that we can stand on by sub-step 3.
            let mut seen_cells = BTreeSet::new();
            for (_, traj) in [
                &self.scenarios[&t.key].close,
                &self.scenarios[&t.key].retreat,
            ] {
                let predicted = traj[4];
                let cell = costs
                    .iter()
                    .filter(|(c, _)| me.weapon.reach.reaches(**c, predicted) && **c != predicted)
                    .filter(|(c, _)| arrive(c).is_some_and(|a| a <= 3))
                    .min_by_key(|(c, cost)| (**cost, **c))
                    .map(|(c, _)| *c);
                if let Some(cell) = cell.filter(|c| *c != me.cell && seen_cells.insert(*c)) {
                    out.push(Candidate::new(
                        target,
                        ReasonTag::Intercept,
                        vec![Order::MoveToTile { cell }, strike, strike],
                    ));
                }
            }
            if focus == Some(t.key) {
                if let Some(&slot) = self.intent.slots.get(&me.key) {
                    out.push(Candidate::new(
                        target,
                        ReasonTag::Flank,
                        vec![Order::MoveToTile { cell: slot }, strike, strike],
                    ));
                }
            }
            if me.weapon.is_ranged() {
                // Kite: shoot, then step to a cell still in range of the
                // target but as far from everyone as can be.
                let far = |c: Cell| self.seen.values().map(|o| o.cell.distance(c)).min();
                let kite = costs
                    .keys()
                    .filter(|c| arrive(c).is_some_and(|a| a <= 4))
                    .filter(|c| me.weapon.reach.reaches(**c, t.cell))
                    .max_by_key(|c| {
                        (
                            far(**c),
                            std::cmp::Reverse(costs[*c]),
                            std::cmp::Reverse(**c),
                        )
                    })
                    .copied();
                if let Some(cell) = kite.filter(|c| *c != me.cell) {
                    out.push(Candidate::new(
                        target,
                        ReasonTag::Strike,
                        vec![strike, Order::MoveToTile { cell }],
                    ));
                }
            }
        }

        out.push(Candidate::new(
            None,
            ReasonTag::Defend,
            vec![Order::Defend; STEPS],
        ));
        // Break off to the safest cell we can reach this round.
        let danger = |c: Cell| -> i64 {
            self.zones
                .iter()
                .filter(|(_, z)| z.threatens(c, SUB_STEPS))
                .map(|(key, _)| likely[key])
                .sum()
        };
        let far = |c: Cell| {
            self.seen
                .values()
                .map(|o| o.cell.distance(c))
                .min()
                .unwrap_or(0)
        };
        let safe = costs
            .iter()
            .filter(|(c, _)| arrive(c).is_some_and(|a| a <= u32::from(SUB_STEPS)))
            .filter(|(c, _)| {
                def.leash
                    .is_none_or(|leash| profile.post.distance(**c) <= leash)
            })
            .min_by_key(|(c, cost)| (danger(**c), std::cmp::Reverse(far(**c)), **cost, **c))
            .map(|(c, _)| *c);
        if let Some(cell) = safe.filter(|c| *c != me.cell) {
            out.push(Candidate::new(
                None,
                ReasonTag::BreakOff,
                vec![Order::MoveToTile { cell }],
            ));
        }
        if me.cell != profile.post && grid.walkable(profile.post) && def.leash.is_some() {
            out.push(Candidate::new(
                None,
                ReasonTag::Reposition,
                vec![Order::MoveToTile { cell: profile.post }],
            ));
        }
        if chosen.is_empty() {
            out.push(Candidate::new(None, ReasonTag::Hold, vec![Order::Hold]));
        }
        out.truncate(self.fight.ai.difficulty.max_candidates.max(1));
        out
    }

    fn score(
        &self,
        me: &Combatant,
        profile: &AiProfile,
        def: &ArchetypeDef,
        morale: i32,
        c: &Candidate,
        likely: &BTreeMap<ActorKey, i64>,
    ) -> i64 {
        let grid = &self.fight.grid;
        let w = def.weights;
        let still = [me.cell; STEPS + 1];
        let scenarios: Vec<(i64, &Trajectory)> = match c.target {
            Some(t) => self.scenarios[&t]
                .all()
                .iter()
                .map(|(w, tr)| (*w, tr))
                .collect(),
            None => vec![(100, &still)],
        };
        let discipline = i64::from(self.fight.ai.difficulty.focus_discipline).clamp(0, 100);
        let overkill = c.target.is_some()
            && c.target == self.intent.focus
            && self.intent.spill.contains(&me.key);
        let mut per_scenario = Vec::new();
        let mut leaves_leash = false;
        for (weight, traj) in &scenarios {
            let tr = trace_with(grid, me, &c.orders, traj, &|a, b| self.path(a, b));
            if let Some(leash) = def.leash {
                leaves_leash |= tr
                    .cells
                    .iter()
                    .any(|cell| profile.post.distance(*cell) > leash);
            }
            let damage: i64 = match c.target {
                Some(t) => {
                    let seen = &self.seen[&t];
                    tr.landings
                        .iter()
                        .filter(|n| {
                            me.weapon
                                .reach
                                .reaches(tr.cells[**n as usize], traj[**n as usize])
                        })
                        .map(|_| strike_value(me, seen, false))
                        .sum()
                }
                None => 0,
            };
            // Past the overkill cutoff, damage on the focus is mostly
            // wasted: it will likely be down before the strike lands.
            let damage = if overkill {
                damage * (100 - discipline) / 100
            } else {
                damage
            };
            let risk = self.risk(me, &tr, likely, c.target.map(|t| (t, *traj)));
            let band = usize::from(health_band(me));
            let fear = [300, 200, 150, 100][band];
            let score = damage * w.damage / 100 - risk * w.risk * fear / 10_000;
            per_scenario.push((*weight, score, tr));
        }
        if leaves_leash {
            return FORBIDDEN;
        }
        let total: i64 = per_scenario.iter().map(|(w, _, _)| *w).sum::<i64>().max(1);
        let expected = per_scenario.iter().map(|(w, s, _)| w * s).sum::<i64>() / total;
        let worst = per_scenario.iter().map(|(_, s, _)| *s).min().unwrap_or(0);
        let wc = i64::from(self.fight.ai.difficulty.worst_case_pct);
        let mut score = ((100 - wc) * expected + wc * worst) / 100;

        let end = per_scenario
            .first()
            .map(|(_, _, tr)| tr.cells[STEPS])
            .unwrap_or(me.cell);
        if let Some(t) = c.target {
            // Aggression: ground gained on the target, as it stands now.
            let at = self.seen[&t].cell;
            let gained = i64::from(me.cell.distance(at)) - i64::from(end.distance(at));
            score += gained.max(0) * w.aggression;
            if self.intent.focus == Some(t) && self.intent.committed.contains(&me.key) {
                score += discipline * 4;
            }
            let band = i64::from(pool_band(me, &self.seen[&t]));
            if band <= 1 && expected > 0 && !overkill {
                score += (2 - band) * 150 * w.ally / 100;
            }
        }
        if c.reason == ReasonTag::BreakOff {
            // Ground given up costs what ground gained is worth. If giving
            // it up were free, a fighter could close and back off for ever
            // without striking, and be paid for every approach. The worse
            // hurt it is, the less it minds.
            let nearest = self
                .seen
                .values()
                .min_by_key(|o| (me.cell.distance(o.cell), o.key));
            if let Some(o) = nearest {
                let lost = i64::from(end.distance(o.cell)) - i64::from(me.cell.distance(o.cell));
                let band = i64::from(health_band(me));
                score -= lost.max(0) * w.aggression * band / 3;
            }
        }
        if c.target.is_none() {
            let shaken = i64::from((def.break_at + 25 - morale).max(0));
            score += shaken * 20 * w.morale / 100;
        }
        if def.leash.is_some() {
            score -= i64::from(profile.post.distance(end)) * w.position;
        }
        let tile_end = c
            .orders
            .iter()
            .any(|o| matches!(o, Order::MoveToTile { .. }));
        if tile_end && end != me.cell && self.zones.values().any(|z| z.arrive.contains_key(&end)) {
            // Someone else could want that cell, and who keeps it is a draw
            // the planner cannot see (AI design 4.4).
            score -= 50;
        }
        score
    }

    /// Expected damage taken over the round on the cells of `tr`, in
    /// hundredths, weighted by how likely each opponent is to go for us.
    /// Expected damage taken over the round on the cells of `tr`, in
    /// hundredths, weighted by how likely each opponent is to go for us.
    ///
    /// The candidate's own target is played by its scenario: it strikes only
    /// where it stands still for a whole windup within reach of us. Anyone
    /// else is read off its reach zone. Either way an opponent strikes at
    /// most once per windup, from the first sub-step it could.
    fn risk(
        &self,
        me: &Combatant,
        tr: &Trace,
        likely: &BTreeMap<ActorKey, i64>,
        target: Option<(ActorKey, &Trajectory)>,
    ) -> i64 {
        let mut risk = 0;
        for (key, z) in &self.zones {
            let p = &self.seen[key];
            let wind = windup(p);
            let can_land = |n: u8| -> bool {
                let i = usize::from(n);
                match target {
                    Some((t, traj)) if t == *key => {
                        n >= wind
                            && traj[i - usize::from(wind)..=i]
                                .iter()
                                .all(|c| *c == traj[i])
                            && p.weapon.reach.reaches(traj[i], tr.cells[i])
                    }
                    _ => z.threatens(tr.cells[i], n),
                }
            };
            let mut sum = 0;
            let mut n = 1;
            while n <= SUB_STEPS {
                if can_land(n) {
                    sum += strike_value(p, me, tr.defending[usize::from(n)]);
                    n += wind;
                } else {
                    n += 1;
                }
            }
            risk += sum * likely[key] / 100;
        }
        risk
    }
}

pub(super) fn neighbours(c: Cell) -> impl Iterator<Item = Cell> {
    [
        (0, -1),
        (1, 0),
        (0, 1),
        (-1, 0),
        (1, -1),
        (1, 1),
        (-1, 1),
        (-1, -1),
    ]
    .into_iter()
    .map(move |(dx, dy)| Cell::new(c.x + dx, c.y + dy))
}

/// One candidate plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Candidate {
    target: Option<ActorKey>,
    reason: ReasonTag,
    orders: Vec<Order>,
}

impl Candidate {
    fn new(target: Option<ActorKey>, reason: ReasonTag, orders: Vec<Order>) -> Candidate {
        Candidate {
            target,
            reason,
            orders,
        }
    }
}
