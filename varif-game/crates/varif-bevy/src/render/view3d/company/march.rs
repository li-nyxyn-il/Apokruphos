//! How the company keeps to its trail: the trail itself, the footing under it, and each member's march.

use super::*;

impl Trail {
    /// A trail through `points`, the oldest first.
    pub(super) fn through(points: impl IntoIterator<Item = DVec2>) -> Trail {
        let mut trail = Trail::default();
        for point in points {
            trail.go(point);
        }
        trail
    }

    pub(super) fn head(&self) -> Option<DVec2> {
        Some(self.points.front()?.0)
    }

    /// The party goes to `to`. How far that was, in cells.
    pub(super) fn go(&mut self, to: DVec2) -> f64 {
        let step = self.head().map_or(0.0, |head| head.distance(to));
        if step == 0.0 && !self.points.is_empty() {
            return 0.0;
        }
        self.walked += step;
        // The front point is always the party's own place.
        if let Some(&(_, before)) = self.points.get(1) {
            if self.walked - before < POINT_EVERY {
                self.points.pop_front();
            }
        }
        self.points.push_front((to, self.walked));
        step
    }

    /// Forgets what is more than `length` back.
    pub(super) fn keep(&mut self, length: f64) {
        while self.points.len() > 2 && self.walked - self.points[self.points.len() - 2].1 > length {
            self.points.pop_back();
        }
    }

    pub(super) fn length(&self) -> f64 {
        self.points.back().map_or(0.0, |end| self.walked - end.1)
    }

    /// The point `back` cells behind the party, or the trail's end.
    pub(super) fn at(&self, back: f64) -> DVec2 {
        let along = self.walked - back;
        let older = self.points.partition_point(|&(_, walked)| walked > along);
        let Some(&(b, walked_b)) = self.points.get(older) else {
            return self.points.back().map_or(DVec2::ZERO, |end| end.0);
        };
        match older.checked_sub(1).map(|newer| self.points[newer]) {
            Some((a, walked_a)) => a.lerp(b, (walked_a - along) / (walked_a - walked_b)),
            None => b,
        }
    }

    /// Which way the trail goes there, a unit long.
    pub(super) fn way(&self, back: f64) -> DVec2 {
        (self.at((back - 0.75).max(0.0)) - self.at(back + 0.75)).normalize_or(DVec2::NEG_Y)
    }
}

impl Footing<'_> {
    pub(super) fn cell(&self, cell: WorldCell) -> Option<(i16, u8)> {
        let chunk = self.0.streamer.chunk(cell.chunk())?;
        let (x, y) = cell.in_chunk();
        Some((chunk.height(x, y), chunk.flags(x, y)))
    }

    /// Whether one can walk straight from `a` to `b`.
    pub(super) fn joins(&self, a: DVec2, b: DVec2) -> bool {
        let steps = (a.distance(b) / 0.5).ceil().max(1.0);
        let cells = (0..=steps as u32).map(|i| on_cells(a.lerp(b, f64::from(i) / steps)).0);
        let mut last: Option<(WorldCell, (i16, u8))> = None;
        for cell in cells {
            let Some(here) = self.cell(cell).filter(|here| cell_walkable(here.1)) else {
                return false;
            };
            if last.is_some_and(|(before, there)| before != cell && !cells_join(there, here)) {
                return false;
            }
            last = Some((cell, here));
        }
        true
    }

    pub(super) fn height(&self, at: DVec2) -> Option<f32> {
        let (cell, offset) = on_cells(at);
        let focus = ViewFocus {
            cell,
            offset,
            walk: None,
        };
        feet_height(self.0, &focus)
    }
}

impl March {
    /// The party is at `to` after so many `seconds`. How far it went.
    pub(super) fn party_goes(&mut self, to: DVec2, seconds: f64) -> f64 {
        let from = self.trail.head().unwrap_or(to);
        let step = self.trail.go(to);
        if seconds > 0.0 {
            let share = 1.0 - (-seconds / PACE_SECONDS).exp();
            self.going += ((to - from) / seconds - self.going) * share;
        }
        if self.going.length() > 0.2 {
            // Nobody swings round the party when it only turns on the spot.
            let share = 1.0 - (-seconds / 1.5).exp();
            let last = self.way.unwrap_or(self.going.normalize());
            self.way = Some(last.lerp(self.going.normalize(), share).normalize_or(last));
        }
        step
    }

    pub(super) fn is_fast(&self) -> bool {
        let falls_out = if self.members.is_empty() { 1.0 } else { 0.8 };
        self.going.length() > FAST * falls_out
    }

    pub(super) fn mind_of(&mut self, id: PersonId, new: impl FnOnce() -> Mind) -> Mind {
        let known = self.minds.iter().position(|mind| mind.id == id);
        known.map_or_else(new, |index| self.minds.swap_remove(index))
    }

    /// Lets everyone in `people`, each with where the party is for them, live
    /// through `seconds`.
    pub(super) fn live(&mut self, people: Vec<(Mind, DVec2)>, around: &Around, seconds: f64) {
        let others: Vec<Other> = { people.iter() }
            .map(|(mind, _)| Other {
                id: mind.id,
                at: mind.at,
                going: mind.going,
                free: mind.is_free(),
            })
            .collect();
        let way = self.way.unwrap_or(around.looks);
        let (trail, going) = (&self.trail, self.going);
        let joins = |a: DVec2, b: DVec2| around.joins(a, b);
        let sight = |from: DVec2, dice: &mut Dice| around.sight(from, dice);
        let lives = |(index, (mut mind, centre)): (usize, (Mind, DVec2))| {
            let others = [&others[..index], &others[index + 1..]].concat();
            let back = around.party.distance(centre);
            let after = |from: DVec2| {
                // The newest of the party's way that they can walk straight to.
                let steps = 0..=trail.length().max(back) as u32;
                let mut points = steps.map(|i| trail.at(back + f64::from(i)));
                points.find(|&at| joins(from, at)).unwrap_or(centre)
            };
            let scene = Scene {
                party: around.party,
                centre,
                going,
                way,
                looks: around.looks,
                talks_to: around.talks_to,
                danger: around.danger,
                mounted: around.mounted,
                others: &others,
                wagons: around.wagons,
                camp: around.camp.as_ref(),
                joins: &joins,
                sight: &sight,
                after: &after,
            };
            if !around.halted {
                mind.live(&scene, seconds);
            }
            mind
        };
        self.minds = people.into_iter().enumerate().map(lives).collect();
    }
}

impl Around<'_> {
    pub(super) fn joins(&self, a: DVec2, b: DVec2) -> bool {
        let there = on_cells(b).0;
        let into = self.solid.contains(&there) && on_cells(a).0 != there;
        !into && self.footing.joins(a, b)
    }

    /// Something to look at near `from`: an animal in sight, or what grows
    /// or stands there, which one goes up to.
    pub(super) fn sight(&self, from: DVec2, dice: &mut Dice) -> Option<(DVec2, bool)> {
        let near = |at: &&DVec2| at.distance(from) < WATCHED_FROM;
        let animals: Vec<DVec2> = self.animals.iter().filter(near).copied().collect();
        if let Some(&animal) = dice.pick(&animals) {
            return Some((animal, false));
        }
        (0..12).find_map(|_| {
            let turn = dice.between(0.0, std::f64::consts::TAU);
            let at = from + DVec2::from_angle(turn) * dice.between(1.0, 6.0);
            let cell = on_cells(at).0;
            let chunk = self.footing.0.streamer.chunk(cell.chunk())?;
            let (x, y) = cell.in_chunk();
            chunk.prop(x, y)?;
            Some((flat(cell, Vec2::ZERO), true))
        })
    }
}

impl Run<'_> {
    /// Moves everyone who is out, and says where those in sight are.
    pub(super) fn everyone(
        &self,
        world: &VarifWorld,
        runners: &mut Runners,
        standing: impl Fn(PersonId) -> Option<(DVec2, f32)>,
    ) -> Vec<Place> {
        let mut places = Vec::new();
        let last = std::mem::take(&mut runners.all);
        for errand in &world.errands {
            let Some(point) = on_errand(errand, runners.clock, self.party) else {
                continue;
            };
            for (index, &id) in errand.people.iter().enumerate() {
                // Each to their own side of the way.
                let side = DVec2::from_angle(index as f64 * 2.4) * 0.3 * (index as f64).sqrt();
                let point = point + side;
                let before = last.iter().find(|runner| runner.id == id);
                let (mut aside, was, heading) = match (before, standing(id)) {
                    (Some(runner), _) => {
                        // From what they were busy with they turn back
                        // where they are.
                        let jump = runner.at - runner.aside - point;
                        let turns = (1.0..NEAR_BY).contains(&jump.length());
                        let aside = runner.aside + if turns { jump } else { DVec2::ZERO };
                        (aside, runner.at, runner.heading)
                    }
                    (None, Some((at, heading))) if at.distance(point) < NEAR_BY => {
                        (at - point, at, heading)
                    }
                    _ => (DVec2::ZERO, point, 0.0),
                };
                aside *= (-self.seconds).exp();
                let at = point + aside;
                let gone = at - was;
                let turned = gone.length() > 0.004;
                let heading = if turned { heading_of(gone) } else { heading };
                runners.all.push(Runner {
                    id,
                    aside,
                    at,
                    heading,
                });
                if let Some(height) = self.footing.height(at) {
                    places.push(Place {
                        id,
                        at: on_cells(at),
                        heading,
                        height,
                        seated: false,
                    });
                }
            }
        }
        places
    }
}
