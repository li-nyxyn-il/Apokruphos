//! Creatures near the party (Fauna 6.4 to 6.6, milestone Mob3): the animals
//! that stand and wander in the active bubble ([`Bubble`]) while the party
//! is on the ground.
//!
//! They belong to the bubble, as the people standing in it do, and never to
//! the [`World`]: nothing here changes the world or draws from its random
//! stream, so a replay of the world's commands is the same with them or
//! without.
//!
//! **Where they come from.** Each chunk may hold one group a day
//! ([`spawn_chunk`]), drawn from the game seed, the day and the chunk. The
//! species comes from the encounter table of the chunk's biome
//! ([`crate::encounter`]) by weight among those about at the hour. A biome
//! with no table, and ground with no biome, have none. When a chunk comes
//! into the bubble its group is there; when a creature's chunk leaves the
//! bubble the creature goes with it.
//!
//! **What they do.** Time is cut into steps of [`ROAM_TICK`], in which a
//! creature may walk one cell ([`Bubble::advance_mobs`]). Each decides now
//! and then to rest, feed or wander, and turns back when it strays from the
//! chunk it came from. They walk by the rule people do ([`cells_join`]), so
//! cliffs and water stop them, and they keep out of towns.
//!
//! Every draw is keyed by the creature and the step, never by how many
//! draws came before, so the same time in one piece or in many gives the
//! same creatures in the same cells.
//!
//! `ASSUMPTION`: Fauna 6.4 puts the bubble's radius at 96 cells. Today's
//! bubble is 96 cells across, so creatures live in that smaller area.
//!
//! Not here yet: noticing the party, fleeing, stalking and attacking, and
//! spirits (Mob4), which are never in an encounter table.

use std::collections::{BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::bubble::{Bubble, WorldGen};
use crate::calendar::Date;
use crate::chunk::{cell_walkable, cells_join, Chunk, BLOCKED, CLIFF, ROAD, STAMP, WATER};
use crate::encounter::{encounter_tables, EncounterTable};
use crate::mob::{mob, Family, MobId};
use crate::offroad::step_quarters;
use crate::rng::{derive, roll_chance, roll_range};
use crate::space::{ChunkCoord, WorldCell, CHUNK_SIZE};
use crate::units::Terrain;
use crate::world::World;

/// The domain of every draw about roaming creatures.
pub const DOMAIN_ROAM: u64 = 0x524F_414D_4552_5301;

/// Draw fields under [`DOMAIN_ROAM`]. Never renumber.
const ROAM_PRESENT: u64 = 1;
const ROAM_SPECIES: u64 = 2;
const ROAM_COUNT: u64 = 3;
const ROAM_ANCHOR: u64 = 4;
const ROAM_UID: u64 = 5;
const ROAM_DECIDE: u64 = 6;
const ROAM_STATE: u64 = 7;
const ROAM_HEADING: u64 = 8;
const ROAM_GRAZE: u64 = 9;

/// The most creatures in the bubble at once (Fauna 6.4, `ASSUMPTION`). A
/// group that would go over it stays away whole.
pub const MAX_ROAMING: usize = 16;

/// No creature appears within this many cells of the party.
pub const SPAWN_CLEARANCE: i32 = 30;

/// The chance out of 100 that a chunk holds a group on a day. PLACEHOLDER:
/// about one bubble in three holds one, and a party walking straight on
/// meets a new group about every 20 chunks it uncovers.
pub const GROUP_CHANCE: u32 = 5;

/// One step of a creature's time, in quarter-seconds: what a cell of road
/// costs a person, so a creature at a person's pace walks a cell a step.
pub const ROAM_TICK: u32 = step_quarters(Terrain::Road);

/// The most time creatures are walked through, in game minutes. After a
/// longer jump of the clock the bubble's creatures are drawn afresh, as if
/// the party had just dropped in. PLACEHOLDER.
pub const CATCH_UP_MINUTES: u64 = 60;

/// How far apart a group spreads, counted in cells around its middle for
/// each member. PLACEHOLDER.
const SPREAD: usize = 5;
/// How many cells of a chunk are tried as the middle of its group.
const ANCHOR_TRIES: u64 = 8;
/// About how many steps pass between a creature's decisions. PLACEHOLDER.
const DECIDE_EVERY: u64 = 20;
/// How many steps a wandering creature keeps to a heading. PLACEHOLDER.
const HEADING_STEPS: u64 = 8;
/// One step in this many, a feeding creature moves a cell. PLACEHOLDER.
const GRAZE_EVERY: u64 = 10;
/// How far from the middle of its home chunk a creature strays before it
/// turns back, and how near it comes before it stops. PLACEHOLDER.
const HOME_RANGE: i32 = 28;
const HOME_NEAR: i32 = 12;

/// A roaming creature's key, the same whenever the same day's group of the
/// same chunk is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MobUid(pub u64);

/// What a creature is doing (Fauna 6.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum MobState {
    /// Standing or lying still.
    Idle,
    /// Walking about.
    Wander,
    /// Feeding, moving a little.
    Forage,
    /// Has noticed the party and watches it.
    Alert,
    /// Running from the party.
    Flee,
    /// Following the party unseen.
    Stalk,
    /// Coming at the party.
    Attack,
    /// Walking back to where it came from.
    Return,
}

/// One creature in the bubble (Fauna 8.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobInstance {
    pub uid: MobUid,
    pub def: MobId,
    pub cell: WorldCell,
    /// The chunk it was drawn for.
    pub home: ChunkCoord,
    pub state: MobState,
}

/// Days since the start of the calendar, as the draws count them.
pub(crate) fn day_number(date: Date) -> u64 {
    u64::from(date.days_since(Date {
        year: 0,
        day_of_year: 0,
    }))
}

/// A chunk's column and row as draw fields.
fn chunk_fields(coord: ChunkCoord) -> [u64; 2] {
    [i64::from(coord.x) as u64, i64::from(coord.y) as u64]
}

/// Whether a creature can stand on a cell with these flags: ground a person
/// can stand on that is not water (nor a bridge over it), a cliff's edge or
/// inside a town.
pub fn can_stand(flags: u8) -> bool {
    cell_walkable(flags) && flags & (WATER | CLIFF | BLOCKED | STAMP) == 0
}

/// The four cells next door, in the order the draws count them.
fn next_door(cell: WorldCell) -> [WorldCell; 4] {
    [
        cell.offset(1, 0),
        cell.offset(0, 1),
        cell.offset(-1, 0),
        cell.offset(0, -1),
    ]
}

/// The group that `chunk` holds on `day`, met at `hour`, each creature on a
/// cell of the chunk it can stand on; empty when it holds none. The members
/// stand together on ground they can walk between. Roads are left clear,
/// and a chunk any town stands in holds none.
pub fn spawn_chunk(
    seed: u64,
    day: u64,
    chunk: &Chunk,
    table: &EncounterTable,
    hour: u8,
) -> Vec<MobInstance> {
    let [x, y] = chunk_fields(chunk.coord);
    let draw = |field: u64, n: u64| derive(seed, DOMAIN_ROAM, &[field, day, x, y, n]);
    if !roll_chance(draw(ROAM_PRESENT, 0), GROUP_CHANCE) {
        return Vec::new();
    }
    let side = CHUNK_SIZE as u32;
    if (0..side).any(|cy| (0..side).any(|cx| chunk.stamped(cx, cy))) {
        return Vec::new();
    }
    let Some(def) = table.pick(hour, draw(ROAM_SPECIES, 0)).and_then(mob) else {
        return Vec::new();
    };
    let (fewest, most) = def.group;
    let count = roll_range(
        draw(ROAM_COUNT, 0),
        u32::from(fewest),
        u32::from(most).min(MAX_ROAMING as u32),
    ) as usize;
    let Some(cells) = (0..ANCHOR_TRIES).find_map(|n| {
        let at = draw(ROAM_ANCHOR, n);
        let anchor = (
            (at % u64::from(side)) as u32,
            ((at >> 32) % u64::from(side)) as u32,
        );
        stand_together(chunk, anchor, count)
    }) else {
        return Vec::new();
    };
    cells
        .into_iter()
        .enumerate()
        .map(|(i, cell)| MobInstance {
            uid: MobUid(draw(ROAM_UID, i as u64)),
            def: def.id.clone(),
            cell,
            home: chunk.coord,
            state: MobState::Idle,
        })
        .collect()
}

/// `count` cells around `anchor` for a group to stand on, spread out over
/// ground of the chunk that joins up; `None` where there is too little.
fn stand_together(chunk: &Chunk, anchor: (u32, u32), count: usize) -> Option<Vec<WorldCell>> {
    let clear = |(x, y): (u32, u32)| {
        let flags = chunk.flags(x, y);
        can_stand(flags) && flags & ROAD == 0
    };
    if !clear(anchor) {
        return None;
    }
    let wanted = (count - 1) * SPREAD + 1;
    let side = CHUNK_SIZE as u32;
    let mut seen = BTreeSet::from([anchor]);
    let mut queue = VecDeque::from([anchor]);
    let mut found = Vec::new();
    while let Some(at) = queue.pop_front() {
        found.push(at);
        if found.len() == wanted {
            return Some(
                found
                    .into_iter()
                    .step_by(SPREAD)
                    .map(|(x, y)| chunk.coord.cell(x, y))
                    .collect(),
            );
        }
        let (x, y) = at;
        for next in [
            (x + 1, y),
            (x, y + 1),
            (x.wrapping_sub(1), y),
            (x, y.wrapping_sub(1)),
        ] {
            if next.0 < side
                && next.1 < side
                && clear(next)
                && chunk.joins(at, next)
                && seen.insert(next)
            {
                queue.push_back(next);
            }
        }
    }
    None
}

impl Bubble {
    /// Draws the creatures of `coords`, chunks that have just come into the
    /// bubble, and adds each group that is clear of the party
    /// ([`SPAWN_CLEARANCE`]), fits under [`MAX_ROAMING`] and is not here
    /// already.
    pub(crate) fn fill_with_mobs(&mut self, world: &World, gen: &WorldGen, coords: &[ChunkCoord]) {
        let day = day_number(world.date);
        for coord in coords {
            let Some(chunk) = self.chunks.get(coord) else {
                continue;
            };
            let middle = CHUNK_SIZE as u32 / 2;
            let Some(table) = chunk
                .biome(middle, middle)
                .and_then(|i| gen.maps.table.biomes.get(i))
                .and_then(|biome| encounter_tables().get(&biome.key))
            else {
                continue;
            };
            let group = spawn_chunk(self.seed, day, chunk, table, world.hour as u8);
            let here = |uid: MobUid| self.mobs.iter().any(|m| m.uid == uid);
            let clear = group.iter().all(|m| {
                !within(m.cell, self.party, SPAWN_CLEARANCE)
                    && !here(m.uid)
                    && !self.occupied(m.cell, None)
            });
            if clear && self.mobs.len() + group.len() <= MAX_ROAMING {
                self.mobs.extend(group);
            }
        }
    }

    /// Whether the party, a person or a creature other than `but` stands on
    /// `cell`.
    fn occupied(&self, cell: WorldCell, but: Option<MobUid>) -> bool {
        self.party == cell
            || self.people.iter().any(|&(_, at)| at == cell)
            || self
                .mobs
                .iter()
                .any(|m| m.cell == cell && Some(m.uid) != but)
    }

    /// Whether the creature `uid` can step from `from` to `to` next door.
    fn mob_can_step(&self, uid: MobUid, from: WorldCell, to: WorldCell) -> bool {
        let (Some(a), Some(b)) = (self.cell(from), self.cell(to)) else {
            return false;
        };
        can_stand(b.1) && cells_join(a, b) && !self.occupied(to, Some(uid))
    }

    /// Lets `quarters` quarter-seconds of game time pass for the creatures:
    /// each rests, feeds or wanders, a cell at most each [`ROAM_TICK`]. The
    /// time left over of a step is kept for the next call, so many short
    /// calls come to the same as one long one. Longer than
    /// [`CATCH_UP_MINUTES`] is cut to that.
    pub fn advance_mobs(&mut self, quarters: u32) {
        let most = CATCH_UP_MINUTES as u32 * crate::offroad::QUARTERS_PER_MINUTE;
        let tick = u64::from(ROAM_TICK);
        let before = self.mob_quarters / tick;
        self.mob_quarters += u64::from(quarters.min(most));
        for step in before..self.mob_quarters / tick {
            for i in 0..self.mobs.len() {
                self.mob_step(i, step);
            }
        }
    }

    /// One [`ROAM_TICK`], number `step`, of creature `i`.
    fn mob_step(&mut self, i: usize, step: u64) {
        let MobInstance {
            uid,
            cell,
            home,
            state,
            ..
        } = self.mobs[i];
        let draw = |field: u64, n: u64| derive(self.seed, DOMAIN_ROAM, &[field, uid.0, n]);
        let middle = home.cell(CHUNK_SIZE as u32 / 2, CHUNK_SIZE as u32 / 2);
        let strayed = away(cell, middle);
        let state = if strayed > HOME_RANGE {
            MobState::Return
        } else if state == MobState::Return {
            if strayed > HOME_NEAR {
                MobState::Return
            } else {
                MobState::Idle
            }
        } else if draw(ROAM_DECIDE, step).is_multiple_of(DECIDE_EVERY) {
            let feeds = !matches!(
                mob(&self.mobs[i].def).map(|def| def.family),
                Some(Family::Predator | Family::SmallPredator)
            );
            // PLACEHOLDER shares of the day.
            match draw(ROAM_STATE, step) % 100 {
                0..40 => MobState::Idle,
                40..75 if feeds => MobState::Forage,
                40..75 => MobState::Idle,
                _ => MobState::Wander,
            }
        } else {
            state
        };
        let heading = (draw(ROAM_HEADING, step / HEADING_STEPS) % 4) as usize;
        let to = match state {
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

/// How far apart two cells are, by the longer of their columns and rows.
fn away(a: WorldCell, b: WorldCell) -> i32 {
    (a.x - b.x).abs().max((a.y - b.y).abs())
}

/// The square of the straight distance between two cells.
fn squared(a: WorldCell, b: WorldCell) -> i64 {
    i64::from(a.x - b.x).pow(2) + i64::from(a.y - b.y).pow(2)
}

/// Whether two cells are at most `cells` apart in a straight line.
fn within(a: WorldCell, b: WorldCell, cells: i32) -> bool {
    squared(a, b) <= i64::from(cells).pow(2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Rough ground: strips of water, cliff's edge, blocked cells, road and
    /// a two-step rise with no cliff flag, between strips of clear ground.
    fn rough(coord: ChunkCoord) -> Chunk {
        let side = CHUNK_SIZE as usize;
        let mut height = vec![5; side * side];
        let mut flags = vec![0; side * side];
        for i in 0..side * side {
            match i % side {
                4 => flags[i] = WATER,
                10 => flags[i] = CLIFF,
                16 => flags[i] = BLOCKED,
                22 => flags[i] = ROAD,
                28.. => height[i] = 7,
                _ => {}
            }
        }
        Chunk::from_layers(coord, height, flags)
    }

    /// Over many seeds, creatures appear and an hour later still stand only
    /// on clear ground, and none has crossed what a person could not.
    #[test]
    fn creatures_never_stand_on_or_cross_ground_that_stops_them() {
        let table = &encounter_tables()["greenwood"];
        let chunk = rough(ChunkCoord::new(0, 0));
        let walls = [4, 10, 16, 28];
        let strip = |cell: WorldCell| {
            let x = cell.in_chunk().0;
            assert!(![4, 10, 16].contains(&x), "a creature stands on column {x}");
            walls.iter().filter(|&&wall| wall <= x).count()
        };
        let mut moved = 0;
        for seed in 0..400 {
            let mobs = spawn_chunk(seed, 1, &chunk, table, 12);
            if mobs.is_empty() {
                continue;
            }
            assert!(mobs.iter().all(|m| m.cell.in_chunk().0 != 22), "on a road");
            let mut bubble = Bubble {
                minute: 0,
                seed,
                centre: chunk.coord,
                party: WorldCell::new(-100, -100),
                road: None,
                chunks: BTreeMap::from([(chunk.coord, chunk.clone())]),
                people: Vec::new(),
                mobs: mobs.clone(),
                mob_quarters: 0,
            };
            for _ in 0..60 {
                bubble.advance_mobs(240);
                for (now, then) in bubble.mobs.iter().zip(&mobs) {
                    assert_eq!(strip(now.cell), strip(then.cell), "{now:?}");
                    moved += usize::from(now.cell != then.cell);
                }
            }
        }
        assert!(moved > 100);
    }

    /// A creature far from home walks back.
    #[test]
    fn a_strayed_creature_goes_home() {
        let flat = |x| {
            let coord = ChunkCoord::new(x, 0);
            let cells = (CHUNK_SIZE * CHUNK_SIZE) as usize;
            (
                coord,
                Chunk::from_layers(coord, vec![0; cells], vec![0; cells]),
            )
        };
        let home = ChunkCoord::new(0, 0);
        let mut bubble = Bubble {
            minute: 0,
            seed: 1,
            centre: home,
            party: WorldCell::new(-100, -100),
            road: None,
            chunks: (0..3).map(flat).collect(),
            people: Vec::new(),
            mobs: vec![MobInstance {
                uid: MobUid(1),
                def: MobId::new("deer"),
                cell: WorldCell::new(80, 16),
                home,
                state: MobState::Idle,
            }],
            mob_quarters: 0,
        };
        bubble.advance_mobs(ROAM_TICK);
        assert_eq!(bubble.mobs[0].state, MobState::Return);
        bubble.advance_mobs(52 * ROAM_TICK);
        assert!(away(bubble.mobs[0].cell, home.cell(16, 16)) <= HOME_NEAR);
        assert_ne!(bubble.mobs[0].state, MobState::Return);
    }
}
