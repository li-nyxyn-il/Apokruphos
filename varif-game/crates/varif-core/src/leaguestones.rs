//! The leaguestones on the ground: where each stands, and what is carved on
//! it (Casimir, 31 Dec 2026: the three between Yhlgrym and Atzhaim).
//!
//! - **Where.** No stone's height is written down, so the height map can be
//!   sculpted again under them. A stone by a road is kept in `roads.ron` as a
//!   distance along it, and stands beside the road's line there. A stone on a
//!   peak is kept in `data/leaguestones.ron` as a point near it, and stands on
//!   the highest ground round that point. [`WorldGen::stones`] works the cells
//!   out once from the ground.
//! - **What.** [`LeaguestoneBook`] holds the inscriptions. Whoever of the
//!   company knows the tongue reads them ([`Command::ReadLeaguestone`]).
//! - **Rules.** A camp near one is warded ([`World::at_leaguestone`]). The
//!   [`World`] has no ground, so a front end gives it the cells
//!   ([`World::set_stones`]), as it does the roads' biomes.
//!
//! [`Command::ReadLeaguestone`]: crate::Command::ReadLeaguestone

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::bubble::{RoadTrack, WorldGen};
use crate::character::Tongue;
use crate::chunk::{is_water, BLOCKED};
use crate::command::{CommandError, Event};
use crate::data::WorldFile;
use crate::ids::PersonId;
use crate::knowledge::MapCell;
use crate::maps::HeightMap;
use crate::road_raster::RoadNet;
use crate::space::{map_cell_centre, on_the_map, WorldCell, CELLS_PER_MAP_CELL};
use crate::tongues::FLUENT;
use crate::town::WALK_CELLS_PER_MINUTE;
use crate::world::{World, LEAGUESTONE_REACH};

/// The file's name in the data folder.
pub const LEAGUESTONES_FILE: &str = "leaguestones.ron";

/// How well a tongue must be held to read a stone in it: "Broken".
/// PLACEHOLDER.
pub const READING_LEVEL: u32 = 3;

/// How near the middle of its road a stone may stand, and how far off, in
/// cells. PLACEHOLDER.
const BESIDE: (i32, i32) = (3, 6);

/// How many cells round a stone nothing grows. PLACEHOLDER.
const CLEARING: i32 = 2;

/// Where a stone stands, as the data says it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stands {
    /// Beside the road between two places, where `roads.ron` puts it.
    Road(String, String),
    /// On the highest ground within so many map cells of a map cell.
    Peak { near: (i32, i32), within: u32 },
}

/// How many cells apart the ground of a peak is looked at first. The relief
/// laid over the height map lifts some crest beside its highest pixel above
/// it, so three pixels round it are looked over.
const STRIDE: i32 = 6;

/// One inscription.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inscription {
    pub tongue: Tongue,
    /// The words as they are carved, where they are known.
    #[serde(default)]
    pub words: String,
    pub meaning: String,
}

/// A stone with something carved on it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoneEntry {
    pub key: String,
    pub stands: Stands,
    pub lines: Vec<Inscription>,
}

/// The whole of `data/leaguestones.ron`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaguestoneBook(pub Vec<StoneEntry>);

/// The game's leaguestones.
pub fn leaguestone_book() -> &'static LeaguestoneBook {
    static BOOK: OnceLock<LeaguestoneBook> = OnceLock::new();
    BOOK.get_or_init(|| {
        LeaguestoneBook::parse(include_str!("../../../data/leaguestones.ron"))
            .expect("data/leaguestones.ron is checked by the tests")
    })
}

impl LeaguestoneBook {
    /// Reads the file. Refuses two stones with one key, a stone with nothing
    /// to read, and a peak off the map or with no room to look for it.
    pub fn parse(text: &str) -> Result<LeaguestoneBook, String> {
        let stones: Vec<StoneEntry> = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(text)
            .map_err(|e| e.to_string())?;
        for (i, stone) in stones.iter().enumerate() {
            let key = &stone.key;
            if stones[..i].iter().any(|other| other.key == *key) {
                return Err(format!("two stones share the key \"{key}\""));
            }
            if stone.lines.is_empty() || stone.lines.iter().any(|l| l.meaning.trim().is_empty()) {
                return Err(format!("\"{key}\" needs a line, and each line a meaning"));
            }
            if let Stands::Peak { near, within } = stone.stands {
                if !on_the_map(MapCell::new(near.0, near.1)) {
                    return Err(format!("\"{key}\" is near {near:?}, off the map"));
                }
                if !(1..=20).contains(&within) {
                    return Err(format!("\"{key}\" must be within 1 to 20 pixels"));
                }
            }
        }
        Ok(LeaguestoneBook(stones))
    }

    /// The stone with this key.
    pub fn stone(&self, key: &str) -> Option<&StoneEntry> {
        self.0.iter().find(|stone| stone.key == key)
    }

    /// The stone on the road between two places.
    fn on_road(&self, a: &str, b: &str) -> Option<&StoneEntry> {
        self.0.iter().find(|stone| match &stone.stands {
            Stands::Road(from, to) => (from == a && to == b) || (from == b && to == a),
            Stands::Peak { .. } => false,
        })
    }

    /// What does not fit the world of `file`: a stone on a road that has none
    /// in `roads.ron`, or several, so that it is not clear which is meant.
    pub fn problems(&self, file: &WorldFile) -> Vec<String> {
        let mut problems = Vec::new();
        for stone in &self.0 {
            let Stands::Road(a, b) = &stone.stands else {
                continue;
            };
            let road = file
                .roads
                .iter()
                .find(|r| (&r.from == a && &r.to == b) || (&r.from == b && &r.to == a));
            let count = road.map_or(0, |road| road.leaguestones.len());
            if count != 1 {
                problems.push(format!(
                    "\"{}\" stands on the road from \"{a}\" to \"{b}\", which has {count} leaguestones, not one",
                    stone.key
                ));
            }
        }
        problems
    }

    /// The stones whose peak is not inside their circle on this height map:
    /// the ground is still rising at its edge, so the stone stands on a
    /// slope.
    pub fn strayed(&self, height: &HeightMap) -> Vec<&str> {
        let strays = self.0.iter().filter(|stone| match stone.stands {
            Stands::Peak { near, within } => {
                top_pixel(height, near, within).is_some_and(|(_, inside)| !inside)
            }
            Stands::Road(..) => false,
        });
        strays.map(|stone| stone.key.as_str()).collect()
    }
}

/// A leaguestone on the ground.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StandingStone {
    pub cell: WorldCell,
    /// Where its carved face looks: the road's cell beside it, or south for
    /// one on a peak.
    pub faces: WorldCell,
    /// Its key in the [`LeaguestoneBook`], when there is something to read.
    pub key: Option<String>,
}

/// Where the data puts the stones: found from the world file, before there is
/// ground to stand them on.
#[derive(Clone, Debug)]
pub(crate) enum StoneSpot {
    /// This many half cells along the line of a road, by its place in the
    /// road net.
    Road {
        from: String,
        to: String,
        at: i64,
    },
    Peak {
        near: (i32, i32),
        within: u32,
    },
}

/// Every stone of `file` and of the book, with its key.
pub(crate) fn stone_spots(file: &WorldFile, roads: &RoadNet) -> Vec<(Option<String>, StoneSpot)> {
    let book = leaguestone_book();
    let by_roads = file.roads.iter().flat_map(|road| {
        let line = roads.line(&road.from, &road.to);
        let length = line.map(|line| RoadTrack::of(line).length());
        let key = book.on_road(&road.from, &road.to).map(|s| s.key.clone());
        let stones = road.leaguestones.iter().filter_map(move |stone| {
            let at = i128::from(length?) * i128::from(stone.at.walk_minutes())
                / i128::from(road.leagues.walk_minutes().max(1));
            let spot = StoneSpot::Road {
                from: road.from.clone(),
                to: road.to.clone(),
                at: at as i64,
            };
            Some((key.clone(), spot))
        });
        stones.collect::<Vec<_>>()
    });
    let on_peaks = book.0.iter().filter_map(|stone| match stone.stands {
        Stands::Peak { near, within } => {
            Some((Some(stone.key.clone()), StoneSpot::Peak { near, within }))
        }
        Stands::Road(..) => None,
    });
    by_roads.chain(on_peaks).collect()
}

/// The highest pixel of the height map within `within` map cells of `near`,
/// and whether it lies inside that circle and not at its edge. Between equals
/// the one nearest `near` wins. `None` when the circle is off the height map.
fn top_pixel(height: &HeightMap, near: (i32, i32), within: u32) -> Option<((u32, u32), bool)> {
    let per = i64::from(height.grid.cells_per_pixel());
    let middle = map_cell_centre(MapCell::new(near.0, near.1));
    let (cx, cy) = height.grid.pixel_of(middle)?;
    let reach = i64::from(within) * i64::from(CELLS_PER_MAP_CELL) / per;
    let mut best: Option<((u16, i64), (u32, u32))> = None;
    for (dx, dy) in (-reach..=reach).flat_map(|dy| (-reach..=reach).map(move |dx| (dx, dy))) {
        let far = dx * dx + dy * dy;
        let (x, y) = (i64::from(cx) + dx, i64::from(cy) + dy);
        if far > reach * reach || x < 0 || y < 0 {
            continue;
        }
        let (x, y) = (x as u32, y as u32);
        if x >= height.grid.width || y >= height.grid.height {
            continue;
        }
        let rank = (height.grey(x, y), -far);
        if best.is_none_or(|(top, _)| rank > top) {
            best = Some((rank, (x, y)));
        }
    }
    let ((_, far), pixel) = best?;
    // A pixel's own width from the edge is at the edge.
    let inside = -far <= (reach - 1).max(0).pow(2);
    Some((pixel, inside))
}

impl WorldGen {
    /// Every leaguestone there is, on the ground. Worked out the first time
    /// it is asked for.
    pub fn stones(&self) -> &[StandingStone] {
        self.stones.get_or_init(|| {
            let spots = self.stone_spots.iter();
            let stones = spots.filter_map(|(key, spot)| {
                let (cell, faces) = match spot {
                    StoneSpot::Road { from, to, at } => self.beside_the_road(from, to, *at)?,
                    StoneSpot::Peak { near, within } => {
                        let top = self.top_of_the_peak(*near, *within)?;
                        (top, top.offset(0, 1))
                    }
                };
                let key = key.clone();
                Some(StandingStone { cell, faces, key })
            });
            stones.collect()
        })
    }

    /// The best cell for a stone beside the road `at` half cells along its
    /// line, and the road's cell there: dry and clear of the road, on a level
    /// with it, and the higher side of it if there is one.
    fn beside_the_road(&self, from: &str, to: &str, at: i64) -> Option<(WorldCell, WorldCell)> {
        let road = self.track(from, to)?.cell_at(at);
        let ground = |cell| i32::from(self.stamps.height(cell, &self.maps));
        let level = ground(road);
        let (near, far) = BESIDE;
        let clear = |cell: WorldCell| {
            let mut round = square(cell, 1);
            !is_water(cell, &self.maps)
                && !self.stamps.reserved(cell)
                && !round.any(|cell| self.roads.is_road(cell))
        };
        let best = square(road, far)
            .filter(|cell| {
                let (dx, dy) = (cell.x - road.x, cell.y - road.y);
                (near * near..=far * far).contains(&(dx * dx + dy * dy)) && clear(*cell)
            })
            .min_by_key(|&cell| {
                let (dx, dy) = (cell.x - road.x, cell.y - road.y);
                let rise = ground(cell) - level;
                (rise.abs() > 1, -rise.clamp(-1, 1), dx * dx + dy * dy)
            });
        Some((best.unwrap_or(road), road))
    }

    /// The highest cell of the peak near a map cell: the height map's highest
    /// pixel, and then the highest cell of the ground round it.
    fn top_of_the_peak(&self, near: (i32, i32), within: u32) -> Option<WorldCell> {
        let height = &self.maps.height;
        let ((x, y), _) = top_pixel(height, near, within)?;
        let per = height.grid.cells_per_pixel();
        let middle = height.grid.pixel_origin(x, y).offset(per / 2, per / 2);
        let highest = |from: WorldCell, reach: i32, step: i32| {
            let ring = square(WorldCell::new(0, 0), reach / step);
            let cells = ring.map(|by| from.offset(by.x * step, by.y * step));
            let dry = cells.filter(|&cell| !is_water(cell, &self.maps));
            dry.max_by_key(|&cell| {
                let (dx, dy) = (i64::from(cell.x - from.x), i64::from(cell.y - from.y));
                let far = dx * dx + dy * dy;
                (self.stamps.height(cell, &self.maps), -far)
            })
        };
        // Every few cells of the pixels round it, and then
        // every cell near the highest of them.
        let coarse = highest(middle, 3 * per, STRIDE)?;
        highest(coarse, 2 * STRIDE, 1)
    }

    /// Stands the stones on `chunk`: nobody walks through one, and nothing
    /// grows at its foot.
    pub(crate) fn stand_stones(&self, chunk: &mut crate::chunk::Chunk) {
        for stone in self.stones() {
            for cell in square(stone.cell, CLEARING) {
                if cell.chunk() == chunk.coord {
                    let (x, y) = cell.in_chunk();
                    chunk.clear_prop(x, y);
                    if cell == stone.cell {
                        chunk.add_flags(x, y, BLOCKED);
                    }
                }
            }
        }
    }

    /// Whether `cell` is kept clear at the foot of a stone.
    pub(crate) fn at_a_stones_foot(&self, cell: WorldCell) -> bool {
        self.stones().iter().any(|stone| {
            let (x, y) = (cell.x - stone.cell.x, cell.y - stone.cell.y);
            x.abs() <= CLEARING && y.abs() <= CLEARING
        })
    }
}

/// The cells up to `reach` from `middle` either way.
fn square(middle: WorldCell, reach: i32) -> impl Iterator<Item = WorldCell> {
    let around = -reach..=reach;
    let rows = around.clone();
    rows.flat_map(move |y| around.clone().map(move |x| middle.offset(x, y)))
}

/// One line of a stone, and who of the company read it out: nobody when none
/// of them knows its tongue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reading {
    /// Which of the stone's lines it is.
    pub line: usize,
    pub reader: Option<PersonId>,
}

impl World {
    /// Gives the world the leaguestones' cells ([`WorldGen::stones`]). They
    /// are not saved.
    pub fn set_stones(&mut self, stones: &[StandingStone]) {
        self.stone_cells = stones.iter().map(|stone| stone.cell).collect();
    }

    /// Brings the leaguestones of a world read from a save up to `today`'s:
    /// one may have been moved along its road since.
    pub fn take_leaguestones_of(&mut self, today: &World) {
        let same = |a: &crate::world::Place, b: &crate::world::Place| a.key == b.key;
        let places = self.places.iter().zip(&today.places);
        if self.places.len() == today.places.len() && places.into_iter().all(|(a, b)| same(a, b)) {
            self.leaguestones = today.leaguestones.clone();
        }
    }

    /// Whether the party stands off the road within [`LEAGUESTONE_REACH`] of
    /// a leaguestone, as the crow flies.
    pub(crate) fn near_a_stone(&self) -> bool {
        let reach = i64::from(LEAGUESTONE_REACH.walk_minutes()) * i64::from(WALK_CELLS_PER_MINUTE);
        self.off_road.is_some_and(|off| {
            self.stone_cells.iter().any(|stone| {
                let x = i64::from(stone.x) - i64::from(off.cell.x);
                let y = i64::from(stone.y) - i64::from(off.cell.y);
                x * x + y * y <= reach * reach
            })
        })
    }

    /// Who of those with the player reads `tongue` best: the player if they
    /// can at all.
    fn reader_of(&self, tongue: Tongue) -> Option<PersonId> {
        let level = |id: PersonId| {
            let sheet = self.people.get(id.index())?.sheet.as_ref()?;
            let level = sheet.tongue_level(tongue);
            // "Old, old, Shentz words" were legible to the pylgrym, whose
            // own tongue was Shentz (A Pylgrym's Plight).
            let old = tongue == Tongue::OldShentz && sheet.tongue_level(Tongue::Shentz) >= FLUENT;
            Some(if old { level.max(READING_LEVEL) } else { level })
                .filter(|&level| level >= READING_LEVEL)
        };
        let player = self.player_id().filter(|&id| level(id).is_some());
        player.or_else(|| {
            let here = self.company_here().into_iter();
            let able = here.filter_map(|id| Some((level(id)?, id)));
            able.max_by_key(|&(level, id)| (level, std::cmp::Reverse(id)))
                .map(|(_, id)| id)
        })
    }

    /// [`crate::Command::ReadLeaguestone`]. No time passes.
    pub(crate) fn read_leaguestone(&mut self, key: &str) -> Result<Vec<Event>, CommandError> {
        let stone = leaguestone_book()
            .stone(key)
            .ok_or(CommandError::NothingToRead)?;
        let lines = stone.lines.iter().enumerate();
        let readings = lines
            .map(|(line, inscription)| Reading {
                line,
                reader: self.reader_of(inscription.tongue),
            })
            .collect();
        Ok(vec![Event::LeaguestoneRead {
            stone: stone.key.clone(),
            readings,
        }])
    }
}

/// What a reading says, for [`crate::text`].
pub(crate) fn reading_words(world: &World, key: &str, readings: &[Reading]) -> String {
    let Some(stone) = leaguestone_book().stone(key) else {
        return String::new();
    };
    let told = readings.iter().filter_map(|reading| {
        let line = stone.lines.get(reading.line)?;
        let script = format!("{} script is carved in the stone", line.tongue.name());
        let words = match line.words.as_str() {
            "" => format!("{script}."),
            words => format!("{script}: \"{words}\""),
        };
        let meaning = &line.meaning;
        let read = match reading.reader {
            None => "Nobody here can read it.".to_string(),
            Some(id) if world.player_id() == Some(id) => {
                format!("You read: \"{meaning}\"")
            }
            Some(id) => format!(
                "{} reads aloud: \"{meaning}\"",
                crate::text::person_name(world, id)
            ),
        };
        Some(format!("{words} {read}"))
    });
    told.collect::<Vec<_>>().join(" ")
}
