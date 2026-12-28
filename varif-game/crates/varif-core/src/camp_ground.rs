//! Room for a camp: where its fires, tents, wagons and animals stand on the
//! generated ground (Notion, "Companions and the Camp (Design)", plan track
//! T1).
//!
//! A camp has no fixed shape. Each piece finds its own place round the
//! fires, on ground that is dry, clear, level and off the road, so a camp
//! can follow a riverbank or curl round a rock. [`lay_camp`] is a pure
//! function of the ground, the seed and what the company needs: the same
//! three give the same camp. The world keeps the camp it is given
//! ([`crate::Command::PitchCamp`]) and never lays it again.
//!
//! Every number here is a PLACEHOLDER.

use crate::bubble::{journey_cell, party_cell, road_cell, BubbleError, WorldGen};
use crate::calendar::MINUTES_PER_DAY;
use crate::chunk::{cell_walkable, cells_join, Chunk, CLIFF, ROAD, STAIRS, STAMP, WATER};
use crate::ids::PlaceId;
use crate::rng::{derive, DOMAIN_CAMP};
use crate::space::{ChunkCoord, WorldCell};
use crate::sun::{is_daylight, WorldTime};
use crate::units::{Distance, GameMinutes, Terrain};
use crate::world::World;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::fmt;

/// How many people share a fire, and each has a seat by it.
pub const PEOPLE_PER_FIRE: u32 = 8;
/// How many people share a tent.
pub const PEOPLE_PER_TENT: u32 = 2;
/// A company this small sleeps in bedrolls by its fire.
pub const BEDROLLS_FOR: u32 = 2;
/// How far from the party the first fire may be, in cells: about 40 m.
pub const PITCH_REACH: i32 = 20;
/// How far off the party can see that there is room, in cells.
pub const ROOM_SIGHT: i32 = 32;
/// How far back along the road the party remembers the ground.
pub const REMEMBERED_MINUTES: u32 = 60;
/// How often along the road behind it looks.
const LOOK_EVERY_MINUTES: u32 = 5;
/// How far apart fires are, in cells.
const FIRE_GAP: i32 = 7;
/// How far from its fire a bed may lie, in cells.
const BED_REACH: i32 = 3;
/// How far from its fire a tent may stand, in cells.
const TENT_REACH: i32 = 6;
/// How far from every fire the wagons and animals keep, in cells.
const EDGE_GAP: i32 = 5;
/// The most animals tied in one line.
const PICKET: u32 = 8;

/// What a camp must hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CampNeeds {
    pub people: u32,
    /// The tents there are to pitch. Those who find no place in one sleep in
    /// the open.
    pub tents: u32,
    pub wagons: u32,
    /// Horses and oxen, each tied up in its own place.
    pub beasts: u32,
    /// Two of the people won't share a fire ([`QuestKind::Between`]), so
    /// there are two at the least.
    pub apart: bool,
}

/// How many fires `people` sit round.
pub fn fires_for(people: u32) -> u32 {
    people.div_ceil(PEOPLE_PER_FIRE).max(1)
}

/// How many fires `people` light when, with `apart`, two of them won't share
/// one.
pub(crate) fn fires_with(people: u32, apart: bool) -> u32 {
    fires_for(people).max(if apart { people.min(2) } else { 1 })
}

/// How many tents it takes for all of `people` to sleep under one.
pub fn tents_for(people: u32) -> u32 {
    if people <= BEDROLLS_FOR {
        0
    } else {
        people.div_ceil(PEOPLE_PER_TENT)
    }
}

impl CampNeeds {
    pub fn fires(&self) -> u32 {
        fires_with(self.people, self.apart)
    }

    /// The tents that are pitched: no more than they need.
    pub fn tents(&self) -> u32 {
        self.tents.min(tents_for(self.people))
    }

    /// How many sleep in the open.
    pub fn bedrolls(&self) -> u32 {
        self.people.saturating_sub(self.tents() * PEOPLE_PER_TENT)
    }

    /// How many sit at fire `i`: the company shared out as evenly as it goes.
    pub(crate) fn seats(&self, i: u32) -> u32 {
        let fires = self.fires();
        self.people / fires + u32::from(i < self.people % fires)
    }

    /// How many places are kept at fire `i`. Where two people are why there is
    /// a second fire, the first has room for everyone, should they make it up.
    fn places(&self, i: u32) -> u32 {
        if i == 0 && self.fires() > fires_for(self.people) {
            self.people
        } else {
            self.seats(i)
        }
    }

    /// How far from the first fire the camp may spread, in cells.
    fn spread(&self) -> i32 {
        let size = self.people + 4 * self.wagons + self.beasts;
        8 + 2 * size.isqrt() as i32
    }
}

/// A fire, and the cells round it where people sit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CampFire {
    pub at: WorldCell,
    pub seats: Vec<WorldCell>,
}

/// Something two cells long.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pair {
    /// The end nearer the fire: a tent's mouth.
    pub near: WorldCell,
    pub far: WorldCell,
}

/// Where everything in a camp stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CampLayout {
    pub fires: Vec<CampFire>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tents: Vec<Pair>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bedrolls: Vec<WorldCell>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wagons: Vec<Pair>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub beasts: Vec<WorldCell>,
    /// Where the bags are put down, which the camp is packed up into. None
    /// where there was no room, and in a camp from before they were laid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supplies: Option<WorldCell>,
}

impl CampLayout {
    /// Whether the camp has a place for everything in `needs`.
    pub fn holds(&self, needs: &CampNeeds) -> bool {
        let seats: usize = self.fires.iter().map(|fire| fire.seats.len()).sum();
        let beds = self.bedrolls.len() + self.tents.len() * PEOPLE_PER_TENT as usize;
        self.fires.len() >= needs.fires() as usize
            && seats >= needs.people as usize
            && beds >= needs.people as usize
            && self.wagons.len() >= needs.wagons as usize
            && self.beasts.len() >= needs.beasts as usize
    }

    /// The cells something stands on, so nobody can.
    pub fn solid(&self) -> impl Iterator<Item = WorldCell> + '_ {
        let pairs = self.tents.iter().chain(&self.wagons);
        (self.fires.iter().map(|fire| fire.at))
            .chain(pairs.flat_map(|pair| [pair.near, pair.far]))
            .chain(self.beasts.iter().copied())
    }
}

/// Where the nearest room is, when there is none here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomAt {
    /// In sight: `metres` off, `way` in the words of a compass.
    InSight { metres: u32, way: &'static str },
    /// Back along the road the party came by.
    Back { minutes: u32 },
}

/// There is no room for the whole camp here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoRoom {
    /// How many people there is room for, and of how many.
    pub fits: u32,
    pub of: u32,
    /// Everyone would fit, were it not for the wagons and animals.
    pub but_for_wagons: bool,
    pub nearest: Option<RoomAt>,
}

impl fmt::Display for NoRoom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.but_for_wagons {
            write!(
                f,
                "There is room here for all of you, but not for the wagons and animals."
            )?;
        } else if self.fits == 0 {
            write!(f, "There is no room for a camp here.")?;
        } else {
            write!(
                f,
                "There is room here for {} of your {}.",
                self.fits, self.of
            )?;
        }
        match self.nearest {
            Some(RoomAt::InSight { metres, way }) => {
                write!(f, " The ground opens out about {metres} m to the {way}.")
            }
            Some(RoomAt::Back { minutes }) => write!(
                f,
                " The ground opens out about {minutes} minutes back down the road."
            ),
            None => Ok(()),
        }
    }
}

/// Why no camp was laid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CampTrouble {
    /// There is no ground here to read: a road with no shape yet, or a place
    /// on none.
    NoGround(BubbleError),
    NoRoom(NoRoom),
}

impl World {
    /// What the party's camp must hold: everyone in the party and their
    /// captives, their tents, the wagons they drive, and their living animals.
    pub fn camp_needs(&self) -> CampNeeds {
        CampNeeds {
            people: self.mouths(),
            tents: self.tents_carried(),
            wagons: self.wagons_driven(),
            beasts: (self.animals.iter())
                .filter(|animal| !animal.condition.dead)
                .filter(|animal| self.person(animal.owner).is_some_and(|p| p.in_party))
                .count() as u32,
            apart: self.apart_at_the_fire(&self.party_members()),
        }
    }
}

/// The camp the party can pitch where it stands, or why it can't. `stands`
/// is the party's cell when it is dropped in, and otherwise it is worked
/// out. The world is not changed.
pub fn plan_camp(
    world: &World,
    gen: &WorldGen,
    stands: Option<WorldCell>,
) -> Result<CampLayout, CampTrouble> {
    plan_camp_toward(world, gen, stands, None)
}

/// [`plan_camp`], with the first fire as near as it can be to `toward`, still
/// within the party's [`PITCH_REACH`], in place of nearest the party.
pub fn plan_camp_toward(
    world: &World,
    gen: &WorldGen,
    stands: Option<WorldCell>,
    toward: Option<WorldCell>,
) -> Result<CampLayout, CampTrouble> {
    let party = match stands {
        Some(cell) => cell,
        None => party_cell(world, gen).map_err(CampTrouble::NoGround)?.0,
    };
    let needs = world.camp_needs();
    let mut ground = reader(gen);
    let toward = toward.unwrap_or(party);
    let mut no_room = match lay_toward(&mut ground, party, toward, needs, gen.seed) {
        Ok(layout) => return Ok(layout),
        Err(no_room) => no_room,
    };
    if no_room.nearest.is_none() {
        no_room.nearest = room_behind(world, gen, needs, &mut ground);
    }
    Err(CampTrouble::NoRoom(no_room))
}

/// When to stop on an order to walk toward `to` for `time` that would go on
/// past nightfall: the last light with room for the camp by the
/// road, if there is one within the hour before. `None` when the order ends in
/// daylight, begins in the dark, or finds no such ground, and it goes on.
pub fn good_ground_before_dark(
    world: &World,
    gen: &WorldGen,
    to: PlaceId,
    time: GameMinutes,
) -> Option<GameMinutes> {
    let latitude = world.party_latitude();
    let now = world.world_time();
    let light = |minute: u32| is_daylight(WorldTime { minute, ..now }, latitude);
    if !light(now.minute) {
        return None;
    }
    let dark = (now.minute..MINUTES_PER_DAY).find(|&minute| !light(minute))? - now.minute;
    if time.minutes() <= dark {
        return None;
    }
    let (from, to, walked, length) = match world.journey {
        Some(j) if j.to == to => (j.from, j.to, j.walked, j.length),
        Some(j) => (j.to, j.from, j.left(), j.length),
        None => {
            let road = world.road_between(world.party_at, to)?;
            (world.party_at, to, Distance::ZERO, road.length)
        }
    };
    let needs = world.camp_needs();
    let mut ground = reader(gen);
    // The nearest to dark first, and never where the party stands already.
    (0..=REMEMBERED_MINUTES / LOOK_EVERY_MINUTES)
        .filter_map(|i| dark.checked_sub(1 + i * LOOK_EVERY_MINUTES))
        .filter(|&minutes| minutes > 0)
        .map(GameMinutes::new)
        .find(|&minutes| {
            let on = world.travel_mode.distance_in(Terrain::Road, minutes);
            let at = walked + on;
            at < length
                && road_cell(world, gen, from, to, at, length)
                    .is_ok_and(|(cell, _)| has_room(&mut ground, cell, needs, gen.seed))
        })
}

/// Reads the ground of `gen`, a chunk at a time.
fn reader(gen: &WorldGen) -> impl FnMut(WorldCell) -> Option<(i16, u8)> + '_ {
    let mut chunks: BTreeMap<ChunkCoord, Chunk> = BTreeMap::new();
    move |cell: WorldCell| {
        let coord = cell.chunk();
        let chunk = chunks.entry(coord).or_insert_with(|| gen.chunk(coord));
        let (x, y) = cell.in_chunk();
        Some((chunk.height(x, y), chunk.flags(x, y)))
    }
}

/// Whether a party at `cell` could pitch a camp for `needs`.
fn has_room(
    ground: &mut impl FnMut(WorldCell) -> Option<(i16, u8)>,
    cell: WorldCell,
    needs: CampNeeds,
    seed: u64,
) -> bool {
    let window = Window::read(ground, cell, PITCH_REACH + needs.spread());
    window
        .pitch(cell, cell, needs, seed, 0..=PITCH_REACH)
        .is_some()
}

/// The last ground with room the party passed on this road.
fn room_behind(
    world: &World,
    gen: &WorldGen,
    needs: CampNeeds,
    ground: &mut impl FnMut(WorldCell) -> Option<(i16, u8)>,
) -> Option<RoomAt> {
    let journey = world.journey?;
    let most = REMEMBERED_MINUTES.min(journey.walked.walk_minutes());
    (1..=most / LOOK_EVERY_MINUTES)
        .map(|i| i * LOOK_EVERY_MINUTES)
        .find(|&minutes| {
            let walked = journey.walked - Distance::from_walk_minutes(minutes);
            journey_cell(world, gen, walked)
                .is_some_and(|cell| has_room(ground, cell, needs, gen.seed))
        })
        .map(|minutes| RoomAt::Back { minutes })
}

/// Lays a camp for `needs` near `party` on `ground`, which gives a cell's
/// height and flags, or `None` where nothing is known. With no room within
/// [`PITCH_REACH`], says how many would fit and whether there is room in
/// sight.
pub fn lay_camp(
    ground: &mut impl FnMut(WorldCell) -> Option<(i16, u8)>,
    party: WorldCell,
    needs: CampNeeds,
    seed: u64,
) -> Result<CampLayout, NoRoom> {
    lay_toward(ground, party, party, needs, seed)
}

fn lay_toward(
    ground: &mut impl FnMut(WorldCell) -> Option<(i16, u8)>,
    party: WorldCell,
    toward: WorldCell,
    needs: CampNeeds,
    seed: u64,
) -> Result<CampLayout, NoRoom> {
    let near = Window::read(ground, party, PITCH_REACH + needs.spread());
    let pitch = |needs| near.pitch(party, toward, needs, seed, 0..=PITCH_REACH);
    if let Some(layout) = pitch(needs) {
        return Ok(layout);
    }
    let bare = CampNeeds {
        wagons: 0,
        beasts: 0,
        ..needs
    };
    let has_wagons = bare != needs;
    let but_for_wagons = has_wagons && pitch(bare).is_some();
    // The most that fit without the wagons, taking it that where some fit,
    // fewer do.
    let fits = if but_for_wagons {
        needs.people
    } else {
        let (mut some, mut too_many) = (0, needs.people);
        while too_many - some > 1 {
            let people = (some + too_many) / 2;
            if pitch(CampNeeds { people, ..bare }).is_some() {
                some = people;
            } else {
                too_many = people;
            }
        }
        some
    };
    let far = Window::read(ground, party, ROOM_SIGHT + needs.spread());
    let nearest = far
        .pitch(party, party, needs, seed, PITCH_REACH + 1..=ROOM_SIGHT)
        .map(|layout| {
            let fire = layout.fires[0].at;
            let (dx, dy) = (fire.x - party.x, fire.y - party.y);
            RoomAt::InSight {
                // Two metres a cell, to the nearest ten.
                metres: ((4 * (dx * dx + dy * dy)).isqrt() as u32 + 5) / 10 * 10,
                way: compass(dx, dy),
            }
        });
    Err(NoRoom {
        fits,
        of: needs.people,
        but_for_wagons,
        nearest,
    })
}

/// The way `(dx, dy)` points, with north up the map.
fn compass(dx: i32, dy: i32) -> &'static str {
    let (across, down) = (dx.abs(), dy.abs());
    let slanted = across <= 2 * down && down <= 2 * across;
    match (dx > 0, dy > 0) {
        (true, false) if slanted => "north-east",
        (true, true) if slanted => "south-east",
        (false, true) if slanted => "south-west",
        (false, false) if slanted => "north-west",
        (east, _) if across > down => {
            if east {
                "east"
            } else {
                "west"
            }
        }
        (_, true) => "south",
        (_, false) => "north",
    }
}

const NEXT_DOOR: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

fn round() -> impl Iterator<Item = (i32, i32)> {
    (-1..=1)
        .flat_map(|y| (-1..=1).map(move |x| (x, y)))
        .filter(|&step| step != (0, 0))
}

/// The larger of the two distances between cells along the axes.
fn apart(a: WorldCell, b: WorldCell) -> i32 {
    (a.x - b.x).abs().max((a.y - b.y).abs())
}

fn square_apart(a: WorldCell, b: WorldCell) -> i32 {
    (a.x - b.x).pow(2) + (a.y - b.y).pow(2)
}

/// The ground in a square, read once.
struct Window {
    corner: WorldCell,
    side: i32,
    cells: Vec<Option<(i16, u8)>>,
}

impl Window {
    fn read(
        ground: &mut impl FnMut(WorldCell) -> Option<(i16, u8)>,
        middle: WorldCell,
        reach: i32,
    ) -> Window {
        let corner = middle.offset(-reach, -reach);
        let side = 2 * reach + 1;
        let cells = (0..side)
            .flat_map(|y| (0..side).map(move |x| (x, y)))
            .map(|(x, y)| ground(corner.offset(x, y)))
            .collect();
        Window {
            corner,
            side,
            cells,
        }
    }

    fn index(&self, cell: WorldCell) -> Option<usize> {
        let (x, y) = (cell.x - self.corner.x, cell.y - self.corner.y);
        let inside = (0..self.side).contains(&x) && (0..self.side).contains(&y);
        inside.then_some((y * self.side + x) as usize)
    }

    fn cell(&self, index: usize) -> WorldCell {
        let i = index as i32;
        self.corner.offset(i % self.side, i / self.side)
    }

    fn at(&self, cell: WorldCell) -> Option<(i16, u8)> {
        self.cells[self.index(cell)?]
    }

    /// Whether something can be pitched on the cell.
    fn firm(&self, cell: WorldCell) -> bool {
        self.at(cell).is_some_and(|(_, flags)| {
            cell_walkable(flags) && flags & (ROAD | WATER | CLIFF | STAIRS | STAMP) == 0
        })
    }

    /// Whether two cells are within a step of each other.
    fn level(&self, a: WorldCell, b: WorldCell) -> bool {
        matches!((self.at(a), self.at(b)), (Some(a), Some(b)) if a.0.abs_diff(b.0) <= 1)
    }

    /// Which cells within `reach` of `from` can be walked to, going round
    /// what is `solid`.
    fn walk(&self, from: WorldCell, reach: i32, solid: &[bool]) -> Vec<bool> {
        let mut seen = vec![false; self.cells.len()];
        let Some(start) = self.index(from) else {
            return seen;
        };
        seen[start] = true;
        let mut queue = VecDeque::from([from]);
        while let Some(cell) = queue.pop_front() {
            let Some(here) = self.at(cell) else { continue };
            for (dx, dy) in NEXT_DOOR {
                let next = cell.offset(dx, dy);
                let Some(i) = self.index(next) else { continue };
                if seen[i] || solid[i] || apart(next, from) > reach {
                    continue;
                }
                if self.cells[i].is_some_and(|there| cells_join(here, there)) {
                    seen[i] = true;
                    queue.push_back(next);
                }
            }
        }
        seen
    }

    /// The camp whose first fire is nearest `toward`, no nearer to `party`
    /// and no farther from it than `reach`.
    fn pitch(
        &self,
        party: WorldCell,
        toward: WorldCell,
        needs: CampNeeds,
        seed: u64,
        reach: std::ops::RangeInclusive<i32>,
    ) -> Option<CampLayout> {
        let nothing = vec![false; self.cells.len()];
        let walked = self.walk(party, *reach.end(), &nothing);
        let mut fires: Vec<WorldCell> = (0..self.cells.len())
            .filter(|&i| walked[i])
            .map(|i| self.cell(i))
            .filter(|&cell| {
                let off = apart(cell, party);
                // Every cell close by, and one in nine beyond.
                let close = off <= 5 || apart(cell, toward) <= 5;
                off > 0
                    && reach.contains(&off)
                    && (close || cell.x.rem_euclid(3) == 0 && cell.y.rem_euclid(3) == 0)
                    && self.firm(cell)
            })
            .collect();
        fires.sort_by_key(|&cell| (square_apart(cell, toward), cell));
        fires
            .into_iter()
            .find_map(|fire| Pitch::new(self, party, fire, needs, seed).lay())
    }
}

/// A camp being laid round its first fire.
struct Pitch<'a> {
    window: &'a Window,
    first: WorldCell,
    needs: CampNeeds,
    seed: u64,
    /// Where something stands.
    solid: Vec<bool>,
    /// Where nothing may: seats, beds, and the party's own cell.
    kept: Vec<bool>,
    layout: CampLayout,
}

impl<'a> Pitch<'a> {
    fn new(
        window: &'a Window,
        party: WorldCell,
        first: WorldCell,
        needs: CampNeeds,
        seed: u64,
    ) -> Pitch<'a> {
        let nothing = vec![false; window.cells.len()];
        let mut pitch = Pitch {
            window,
            first,
            needs,
            seed,
            solid: nothing.clone(),
            kept: nothing,
            layout: CampLayout::default(),
        };
        pitch.keep(party);
        pitch
    }

    fn lay(mut self) -> Option<CampLayout> {
        if !self.light(self.first, self.needs.places(0)) {
            return None;
        }
        let nothing = vec![false; self.window.cells.len()];
        let region = self.window.walk(self.first, self.needs.spread(), &nothing);
        let mut region: Vec<WorldCell> = (0..region.len())
            .filter(|&i| region[i])
            .map(|i| self.window.cell(i))
            .filter(|&cell| self.window.firm(cell))
            .collect();
        region.sort_by_key(|&cell| self.liking(cell, self.first));

        for i in 1..self.needs.fires() {
            let seats = self.needs.seats(i);
            let far_enough = |pitch: &Pitch, cell| pitch.off_every_fire(cell, FIRE_GAP);
            region
                .iter()
                .find(|&&cell| far_enough(&self, cell) && self.light(cell, seats))?;
        }
        self.unroll_beds()?;
        for i in 0..self.needs.tents() {
            let fire = self.layout.fires[i as usize % self.layout.fires.len()].at;
            let tent = self.best_near(fire)?;
            self.layout.tents.push(tent);
            self.stand(&[tent.near, tent.far]);
        }
        for _ in 0..self.needs.wagons {
            let wagon = region
                .iter()
                .filter(|&&cell| self.off_every_fire(cell, EDGE_GAP))
                .find_map(|&cell| self.pair_at(cell, self.first))?;
            self.layout.wagons.push(wagon);
            self.stand(&[wagon.near, wagon.far]);
        }
        let mut left = self.needs.beasts;
        while left > 0 {
            // The longest line there is room for.
            let line = (1..=left.min(PICKET)).rev().find_map(|long| {
                region
                    .iter()
                    .filter(|&&cell| self.off_every_fire(cell, EDGE_GAP))
                    .find_map(|&cell| self.line_at(cell, long))
            })?;
            self.stand(&line);
            left -= line.len() as u32;
            self.layout.beasts.extend(line);
        }
        if !self.all_in_reach() {
            return None;
        }
        self.layout.supplies = self.room_for_bags();
        Some(self.layout)
    }

    /// The nearest cell to the first fire, a step behind its seats so that
    /// whoever goes to the bags is clear of whoever sits there, that is left to
    /// put them on. They take no more room than a bed and can be stepped
    /// over, so a camp is never refused for them.
    fn room_for_bags(&self) -> Option<WorldCell> {
        let walked = (self.window).walk(self.first, self.needs.spread() + 2, &self.solid);
        (0..walked.len())
            .filter(|&i| walked[i] && !self.kept[i] && !self.solid[i])
            .map(|i| self.window.cell(i))
            .filter(|&cell| self.window.firm(cell) && self.off_every_fire(cell, 3))
            .min_by_key(|&cell| (apart(cell, self.first), self.liking(cell, self.first)))
    }

    /// Lower for cells nearer `to`, with a little chance in it so that a
    /// camp is not laid out by ruler.
    fn liking(&self, cell: WorldCell, to: WorldCell) -> (u64, WorldCell) {
        let place = [cell.x as u32 as u64, cell.y as u32 as u64];
        let whim = derive(self.seed, DOMAIN_CAMP, &place) % 16;
        (4 * square_apart(cell, to) as u64 + whim, cell)
    }

    fn off_every_fire(&self, cell: WorldCell, gap: i32) -> bool {
        self.layout
            .fires
            .iter()
            .all(|fire| apart(fire.at, cell) >= gap)
    }

    fn keep(&mut self, cell: WorldCell) {
        if let Some(i) = self.window.index(cell) {
            self.kept[i] = true;
        }
    }

    fn stand(&mut self, cells: &[WorldCell]) {
        for &cell in cells {
            if let Some(i) = self.window.index(cell) {
                self.solid[i] = true;
            }
        }
    }

    fn is_solid(&self, cell: WorldCell) -> bool {
        self.window.index(cell).is_some_and(|i| self.solid[i])
    }

    /// Whether something can stand on the cell with a way past it.
    fn free(&self, cell: WorldCell) -> bool {
        self.window.firm(cell)
            && self.window.index(cell).is_some_and(|i| !self.kept[i])
            && !self.is_solid(cell)
            && round().all(|(dx, dy)| !self.is_solid(cell.offset(dx, dy)))
    }

    /// Lights a fire on the cell if `seats` people can sit round it.
    fn light(&mut self, at: WorldCell, seats: u32) -> bool {
        if !self.free(at) {
            return false;
        }
        let round: Vec<WorldCell> = round()
            .map(|(dx, dy)| at.offset(dx, dy))
            .filter(|&cell| {
                self.window.firm(cell) && self.window.level(at, cell) && !self.is_solid(cell)
            })
            .collect();
        if round.len() < seats as usize {
            return false;
        }
        for &cell in &round {
            self.keep(cell);
        }
        self.stand(&[at]);
        self.layout.fires.push(CampFire { at, seats: round });
        true
    }

    /// A bed for each who has no tent, just behind the seats of the fires.
    fn unroll_beds(&mut self) -> Option<()> {
        for i in 0..self.needs.bedrolls() {
            let fire = self.layout.fires[i as usize % self.layout.fires.len()].at;
            let bed = (-BED_REACH..=BED_REACH)
                .flat_map(|y| (-BED_REACH..=BED_REACH).map(move |x| (x, y)))
                .map(|(x, y)| fire.offset(x, y))
                .filter(|&cell| apart(cell, fire) >= 2)
                .filter(|&cell| self.free(cell) && self.window.level(cell, fire))
                .min_by_key(|&cell| (apart(cell, fire), self.liking(cell, fire)))?;
            self.keep(bed);
            self.layout.bedrolls.push(bed);
        }
        Some(())
    }

    /// The best place for a tent by `fire`.
    fn best_near(&self, fire: WorldCell) -> Option<Pair> {
        (-TENT_REACH..=TENT_REACH)
            .flat_map(|y| (-TENT_REACH..=TENT_REACH).map(move |x| (x, y)))
            .map(|(x, y)| fire.offset(x, y))
            .filter_map(|cell| self.pair_at(cell, fire))
            .min_by_key(|pair| self.liking(pair.near, fire))
    }

    /// Something two cells long with its near end on `near`, pointing away
    /// from `from` as straight as it can.
    fn pair_at(&self, near: WorldCell, from: WorldCell) -> Option<Pair> {
        if !self.free(near) {
            return None;
        }
        NEXT_DOOR
            .into_iter()
            .map(|(dx, dy)| near.offset(dx, dy))
            .filter(|&far| self.free(far) && self.window.level(near, far))
            .filter(|&far| square_apart(far, from) > square_apart(near, from))
            .max_by_key(|&far| (square_apart(far, from), far))
            .map(|far| Pair { near, far })
    }

    /// `long` cells in a row from `cell`, for animals side by side.
    fn line_at(&self, cell: WorldCell, long: u32) -> Option<Vec<WorldCell>> {
        [(1, 0), (0, 1)].into_iter().find_map(|(dx, dy)| {
            let line: Vec<WorldCell> = (0..long as i32)
                .map(|i| cell.offset(i * dx, i * dy))
                .collect();
            let fits = line.iter().all(|&cell| self.free(cell))
                && line.windows(2).all(|two| self.window.level(two[0], two[1]));
            fits.then_some(line)
        })
    }

    /// Whether every piece can be walked to from the first fire.
    fn all_in_reach(&self) -> bool {
        // The fire itself is only where the walk begins.
        let reach = self.needs.spread() + 2;
        let walked = self.window.walk(self.first, reach, &self.solid);
        let on = |cell: WorldCell| self.window.index(cell).is_some_and(|i| walked[i]);
        let beside = |cell: WorldCell| {
            NEXT_DOOR
                .into_iter()
                .any(|(dx, dy)| on(cell.offset(dx, dy)))
        };
        let layout = &self.layout;
        let fires = layout.fires.iter().enumerate().all(|(i, fire)| {
            let seats = fire.seats.iter().filter(|&&seat| on(seat)).count();
            seats >= self.needs.seats(i as u32) as usize
        });
        fires
            && layout.bedrolls.iter().all(|&bed| on(bed))
            && layout.tents.iter().all(|tent| beside(tent.near))
            && (layout.wagons.iter()).all(|wagon| beside(wagon.near) || beside(wagon.far))
            && layout.beasts.iter().all(|&beast| beside(beast))
    }
}
