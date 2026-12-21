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
//! **What they make of the party** (Fauna 6.5). A creature notices it at
//! [`NOTICE_DAY`] cells, or [`NOTICE_NIGHT`] in the dark, unless it is in a
//! town. Then its [`Temperament`] decides: a skittish or passive one watches
//! and runs, a hunting one stalks and then attacks, a territorial one
//! attacks only near its home, and a bound one stays put. Hunters and
//! territorial beasts keep away from a camp. An attacker next to the party
//! is a [`MobContact`], which [`Bubble::step`] and [`Bubble::pass_time`]
//! turn into [`Command::MeetMobs`]; the party can go after one it sees with
//! [`Bubble::hunt`]. Either way the group leaves the bubble for the fight.
//! When the party wins, the group is gone for good, and its chunk holds
//! none for [`CLEARED_DAYS`] ([`World::cleared`]).
//!
//! **Wraiths** (Fauna 6.8, milestone Mob4). The *mahni* are in no encounter
//! table. They come only while [`World::wraiths_abroad`] holds, at night and
//! in fog, and only on ground at or above [`MOUNTAIN_ELEVATION`]: each chunk
//! may give a group each such hour ([`spawn_wraiths`]). They drift downhill
//! up to [`DESCENT`] cells from where they came, no camp keeps them off,
//! and all are gone the moment it is day or the fog lifts. No other spirit
//! ever comes this way: the kryptids are brought by stories.

use std::collections::{BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::bubble::{Bubble, BubbleError, WorldGen};
use crate::calendar::Date;
use crate::chunk::{cell_walkable, cells_join, Chunk, BLOCKED, CLIFF, ROAD, STAMP, WATER};
use crate::combat::MOUNTAIN_ELEVATION;
use crate::command::{Command, Event};
use crate::encounter::{encounter_tables, EncounterTable};
use crate::maps::STEP_METRES;
use crate::mob::{mob, Family, MobDef, MobId, Spirit, Temperament};
use crate::offroad::step_quarters;
use crate::rng::{derive, roll_chance, roll_range};
use crate::space::{ChunkCoord, WorldCell, CHUNK_SIZE};
use crate::units::Terrain;
use crate::weather::absolute_hour;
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
const WRAITH_PRESENT: u64 = 10;
const WRAITH_COUNT: u64 = 11;
const WRAITH_ANCHOR: u64 = 12;
const WRAITH_UID: u64 = 13;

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

/// How far off a creature notices the party, in cells, by day and in the
/// dark (Fauna 6.5, `ASSUMPTION`). PLACEHOLDER.
pub const NOTICE_DAY: i32 = 30;
pub const NOTICE_NIGHT: i32 = 15;

/// How many days a chunk stays empty once the party has killed or driven
/// off its group: one season (FAU-03, ruled 21 Dec 2026).
pub const CLEARED_DAYS: u64 = 100;

/// How far off the party can see a creature to hunt it, in cells.
/// PLACEHOLDER.
pub const HUNT_SIGHT: i32 = 30;

/// How near a stalking creature comes before it attacks, in cells.
/// PLACEHOLDER.
const STRIKE_RANGE: i32 = 8;
/// How near its home chunk's middle the party must be for a territorial
/// creature to attack. PLACEHOLDER.
const TERRITORY: i32 = 24;
/// How far from the party the ways to it are worked out, in cells: past the
/// farthest a creature notices it, so a hunter can go round something.
const CHASE_REACH: i32 = NOTICE_DAY + 12;
/// Steps to the party where there is no way.
const NO_WAY: u16 = u16::MAX;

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

/// The species of the mountain wraiths.
const MAHNI: &str = "mahni";
/// The chance out of 100 that a chunk of high ground gives a group of
/// wraiths in an hour they walk. PLACEHOLDER.
pub const WRAITH_CHANCE: u32 = 5;
/// How far wraiths come down from the middle of the chunk they appeared in,
/// in cells. PLACEHOLDER.
pub const DESCENT: i32 = 48;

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

/// A group of creatures that has reached the party.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MobContact {
    pub mob: MobId,
    /// How many of the group are in the bubble.
    pub count: u8,
    /// The chunk the group came from.
    pub home: ChunkCoord,
}

/// What the world is like for the creatures while time passes.
#[derive(Clone, Copy, Debug)]
struct Senses {
    daylight: bool,
    camped: bool,
    /// The party is on a town's ground, where creatures leave it alone.
    sheltered: bool,
}

/// How many steps each cell around the party is from it, over ground a
/// creature can walk.
struct Ways {
    corner: WorldCell,
    steps: Vec<u16>,
}

impl Ways {
    const SIDE: i32 = 2 * CHASE_REACH + 1;

    fn to_party(bubble: &Bubble) -> Ways {
        let mut ways = Ways {
            corner: bubble.party.offset(-CHASE_REACH, -CHASE_REACH),
            steps: vec![NO_WAY; (Ways::SIDE * Ways::SIDE) as usize],
        };
        let mut queue = VecDeque::from([(bubble.party, 0)]);
        if let Some(i) = ways.index(bubble.party) {
            ways.steps[i] = 0;
        }
        while let Some((at, steps)) = queue.pop_front() {
            let Some(here) = bubble.cell(at) else {
                continue;
            };
            for next in next_door(at) {
                let (Some(i), Some(there)) = (ways.index(next), bubble.cell(next)) else {
                    continue;
                };
                if ways.steps[i] == NO_WAY && can_stand(there.1) && cells_join(here, there) {
                    ways.steps[i] = steps + 1;
                    queue.push_back((next, steps + 1));
                }
            }
        }
        ways
    }

    fn index(&self, cell: WorldCell) -> Option<usize> {
        let (x, y) = (cell.x - self.corner.x, cell.y - self.corner.y);
        let inside = (0..Ways::SIDE).contains(&x) && (0..Ways::SIDE).contains(&y);
        inside.then_some((y * Ways::SIDE + x) as usize)
    }

    fn from(&self, cell: WorldCell) -> u16 {
        self.index(cell).map_or(NO_WAY, |i| self.steps[i])
    }
}

/// Days since the start of the calendar, as the draws count them.
pub(crate) fn day_number(date: Date) -> u64 {
    u64::from(date.days_since(Date {
        year: 0,
        day_of_year: 0,
    }))
}

/// Whether the party beat the group of `chunk` within [`CLEARED_DAYS`].
fn is_cleared(world: &World, chunk: ChunkCoord) -> bool {
    let day = day_number(world.date);
    let cleared = world.cleared.get(&chunk);
    cleared.is_some_and(|&on| day < on + CLEARED_DAYS)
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

/// The wraiths that `chunk` gives in the absolute game hour `hour`, when
/// they walk: a group standing at or above [`MOUNTAIN_ELEVATION`], off the
/// roads. Empty in most hours, and always on low ground or where a town
/// stands.
pub fn spawn_wraiths(seed: u64, hour: u64, chunk: &Chunk) -> Vec<MobInstance> {
    let [x, y] = chunk_fields(chunk.coord);
    let draw = |field: u64, n: u64| derive(seed, DOMAIN_ROAM, &[field, hour, x, y, n]);
    let side = CHUNK_SIZE as u32;
    if !roll_chance(draw(WRAITH_PRESENT, 0), WRAITH_CHANCE)
        || (0..side).any(|cy| (0..side).any(|cx| chunk.stamped(cx, cy)))
    {
        return Vec::new();
    }
    let Some(def) = mob(&MobId::new(MAHNI)) else {
        return Vec::new();
    };
    let (fewest, most) = def.group;
    let count = roll_range(draw(WRAITH_COUNT, 0), u32::from(fewest), u32::from(most)) as usize;
    let high = |cell: &WorldCell| {
        let (cx, cy) = cell.in_chunk();
        i64::from(chunk.height(cx, cy)) * i64::from(STEP_METRES) >= i64::from(MOUNTAIN_ELEVATION)
    };
    let cells = (0..ANCHOR_TRIES).find_map(|n| {
        let at = draw(WRAITH_ANCHOR, n);
        let anchor = (
            (at % u64::from(side)) as u32,
            ((at >> 32) % u64::from(side)) as u32,
        );
        stand_together(chunk, anchor, count).filter(|cells| cells.iter().all(high))
    });
    cells
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(i, cell)| MobInstance {
            uid: MobUid(draw(WRAITH_UID, i as u64)),
            def: def.id.clone(),
            cell,
            home: chunk.coord,
            state: MobState::Idle,
        })
        .collect()
}

/// Whether `id` is a plain wraith, which walks by its own rules.
fn is_wraith(id: &MobId) -> bool {
    mob(id).is_some_and(|def| def.spirit == Some(Spirit::Wraith))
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
            let middle = CHUNK_SIZE as u32 / 2;
            let Some(table) = chunk
                .biome(middle, middle)
                .and_then(|i| gen.maps.table.biomes.get(i))
                .and_then(|biome| encounter_tables().get(&biome.key))
            else {
                continue;
            };
            let group = spawn_chunk(self.seed, day, chunk, table, world.hour as u8);
            self.admit(group);
        }
    }

    /// Adds a group that is clear of the party ([`SPAWN_CLEARANCE`]), fits
    /// under [`MAX_ROAMING`] and is not here already.
    fn admit(&mut self, group: Vec<MobInstance>) {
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

    /// Sends every wraith away when they may not walk
    /// ([`World::wraiths_abroad`]), and otherwise draws those of `coords`,
    /// chunks new to the bubble or to the hour.
    pub(crate) fn call_wraiths(&mut self, world: &World, coords: &[ChunkCoord]) {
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
                self.admit(spawn_wraiths(self.seed, hour, chunk));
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
                sheltered,
            },
        )
    }

    fn roam(&mut self, quarters: u32, senses: Senses) -> Option<MobContact> {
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
    fn contact(&self, i: usize) -> MobContact {
        let MobInstance { def, home, .. } = &self.mobs[i];
        MobContact {
            mob: def.clone(),
            count: self.group_size(*home),
            home: *home,
        }
    }

    /// How many of the group from `home` are in the bubble.
    fn group_size(&self, home: ChunkCoord) -> u8 {
        self.mobs.iter().filter(|m| m.home == home).count() as u8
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
                self.meet(world, home, Command::MeetMobs { mob, count })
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
            mob,
            count: Some(self.group_size(home)),
        };
        self.meet(world, home, hunt)
    }

    /// Opens the fight with the group from `home`, which leaves the bubble
    /// for it. Refused, everything stays as it was.
    fn meet(
        &mut self,
        world: &mut World,
        home: ChunkCoord,
        command: Command,
    ) -> Result<Vec<Event>, BubbleError> {
        let events = world.apply(command).map_err(BubbleError::Refused)?;
        if let Some(fight) = world.fight.as_mut() {
            fight.roamed_from = Some(home);
        }
        self.mobs.retain(|m| m.home != home);
        Ok(events)
    }

    /// What creature `i` makes of the party: the state it puts it in, or
    /// `None` when it goes about its day.
    fn response(&self, i: usize, senses: Senses) -> Option<MobState> {
        let MobInstance {
            cell, home, state, ..
        } = self.mobs[i];
        let def = mob(&self.mobs[i].def)?;
        let notice = if senses.daylight {
            NOTICE_DAY
        } else {
            NOTICE_NIGHT
        };
        if senses.sheltered || !within(cell, self.party, notice) {
            return None;
        }
        let shy = || {
            // It watches from the outer third and runs from nearer, and one
            // that runs does not stop while it can still see the party.
            let near = within(cell, self.party, notice * 2 / 3);
            Some(if near || state == MobState::Flee {
                MobState::Flee
            } else {
                MobState::Alert
            })
        };
        match def.temperament {
            Temperament::Tame => None,
            Temperament::Bound => Some(MobState::Alert),
            Temperament::Hunting | Temperament::Territorial
                if senses.camped && !is_wraith(&def.id) =>
            {
                shy()
            }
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
    fn mob_step(&mut self, i: usize, step: u64, senses: Senses, ways: &mut Option<Ways>) -> bool {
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
    fn run_from_party(&mut self, i: usize) {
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
    fn close_in(&mut self, i: usize, ways: &Ways) {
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
    fn descend(&mut self, i: usize, step: u64, pace: u64) {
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
    fn mind_itself(&mut self, i: usize, step: u64) {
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

/// The middle cell of a chunk.
fn middle_of(chunk: ChunkCoord) -> WorldCell {
    chunk.cell(CHUNK_SIZE as u32 / 2, CHUNK_SIZE as u32 / 2)
}

/// How many cells a creature of `def` runs in step `step`: its fighting
/// pace against a person's walk, 1.5, 2 or 2.5 cells a step, the halves
/// every other step. A wraith drifts at half a person's pace whatever it
/// does (Fauna 6.6). PLACEHOLDER.
fn cells_run(def: &MobDef, step: u64) -> u64 {
    if def.spirit == Some(Spirit::Wraith) {
        return step % 2;
    }
    let halves = u64::from(def.combat_speed) / 4;
    halves * (step + 1) / 2 - halves * step / 2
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

    /// The party is where no creature minds it.
    const UNSEEN: Senses = Senses {
        daylight: true,
        camped: false,
        sheltered: true,
    };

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
                bubble.roam(240, UNSEEN);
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
        bubble.roam(ROAM_TICK, UNSEEN);
        assert_eq!(bubble.mobs[0].state, MobState::Return);
        bubble.roam(52 * ROAM_TICK, UNSEEN);
        assert!(away(bubble.mobs[0].cell, home.cell(16, 16)) <= HOME_NEAR);
        assert_ne!(bubble.mobs[0].state, MobState::Return);
    }

    const DAY: Senses = Senses {
        daylight: true,
        camped: false,
        sheltered: false,
    };

    /// Flat open ground, 3 by 3 chunks, the party in the middle of the
    /// middle one, and `count` of a species `off` cells east of it, whose
    /// home is the chunk `home`.
    fn meeting(def: &str, count: i32, off: i32, home: ChunkCoord) -> Bubble {
        let cells = (CHUNK_SIZE * CHUNK_SIZE) as usize;
        let chunks = (0..9).map(|i| {
            let coord = ChunkCoord::new(i % 3, i / 3);
            (
                coord,
                Chunk::from_layers(coord, vec![0; cells], vec![0; cells]),
            )
        });
        let party = WorldCell::new(48, 48);
        Bubble {
            minute: 0,
            seed: 1,
            centre: party.chunk(),
            party,
            road: None,
            chunks: chunks.collect(),
            people: Vec::new(),
            mobs: (0..count)
                .map(|i| MobInstance {
                    uid: MobUid(i as u64),
                    def: MobId::new(def),
                    cell: party.offset(off, i),
                    home,
                    state: MobState::Idle,
                })
                .collect(),
            mob_quarters: 0,
        }
    }

    const EAST: ChunkCoord = ChunkCoord::new(2, 1);

    fn gap(bubble: &Bubble) -> i64 {
        squared(bubble.mobs[0].cell, bubble.party)
    }

    #[test]
    fn grazers_watch_the_party_then_run_from_it() {
        // Skittish and passive.
        for def in ["deer", "bison"] {
            let mut bubble = meeting(def, 2, 27, EAST);
            assert_eq!(bubble.roam(ROAM_TICK, DAY), None);
            assert_eq!(bubble.mobs[0].state, MobState::Alert, "{def}");
            assert_eq!(gap(&bubble), 27 * 27, "it watches from where it is");

            let mut bubble = meeting(def, 2, 12, EAST);
            assert_eq!(bubble.roam(ROAM_TICK, DAY), None);
            assert_eq!(bubble.mobs[0].state, MobState::Flee, "{def}");
            assert_eq!(bubble.roam(30 * ROAM_TICK, DAY), None);
            assert!(gap(&bubble) > i64::from(NOTICE_DAY).pow(2) - 60, "{def}");

            // In the dark it has not noticed a party this far off.
            let mut bubble = meeting(def, 2, 18, EAST);
            let night = Senses {
                daylight: false,
                ..DAY
            };
            bubble.roam(ROAM_TICK, night);
            assert_eq!(bubble.mobs[0].state, MobState::Idle, "{def}");
        }
    }

    #[test]
    fn hunters_stalk_then_attack_together_but_keep_from_a_camp() {
        let mut bubble = meeting("wolf", 3, 25, EAST);
        assert_eq!(bubble.roam(ROAM_TICK, DAY), None);
        assert_eq!(bubble.mobs[0].state, MobState::Stalk);
        let contact = bubble.roam(60 * ROAM_TICK, DAY).expect("they come");
        assert_eq!((contact.mob.as_str(), contact.count), ("wolf", 3));
        assert_eq!(contact.home, EAST);

        let mut bubble = meeting("wolf", 3, 12, EAST);
        let camp = Senses {
            camped: true,
            ..DAY
        };
        assert_eq!(bubble.roam(60 * ROAM_TICK, camp), None);
        assert!(gap(&bubble) > 12 * 12);

        // Nor do they come into a town.
        let mut bubble = meeting("wolf", 3, 12, EAST);
        assert_eq!(bubble.roam(60 * ROAM_TICK, UNSEEN), None);
    }

    #[test]
    fn a_territorial_beast_attacks_only_near_its_home() {
        let mut bubble = meeting("lion", 1, 12, ChunkCoord::new(1, 1));
        assert!(bubble.roam(60 * ROAM_TICK, DAY).is_some());

        let mut bubble = meeting("lion", 1, 12, EAST);
        assert_eq!(bubble.roam(60 * ROAM_TICK, DAY), None);
        assert_eq!(bubble.mobs[0].state, MobState::Alert);
        assert_eq!(gap(&bubble), 12 * 12);
    }

    #[test]
    fn a_cliff_stops_an_attacker() {
        let mut bubble = meeting("wolf", 1, 5, EAST);
        // Every cell from column 50 on is a cliff's height above the party.
        for chunk in bubble.chunks.values_mut() {
            let coord = chunk.coord;
            let side = CHUNK_SIZE as usize;
            let height = (0..side * side)
                .map(|i| {
                    let x = coord.x * CHUNK_SIZE + (i % side) as i32;
                    if x >= 50 {
                        9
                    } else {
                        0
                    }
                })
                .collect();
            *chunk = Chunk::from_layers(coord, height, vec![0; side * side]);
        }
        assert_eq!(bubble.roam(60 * ROAM_TICK, DAY), None);
        assert_eq!(bubble.mobs[0].state, MobState::Alert);
    }

    /// A wraith comes down a slope at half a person's pace and stops
    /// [`DESCENT`] cells from where it came; no camp keeps it off.
    #[test]
    fn wraiths_drift_downhill_a_limited_way_and_do_not_mind_a_camp() {
        let mut bubble = meeting("mahni", 1, 40, ChunkCoord::new(2, 1));
        // Falling to the west, a step every two cells.
        for chunk in bubble.chunks.values_mut() {
            let (coord, side) = (chunk.coord, CHUNK_SIZE as usize);
            let height = (0..side * side)
                .map(|i| ((coord.x * CHUNK_SIZE + (i % side) as i32) / 2) as i16)
                .collect();
            *chunk = Chunk::from_layers(coord, height, vec![0; side * side]);
        }
        let start = bubble.mobs[0].cell;
        let height = |bubble: &Bubble| bubble.cell(bubble.mobs[0].cell).unwrap().0;
        let mut last = height(&bubble);
        for _ in 0..4000 {
            bubble.roam(ROAM_TICK, UNSEEN);
            assert!(height(&bubble) <= last, "it climbs");
            last = height(&bubble);
            assert!(away(bubble.mobs[0].cell, middle_of(EAST)) <= DESCENT);
        }
        assert!(bubble.mobs[0].cell.x < start.x - 40);

        let camp = Senses {
            camped: true,
            daylight: false,
            sheltered: false,
        };
        let mut bubble = meeting("mahni", 2, 12, EAST);
        assert_eq!(bubble.roam(12 * ROAM_TICK, camp), None, "it is slow");
        assert_eq!(squared(bubble.mobs[0].cell, bubble.party), 36);
        let contact = bubble.roam(60 * ROAM_TICK, camp).expect("it comes");
        assert_eq!((contact.mob.as_str(), contact.count), ("mahni", 2));
    }
}
