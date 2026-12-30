//! The way to a place or a point as the party walks it on the ground, cell by
//! cell (Casimir, 30 Dec 2026: walk the planned way by itself).
//!
//! Travel on the map goes by whole roads and by legs across country
//! ([`crate::way`], [`crate::across`]), and neither looks at the boulder in
//! front of one's feet. A [`Trail`] is that same way as one line over the
//! ground, and [`Trail::next_stretch`] finds the cells to walk along the next
//! part of it: round trees and rocks, up what can be climbed, in and out of
//! towns by their gates. The front end walks them with
//! [`crate::Bubble::step_paying`], so the clock, the party's legs and what it
//! meets are those of any walk.
//!
//! Each stretch ends further along the line than the last, so a walk that
//! follows them never goes round in circles: it arrives, or is told there is
//! no way on.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::across::{straight, way_across};
use crate::bubble::{party_cell, RoadTrack, WorldGen};
use crate::chunk::{cells_join, BLOCKED, ROAD, STAMP};
use crate::ids::PlaceId;
use crate::road_raster::RoadLine;
use crate::space::WorldCell;
use crate::way::quickest_way;
use crate::world::World;

/// How far round the party a way is looked for, in cells: first near by, and
/// further only when that does not lead on. The first two lie inside the
/// bubble or a chunk past it. PLACEHOLDER.
const REACHES: [i32; 3] = [28, 64, 160];

/// How far along the line a stretch must lead before no wider look is taken,
/// in cells.
const FAR_ENOUGH: i64 = 12;

/// How far off the line a stretch may end, in cells: a tree may stand on it.
const BESIDE: i32 = 2;

/// How far along the trail from where the party was it is looked for, in half
/// cells: further than it walks between two looks.
const NEAR_BY: i64 = 128;

/// What a cell of road and any other cell cost to cross, straight. Near
/// enough what they take to walk, so the party keeps to a road beside it.
const ROAD_COST: u32 = 6;
const OPEN_COST: u32 = 10;

/// The way to where the party is going, as a line over the ground.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trail {
    pieces: Vec<Piece>,
    /// The gates it goes through. Towns are left and entered nowhere else.
    gates: Vec<WorldCell>,
    /// It ends as near to the point asked for as the party can come.
    pub short: bool,
}

/// Part of a trail: a stretch of a road's own line, or a line across country.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Piece {
    line: RoadTrack,
    /// Where on the line it starts, and whether it runs on from there or
    /// back.
    start: i64,
    forward: bool,
    length: i64,
    /// How long the pieces before it are, all in half cells.
    before: i64,
}

impl Piece {
    /// The place on its line `along` the trail.
    fn on_line(&self, along: i64) -> i64 {
        let on = (along - self.before).clamp(0, self.length);
        self.start + if self.forward { on } else { -on }
    }
}

/// Cells to walk, one after another, each beside or cornerwise from the last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stretch {
    /// The first is where the party stands.
    pub cells: Vec<WorldCell>,
    /// How far along the trail the last of them is, in half cells.
    pub along: i64,
}

impl Trail {
    fn new(gates: Vec<WorldCell>, short: bool) -> Trail {
        Trail {
            pieces: Vec::new(),
            gates,
            short,
        }
    }

    /// Goes on along `line` from `start`, to its end or back to its
    /// beginning.
    fn go_on(&mut self, line: RoadTrack, start: i64, forward: bool) {
        let length = if forward {
            line.length() - start
        } else {
            start
        };
        if length > 0 {
            self.pieces.push(Piece {
                line,
                start,
                forward,
                length,
                before: self.length(),
            });
        }
    }

    /// Goes on straight from each of `points` to the next.
    fn cross(&mut self, mut points: Vec<WorldCell>) {
        points.dedup();
        let line = RoadTrack::of(&RoadLine {
            from: String::new(),
            to: String::new(),
            points,
        });
        self.go_on(line, 0, true);
    }

    /// The way to `dest` from where the party stands, as travelling there
    /// goes: across country to the road if it is off one, and by the roads
    /// from there. `None` when no drawn road leads there, or the party is
    /// there.
    pub fn to_place(world: &World, gen: &WorldGen, dest: PlaceId) -> Option<Trail> {
        let (here, _) = party_cell(world, gen).ok()?;
        let mut trail = Trail::new(Vec::new(), false);
        let mut last = here;
        let mut at = world.party_at;
        let first = if world.away() {
            Some(quickest_way(world, gen, dest)?)
        } else {
            None
        };
        if let Some(way) = first.as_ref().filter(|way| !way.legs.is_empty()) {
            let legs = way.legs.iter().map(|leg| leg.cell);
            trail.cross([here].into_iter().chain(legs).collect());
            last = way.legs.last()?.cell;
        }
        // The road from `a` to `b`, all of it or from the point nearest to
        // where the trail ends so far.
        let mut take = |a: PlaceId, b: PlaceId, joins: bool| {
            let key = |id: PlaceId| world.place(id).map(|place| place.key.as_str());
            let track = gen.track(key(a)?, key(b)?)?;
            let forward = Some(track.from.as_str()) == key(a);
            let start = match (joins, forward) {
                (true, _) => track.nearest(last),
                (false, true) => 0,
                (false, false) => track.length(),
            };
            let (first, end) = track.ends();
            trail.gates.extend([first, end]);
            let joint = track.cell_at(start);
            if !joins && joint != last {
                trail.cross(vec![last, joint]);
            }
            last = if forward { end } else { first };
            trail.go_on(track, start, forward);
            Some(())
        };
        if let Some(way) = first {
            take(way.from, way.to, true)?;
            at = way.to;
        }
        if at != dest {
            let stops = if !world.away() && world.road_between(at, dest).is_some() {
                vec![dest]
            } else {
                world.shortest_route(at, dest)?.stops
            };
            for stop in stops {
                take(at, stop, false)?;
                at = stop;
            }
        } else if !world.away() {
            return None;
        }
        // Standing at the very end of the road, there is none left to walk.
        (!trail.pieces.is_empty()).then_some(trail)
    }

    /// The way across country to `to`, or as near to it as the party can
    /// come ([`way_across`]). `None` when it can come no nearer.
    pub fn to_point(world: &World, gen: &WorldGen, to: WorldCell) -> Option<Trail> {
        let (here, _) = party_cell(world, gen).ok()?;
        let way = way_across(world, gen, to)?;
        let gates = way.out.map(|_| way.start);
        let legs = way.legs.iter().map(|leg| leg.cell);
        let points: Vec<WorldCell> = [here, way.start].into_iter().chain(legs).collect();
        if points.iter().all(|&point| point == here) {
            return None;
        }
        let mut trail = Trail::new(gates.into_iter().collect(), way.short);
        trail.cross(points);
        Some(trail)
    }

    /// Where it ends.
    pub fn end(&self) -> WorldCell {
        self.spot(self.length()).0
    }

    /// How long it is, in half cells.
    pub fn length(&self) -> i64 {
        self.pieces
            .last()
            .map_or(0, |last| last.before + last.length)
    }

    /// The point `along` half cells along it: a cell, and where in it from
    /// its centre, in 1024ths of a cell. Walking from one such point to the
    /// next keeps to the line, and so to a road's own cells, which the
    /// straight line between their centres does not.
    pub fn spot(&self, along: i64) -> (WorldCell, (i32, i32)) {
        let k = self.pieces.partition_point(|piece| piece.before <= along);
        let piece = &self.pieces[k.max(1) - 1];
        piece.line.spot_at(piece.on_line(along))
    }

    /// How far along it the point nearest `cell` is, in half cells, looking
    /// only within [`NEAR_BY`] of `near`.
    pub fn along(&self, cell: WorldCell, near: i64) -> i64 {
        let from = (near - NEAR_BY).max(0);
        let to = (near + NEAR_BY).min(self.length());
        let gap = |along: i64| straight(self.spot(along).0, cell);
        (from..=to)
            .min_by_key(|&along| (gap(along), (along - near).abs()))
            .unwrap_or(near)
    }

    /// The cells to walk from `from`, which is `along` half cells along the
    /// trail, over the `ground`: the height and flags of a cell, or `None`
    /// where nothing is known of it. It leads as far along as can be reached
    /// near by, or round by further away, and keeps off the cells in `shun`.
    /// `None` when nothing leads on.
    pub fn next_stretch(
        &self,
        mut ground: impl FnMut(WorldCell) -> Option<(i16, u8)>,
        from: WorldCell,
        along: i64,
        shun: &[WorldCell],
    ) -> Option<Stretch> {
        let mut best: Option<Stretch> = None;
        for reach in REACHES {
            let flood = Flood::over(&mut ground, from, reach, &self.gates, shun);
            let found = self.furthest(&flood, along, i64::from(reach));
            if let Some(found) = found.filter(|f| best.as_ref().is_none_or(|b| f.along > b.along)) {
                best = Some(found);
            }
            let on = best.as_ref().map_or(0, |found| found.along - along);
            if on >= 2 * FAR_ENOUGH || along + on >= self.length() {
                break;
            }
        }
        best
    }

    /// The way to the furthest point of the trail that `flood` came to, or to
    /// a cell beside it.
    fn furthest(&self, flood: &Flood, along: i64, reach: i64) -> Option<Stretch> {
        // A trail that winds comes back within reach further on, but the
        // first turn of it is the one to walk.
        let last = (along + 2 * 2 * reach).min(self.length());
        let to = |s: i64, off: i32| {
            let cell = flood.reached_round(self.spot(s).0, off)?;
            Some(Stretch {
                cells: flood.way_to(cell),
                along: s,
            })
        };
        let points = || (along + 1..=last).rev();
        let on_it = points().find_map(|s| to(s, 0));
        // The end itself is where the party is going; beside it is not there.
        let beside = points()
            .skip_while(|&s| s == self.length())
            .find_map(|s| (1..=BESIDE).find_map(|off| to(s, off)));
        // Beside the trail only where it leads clearly further than on it, as
        // by a tree that stands on the last of it that is near.
        match (on_it, beside) {
            (Some(on), Some(by)) if by.along > on.along + 2 * FAR_ENOUGH => Some(by),
            (None, by) => by,
            (on, _) => on,
        }
    }
}

/// The cheapest ways from a cell to every cell round it that can be walked
/// to.
struct Flood {
    corner: WorldCell,
    side: i32,
    /// What reaching each cell costs, and the cell before it.
    reached: Vec<Option<(u32, usize)>>,
    start: usize,
}

impl Flood {
    fn over(
        ground: &mut impl FnMut(WorldCell) -> Option<(i16, u8)>,
        from: WorldCell,
        reach: i32,
        gates: &[WorldCell],
        shun: &[WorldCell],
    ) -> Flood {
        let side = 2 * reach + 1;
        let corner = from.offset(-reach, -reach);
        let mut flood = Flood {
            corner,
            side,
            reached: vec![None; (side * side) as usize],
            start: 0,
        };
        flood.start = flood.index(from).expect("the middle is inside");
        // Each cell is looked up once.
        type Known = Option<Option<(i16, u8)>>;
        let mut known: Vec<Known> = vec![None; flood.reached.len()];
        let mut look = |flood: &Flood, cell: WorldCell| -> Option<(usize, (i16, u8))> {
            let i = flood.index(cell)?;
            let seen = *known[i].get_or_insert_with(|| {
                if shun.contains(&cell) {
                    return None;
                }
                let (height, flags) = ground(cell)?;
                // Whatever it stands in, the party can step out of.
                let flags = if cell == from {
                    flags & !BLOCKED
                } else {
                    flags
                };
                Some((height, flags))
            });
            seen.map(|found| (i, found))
        };
        let joins = |a: (WorldCell, (i16, u8)), b: (WorldCell, (i16, u8))| {
            let walls = (a.1 .1 ^ b.1 .1) & STAMP != 0;
            cells_join(a.1, b.1) && (!walls || gates.contains(&a.0) || gates.contains(&b.0))
        };
        let on_road = |(_, flags): (i16, u8)| flags & ROAD != 0;
        let mut open = BinaryHeap::from([Reverse((0u32, flood.start))]);
        flood.reached[flood.start] = Some((0, flood.start));
        while let Some(Reverse((cost, i))) = open.pop() {
            if flood.reached[i].is_some_and(|(least, _)| least < cost) {
                continue;
            }
            let cell = flood.cell(i);
            let Some((_, here)) = look(&flood, cell) else {
                continue;
            };
            let mut step = |flood: &mut Flood, to: usize, one: u32| {
                let next = cost + one;
                if flood.reached[to].is_none_or(|(least, _)| next < least) {
                    flood.reached[to] = Some((next, i));
                    open.push(Reverse((next, to)));
                }
            };
            for (dx, dy) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
                // The cell ahead, the one to its right, and the corner between
                // them, which is cut only where both can be walked round.
                let ahead = cell.offset(dx, dy);
                let right = cell.offset(-dy, dx);
                let corner = cell.offset(dx - dy, dy + dx);
                let Some(a) = look(&flood, ahead) else {
                    continue;
                };
                if !joins((cell, here), (ahead, a.1)) {
                    continue;
                }
                step(
                    &mut flood,
                    a.0,
                    if on_road(a.1) { ROAD_COST } else { OPEN_COST },
                );
                let (Some(r), Some(c)) = (look(&flood, right), look(&flood, corner)) else {
                    continue;
                };
                if joins((cell, here), (right, r.1))
                    && joins((ahead, a.1), (corner, c.1))
                    && joins((right, r.1), (corner, c.1))
                {
                    // A corner cut off the road is not walked by road.
                    let by_road = on_road(a.1) && on_road(r.1) && on_road(c.1);
                    let one = if by_road { ROAD_COST } else { OPEN_COST };
                    step(&mut flood, c.0, one * 7 / 5);
                }
            }
        }
        flood
    }

    fn index(&self, cell: WorldCell) -> Option<usize> {
        let (x, y) = (cell.x - self.corner.x, cell.y - self.corner.y);
        let inside = (0..self.side).contains(&x) && (0..self.side).contains(&y);
        inside.then(|| (y * self.side + x) as usize)
    }

    fn cell(&self, i: usize) -> WorldCell {
        let i = i as i32;
        self.corner.offset(i % self.side, i / self.side)
    }

    /// The cheapest cell it came to on the square `off` cells round `point`,
    /// the start aside.
    fn reached_round(&self, point: WorldCell, off: i32) -> Option<WorldCell> {
        (-off..=off)
            .flat_map(|dy| (-off..=off).map(move |dx| (dx, dy)))
            .filter(|(dx, dy)| dx.abs().max(dy.abs()) == off)
            .filter_map(|(dx, dy)| {
                let cell = point.offset(dx, dy);
                let i = self.index(cell)?;
                let (cost, _) = self.reached[i]?;
                (i != self.start).then_some((cost, cell))
            })
            .min()
            .map(|(_, cell)| cell)
    }

    /// The cells from the start to `cell`, both among them.
    fn way_to(&self, cell: WorldCell) -> Vec<WorldCell> {
        let mut cells = vec![cell];
        let mut i = self.index(cell).expect("it was reached");
        while i != self.start {
            i = self.reached[i].expect("a reached cell has one before it").1;
            cells.push(self.cell(i));
        }
        cells.reverse();
        cells
    }
}
