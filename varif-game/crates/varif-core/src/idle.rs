//! Idling: what people do while they stay where their schedule has them
//! (Casimir, 23 Dec 2026). Nobody stands on one spot for hours, unless they
//! keep a stall.
//!
//! - **The pool.** `data/idles.ron` lists every [`Idle`]. Each says who may
//!   do it and where ([`IdleWhen`]): anyone anywhere, or only in some places,
//!   at some kinds of site, for members of some factions, or for people of
//!   some heritage. The idles open to a person are worked out afresh each
//!   time from where they are and who they are ([`IdlePool::open_to`]).
//! - **Bouts.** Every [`BOUT_SECONDS`] a person draws one idle by weight and
//!   a cell near their post to do it at, waits a moment and saunters over at
//!   [`SAUNTER_CELLS_PER_MINUTE`]. Their post is the cell of the site their
//!   schedule names, and an idle's radius is counted in steps from it, so
//!   nobody goes round a wall or down a cliff.
//! - **No state to move.** Where an idler stands follows from the game's
//!   seed, the person and [`World::idle_clock`] alone, so the same time in
//!   one piece or in many puts everyone on the same cells. A
//!   [`Stood`] mark is kept only where someone must set out from a certain
//!   cell: after walking over from another site, and after a talk.
//! - **The idle clock** runs with the world's clock. While the turn-based
//!   clock waits for orders, a front end that draws people runs it on its
//!   own with [`World::let_idle`]: the hour does not move, and people do.
//!   Steps the party walks on the ground ([`crate::Bubble::step`]) leave it
//!   alone, or everyone would hurry whenever the party did.
//!
//! Only towns with a grid have cells to idle on.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::character::Heritage;
use crate::faction::FactionId;
use crate::ids::{PersonId, PlaceId, SiteId};
use crate::region::RegionId;
use crate::rng::derive;
use crate::town::{CellPos, TownGrid, TownWalk, SUBCELLS_PER_CELL};
use crate::trade::{trade_book, STALLS_OPEN, STALLS_SHUT};
use crate::world::{Person, SiteKind, TimeMode, World};

/// The file the idles are in, in the data folder.
pub const IDLES_FILE: &str = "idles.ron";

/// How long someone keeps to one idle, in seconds. PLACEHOLDER.
pub const BOUT_SECONDS: u64 = 45;

/// How fast people saunter: half the pace of a walk
/// ([`crate::WALK_CELLS_PER_MINUTE`]). PLACEHOLDER.
pub const SAUNTER_CELLS_PER_MINUTE: u32 = 20;

/// The farthest an idle may take anyone from their post, in steps. Even
/// from one side of it to the other they arrive within a bout.
pub const MAX_IDLE_RADIUS: u32 = 7;

const SECONDS_PER_STEP: u64 = 60 / SAUNTER_CELLS_PER_MINUTE as u64;
const _: () = assert!(2 * MAX_IDLE_RADIUS as u64 * SECONDS_PER_STEP <= BOUT_SECONDS);

/// The domain of every draw about idling.
pub const DOMAIN_IDLE: u64 = 0x4944_4C45_0000_0001;

/// Draw fields under [`DOMAIN_IDLE`]. Never renumber.
const IDLE_PHASE: u64 = 1;
const IDLE_PICK: u64 = 2;
const IDLE_CELL: u64 = 3;
const IDLE_PAUSE: u64 = 4;

/// Who may do an idle, and where. Every list that is not empty must match,
/// and one of its entries is enough. All empty: anyone, anywhere.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct IdleWhen {
    /// Towns, by key.
    pub places: Vec<String>,
    pub regions: Vec<RegionId>,
    /// Kinds of site.
    pub sites: Vec<SiteKind>,
    /// Factions, with everyone in a faction below them.
    pub factions: Vec<FactionId>,
    pub heritages: Vec<Heritage>,
}

/// One thing people do while they stay in one place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Idle {
    /// A short lowercase name, by which a view finds its animation.
    pub key: String,
    pub name: String,
    /// How often it is drawn against the others open to the same person.
    pub weight: u32,
    /// How far from their post they may do it, in steps. At 0 they stand
    /// at the post itself.
    pub radius: u32,
    #[serde(default)]
    pub when: IdleWhen,
}

/// The whole of `data/idles.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdlePool {
    pub idles: Vec<Idle>,
}

/// The game's idles.
pub fn idle_pool() -> &'static IdlePool {
    static POOL: OnceLock<IdlePool> = OnceLock::new();
    POOL.get_or_init(|| {
        IdlePool::parse(include_str!("../../../data/idles.ron"))
            .expect("data/idles.ron is checked by the tests")
    })
}

impl IdleWhen {
    /// Whether `person` may do it while at `site` of `place`.
    pub fn holds(&self, world: &World, person: &Person, place: PlaceId, site: SiteId) -> bool {
        let Some(at) = world.place(place) else {
            return false;
        };
        let sheet = person.sheet.as_ref();
        let any = |none_named: bool, found: bool| none_named || found;
        any(self.places.is_empty(), self.places.contains(&at.key))
            && any(
                self.regions.is_empty(),
                at.region
                    .as_ref()
                    .is_some_and(|region| self.regions.contains(region)),
            )
            && any(
                self.sites.is_empty(),
                at.site(site)
                    .is_some_and(|site| self.sites.contains(&site.kind)),
            )
            && any(
                self.heritages.is_empty(),
                sheet.is_some_and(|sheet| self.heritages.contains(&sheet.heritage)),
            )
            && any(
                self.factions.is_empty(),
                sheet.is_some_and(|sheet| {
                    std::iter::once(&sheet.primary)
                        .chain(&sheet.secondary)
                        .any(|own| self.names_faction_over(world, own))
                }),
            )
    }

    /// Whether `own` or a faction above it is named.
    fn names_faction_over(&self, world: &World, own: &FactionId) -> bool {
        let mut seen = BTreeSet::new();
        let mut next = Some(own);
        while let Some(id) = next.filter(|id| seen.insert(*id)) {
            if self.factions.contains(id) {
                return true;
            }
            next = world.faction(id).and_then(|f| f.parent.as_ref());
        }
        false
    }
}

impl IdlePool {
    pub fn parse(text: &str) -> Result<IdlePool, String> {
        ron::from_str(text).map_err(|e| e.to_string())
    }

    /// The idles open to `person` while at `site` of `place`, in the order
    /// of the pool.
    pub fn open_to<'a>(
        &'a self,
        world: &World,
        person: &Person,
        place: PlaceId,
        site: SiteId,
    ) -> Vec<&'a Idle> {
        self.idles
            .iter()
            .filter(|idle| idle.when.holds(world, person, place, site))
            .collect()
    }

    /// The idle a draw of `value` picks from those open to `person`, by
    /// weight. `None` when none is.
    pub fn pick<'a>(
        &'a self,
        world: &World,
        person: &Person,
        (place, site): (PlaceId, SiteId),
        value: u64,
    ) -> Option<&'a Idle> {
        let open = self.open_to(world, person, place, site);
        let total: u64 = open.iter().map(|idle| u64::from(idle.weight)).sum();
        let mut left = value.checked_rem(total)?;
        open.into_iter().find(|idle| {
            let weight = u64::from(idle.weight);
            let picked = left < weight;
            left = left.saturating_sub(weight);
            picked
        })
    }

    /// What is wrong with the data, for the tests: keys that repeat or name
    /// nothing in `world`, idles nobody would ever pick or that go too far,
    /// and no idle open to everyone.
    pub fn problems(&self, world: &World) -> Vec<String> {
        let mut problems = Vec::new();
        let mut keys = BTreeSet::new();
        for idle in &self.idles {
            let key = &idle.key;
            let mut wrong = |what: String| problems.push(format!("the idle \"{key}\" {what}"));
            if !keys.insert(key) {
                wrong("is listed twice".to_string());
            }
            if idle.name.trim().is_empty() {
                wrong("has no name".to_string());
            }
            if idle.weight == 0 {
                wrong("has no weight, so nobody does it".to_string());
            }
            if idle.radius > MAX_IDLE_RADIUS {
                wrong(format!("goes farther than {MAX_IDLE_RADIUS} steps"));
            }
            for place in &idle.when.places {
                if world.find_place(place).is_none() {
                    wrong(format!("names the place \"{place}\", which is not there"));
                }
            }
            for region in &idle.when.regions {
                if world.region(region).is_none() {
                    let region = region.key();
                    wrong(format!("names the region \"{region}\", which is not there"));
                }
            }
            for faction in &idle.when.factions {
                if world.faction(faction).is_none() {
                    let faction = faction.key();
                    wrong(format!(
                        "names the faction \"{faction}\", which is not there"
                    ));
                }
            }
        }
        if !self
            .idles
            .iter()
            .any(|idle| idle.when == IdleWhen::default())
        {
            problems.push("no idle is open to everyone everywhere".to_string());
        }
        problems
    }
}

/// Where someone last stood still for a reason of their own, which they
/// next set out from ([`World::npc_stood`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stood {
    /// The post they were idling round. The mark means nothing at another.
    pub place: PlaceId,
    pub site: SiteId,
    pub cell: (u32, u32),
    /// The last bout they stand there for.
    pub bout: u64,
}

/// The most steps from one side of the widest idle to the other.
const REACH: u32 = 2 * MAX_IDLE_RADIUS;

/// Cells within `steps` steps of a cell, looked through from it outward.
struct Ground {
    /// The cells, nearest first, with their steps away and the place in this
    /// list of the cell each was reached from.
    cells: Vec<((u32, u32), u32, usize)>,
}

impl Ground {
    /// Every cell within `steps` steps of `from`, or as far as `until`.
    fn round(grid: &TownGrid, from: (u32, u32), steps: u32, until: Option<(u32, u32)>) -> Ground {
        const ACROSS: usize = 2 * REACH as usize + 1;
        let mut seen = [false; ACROSS * ACROSS];
        // Where a cell at most REACH steps away is in `seen`.
        let index = |(x, y): (u32, u32)| {
            let (across, down) = (x + REACH - from.0, y + REACH - from.1);
            down as usize * ACROSS + across as usize
        };
        seen[index(from)] = true;
        let mut ground = Ground {
            cells: vec![(from, 0, 0)],
        };
        let mut next = 0;
        while let Some(&(cell, gone, _)) = ground.cells.get(next) {
            if gone == steps.min(REACH) || Some(cell) == until {
                break;
            }
            for to in grid.neighbours(cell) {
                if !seen[index(to)] && grid.connects(cell, to) {
                    seen[index(to)] = true;
                    ground.cells.push((to, gone + 1, next));
                }
            }
            next += 1;
        }
        ground
    }

    /// The shortest way to `to`, both ends included, or only `to` when it is
    /// too far for anyone idling to have come from.
    fn way_to(&self, to: (u32, u32)) -> Vec<(u32, u32)> {
        let mut path = vec![to];
        let found = self.cells.iter().position(|&(cell, ..)| cell == to);
        let mut at = found.unwrap_or(0);
        while at != 0 {
            at = self.cells[at].2;
            path.push(self.cells[at].0);
        }
        path.reverse();
        path
    }
}

impl World {
    /// A draw about how `id` idles.
    fn idle_draw(&self, id: PersonId, field: u64, bout: u64) -> u64 {
        let fields = [field, u64::from(id.0), bout];
        derive(self.game_seed(), DOMAIN_IDLE, &fields)
    }

    /// The bout `id` is in when the idle clock reads `clock`, and the
    /// seconds into it. Everyone's bouts turn at a moment of their own.
    fn idle_bout(&self, id: PersonId, clock: u64) -> (u64, u64) {
        let at = clock + self.idle_draw(id, IDLE_PHASE, 0) % BOUT_SECONDS;
        (at / BOUT_SECONDS, at % BOUT_SECONDS)
    }

    /// Whether `person` keeps a stall at `site` of `place` that is open at
    /// `hour` today, and so stays at it.
    pub(crate) fn keeps_stall(
        &self,
        person: &Person,
        place: PlaceId,
        site: SiteId,
        hour: u32,
    ) -> bool {
        let book = trade_book();
        let stall = book
            .merchant(&person.key)
            .and_then(|merchant| merchant.stall.as_ref());
        let (Some(stall), Some(at)) = (stall, self.place(place)) else {
            return false;
        };
        let rest = at.region.as_ref().and_then(|r| book.rest_day(r.key()));
        at.site(site).is_some_and(|site| site.key == *stall)
            && (STALLS_OPEN..STALLS_SHUT).contains(&hour)
            && rest != Some(self.date.weekday_name())
    }

    /// What `id` does in `bout` at `site` of `place`: the idle, or `None`
    /// when they keep to their post, and the cell they do it on.
    fn idle_in(
        &self,
        id: PersonId,
        (place, site): (PlaceId, SiteId),
        hour: u32,
        bout: u64,
    ) -> Option<(Option<&'static Idle>, (u32, u32))> {
        let person = self.person(id)?;
        let at = self.place(place)?;
        let grid = at.grid.as_ref()?;
        let post = at.site_cell(site)?;
        let idle = if self.keeps_stall(person, place, site, hour) {
            None
        } else {
            let value = self.idle_draw(id, IDLE_PICK, bout);
            idle_pool().pick(self, person, (place, site), value)
        };
        let stood = self
            .npc_stood
            .get(&id)
            .filter(|stood| (stood.place, stood.site) == (place, site) && bout <= stood.bout);
        let cell = match (stood, idle) {
            (Some(stood), _) => stood.cell,
            (None, None) => post,
            (None, Some(idle)) => {
                let radius = idle.radius.min(MAX_IDLE_RADIUS);
                let cells = Ground::round(grid, post, radius, None).cells;
                let value = self.idle_draw(id, IDLE_CELL, bout);
                cells[(value % cells.len() as u64) as usize].0
            }
        };
        Some((idle, cell))
    }

    /// The saunter `id` is on, or has finished, while idling at `site` of
    /// `place` at `hour`. `None` in a place with no grid.
    pub(crate) fn idle_walk_at(
        &self,
        id: PersonId,
        at: (PlaceId, SiteId),
        hour: u32,
    ) -> Option<TownWalk> {
        let (bout, seconds) = self.idle_bout(id, self.idle_clock);
        let (_, to) = self.idle_in(id, at, hour, bout)?;
        let from = match bout.checked_sub(1) {
            Some(last) => self.idle_in(id, at, hour, last)?.1,
            None => to,
        };
        let grid = self.place(at.0)?.grid.as_ref()?;
        let mut walk = TownWalk {
            path: Ground::round(grid, from, REACH, Some(to)).way_to(to),
            walked: 0,
            from: None,
            to: None,
            carry: 0,
        };
        // They set off some time in the bout, and arrive before it is over.
        let spare = BOUT_SECONDS.saturating_sub(u64::from(walk.steps()) * SECONDS_PER_STEP);
        let pause = self.idle_draw(id, IDLE_PAUSE, bout) % (spare + 1);
        let gone = seconds.saturating_sub(pause) * SUBCELLS_PER_CELL as u64 / SECONDS_PER_STEP;
        walk.walked = (gone as u32).min(walk.length());
        Some(walk)
    }

    /// The site `id` is idling at: they are alive, on their own feet, and
    /// neither with the party nor walking over from another site.
    fn idling_at(&self, id: PersonId) -> Option<(PlaceId, SiteId)> {
        let person = self.person(id)?;
        if person.dead
            || person.in_party
            || person.captive.is_some()
            || self.npc_walks.contains_key(&id)
        {
            return None;
        }
        let (place, site) = self.current_site_of(person)?;
        Some((place, site?))
    }

    /// The saunter of someone idling in a town with a grid: the cells they
    /// go by and how far along they are, at the end of it once they are
    /// there.
    pub fn idle_walk(&self, id: PersonId) -> Option<TownWalk> {
        self.idle_walk_at(id, self.idling_at(id)?, self.hour)
    }

    /// What `id` is idling at now, for a view to show. `None` for someone
    /// with other things to do, one of which is keeping a stall.
    pub fn idle_of(&self, id: PersonId) -> Option<&'static Idle> {
        let (bout, _) = self.idle_bout(id, self.idle_clock);
        self.idle_in(id, self.idling_at(id)?, self.hour, bout)?.0
    }

    /// Marks `id` as standing on `cell` until their bout at `clock` ends.
    fn stand(&mut self, id: PersonId, at: (PlaceId, SiteId), cell: (u32, u32), clock: u64) {
        let (bout, _) = self.idle_bout(id, clock);
        let (place, site) = at;
        self.npc_stood.insert(
            id,
            Stood {
                place,
                site,
                cell,
                bout,
            },
        );
    }

    /// Has someone whose stall opens or shuts between `last_hour` and now
    /// set out from where they were standing.
    pub(crate) fn mark_stall_hours(&mut self, id: PersonId, at: (PlaceId, SiteId), last_hour: u32) {
        let Some(person) = self.person(id) else {
            return;
        };
        let keeps = |hour| self.keeps_stall(person, at.0, at.1, hour);
        if keeps(last_hour) == keeps(self.hour) {
            return;
        }
        if let Some(walk) = self.idle_walk_at(id, at, last_hour) {
            self.stand(id, at, walk.position().cell(), self.idle_clock);
        }
    }

    /// Moves everyone but the party `seconds` on: those walking over to
    /// another site, who idle from its cell once they are there, and the
    /// idle clock. Whoever the party is talking to stays where they are.
    pub(crate) fn people_move(&mut self, seconds: u32) {
        let held = self.conversation.and_then(|id| {
            let cell = self.idle_walk(id)?.position().cell();
            Some((id, self.idling_at(id)?, cell))
        });
        let mut arrived = Vec::new();
        self.npc_walks.retain(|&id, walk| {
            let needs = walk.seconds_left();
            if needs <= seconds {
                arrived.push((id, needs, *walk.path.last().expect("a path has cells")));
            } else {
                walk.walk_seconds(seconds);
            }
            needs > seconds
        });
        for (id, needs, cell) in arrived {
            if let Some(at) = self.idling_at(id) {
                self.stand(id, at, cell, self.idle_clock + u64::from(needs));
            }
        }
        self.idle_clock += u64::from(seconds);
        if let Some((id, at, cell)) = held {
            self.stand(id, at, cell, self.idle_clock);
        }
    }

    /// Whether [`World::let_idle`] moves anyone: the turn-based clock is
    /// waiting, and there is no fight.
    pub fn may_idle(&self) -> bool {
        self.time_mode == TimeMode::TurnBased && self.fight.is_none() && !self.pylgrym_dead()
    }

    /// Lets people move for `seconds` while the turn-based clock waits for
    /// an order. The hour does not change, and nothing happens to anyone.
    /// In real time the clock moves them, and this does nothing.
    pub fn let_idle(&mut self, seconds: u32) {
        if self.may_idle() {
            self.people_move(seconds);
        }
    }

    /// Where an idler stands in sixteenths of a cell.
    pub(crate) fn idle_pos(&self, id: PersonId) -> Option<CellPos> {
        self.idle_walk(id).map(|walk| walk.position())
    }
}
