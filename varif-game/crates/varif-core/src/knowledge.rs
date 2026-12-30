//! What the player knows of the world: the crossings they have discovered,
//! the map cells they have explored and the points marked on their map
//! ([`crate::marks`]).
//!
//! The player's planner runs on this belief, not on the truth (design,
//! "Player knowledge", Casimir, 1 Dec 2026). A crossing the player has not
//! discovered does not exist for it. Knowledge changes only through a reveal,
//! which any source can raise: a [`crate::Command::Reveal`] from the host
//! (exploring, a quest), a dialogue [`crate::Action::Reveal`], or an item's
//! [`crate::EffectPayload::Reveal`]. Every one goes through [`World::learn`].

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::command::{CommandError, Event};
use crate::ids::PersonId;
use crate::marks::MapMark;
use crate::world::World;

/// The widest and tallest area one reveal may cover, in map cells.
/// ASSUMPTION: larger than the whole strategic map, so it only stops a
/// mistyped corner from walking billions of rows.
pub const MAX_AREA_SIDE: u32 = 4096;

/// One macro cell: one pixel of the strategic map, by column and row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct MapCell {
    pub x: i32,
    pub y: i32,
}

impl MapCell {
    pub const fn new(x: i32, y: i32) -> MapCell {
        MapCell { x, y }
    }
}

/// Something the player can come to know.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Knowledge {
    /// One crossing, by its key. Revealing a crossing the world does not
    /// have is refused.
    Crossing(String),
    /// Every map cell in the rectangle between two corners, ends included.
    /// The corners may be given in either order.
    Area { from: MapCell, to: MapCell },
    /// A point to mark on the map. Marking a key the map has moves it.
    Mark(MapMark),
}

impl Knowledge {
    /// The corners of an area, lowest column and row first. `None` for
    /// anything else.
    pub fn corners(&self) -> Option<(MapCell, MapCell)> {
        match self {
            Knowledge::Crossing(_) | Knowledge::Mark(_) => None,
            Knowledge::Area { from, to } => Some((
                MapCell::new(from.x.min(to.x), from.y.min(to.y)),
                MapCell::new(from.x.max(to.x), from.y.max(to.y)),
            )),
        }
    }

    /// Refuses a blank crossing key, an area past [`MAX_AREA_SIDE`] and a
    /// mark with a blank key or name.
    pub fn check(&self) -> Result<(), CommandError> {
        match self {
            Knowledge::Crossing(key) if key.trim().is_empty() => Err(CommandError::BlankCrossing),
            Knowledge::Crossing(_) => Ok(()),
            Knowledge::Mark(mark) => mark.check(),
            Knowledge::Area { .. } => {
                let (from, to) = self.corners().expect("an area has corners");
                let side = |low: i32, high: i32| i64::from(high) - i64::from(low) + 1;
                let limit = i64::from(MAX_AREA_SIDE);
                if side(from.x, to.x) > limit || side(from.y, to.y) > limit {
                    Err(CommandError::AreaTooLarge)
                } else {
                    Ok(())
                }
            }
        }
    }

    /// A short description, for a host to show.
    pub fn note(&self) -> String {
        match self {
            Knowledge::Crossing(key) => format!("the crossing {key}"),
            Knowledge::Mark(mark) => format!("where {} is", mark.name),
            Knowledge::Area { .. } => {
                let (from, to) = self.corners().expect("an area has corners");
                format!(
                    "the map from ({}, {}) to ({}, {})",
                    from.x, from.y, to.x, to.y
                )
            }
        }
    }
}

/// Where a reveal came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RevealSource {
    /// A [`crate::Command::Reveal`]: exploring, a quest, or anything else the
    /// host raises.
    Direct,
    /// An item's use or consumed effect.
    Item { item: String },
    /// A dialogue action, in a conversation with this NPC.
    Dialogue { person: PersonId },
}

/// The explored map cells, kept as runs of cells along each row. The runs
/// of a row are sorted, and no two overlap or touch, so revealing a whole
/// region costs one run per row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Explored {
    rows: BTreeMap<i32, Vec<(i32, i32)>>,
}

impl Explored {
    pub fn contains(&self, cell: MapCell) -> bool {
        self.covers_run(cell.y, cell.x, cell.x)
    }

    /// True when every cell between the corners is explored. The corners
    /// must be lowest first, as [`Knowledge::corners`] gives them.
    pub fn contains_rect(&self, from: MapCell, to: MapCell) -> bool {
        (from.y..=to.y).all(|y| self.covers_run(y, from.x, to.x))
    }

    /// Explores every cell between the corners, lowest first, and returns
    /// how many were not explored before.
    pub fn insert_rect(&mut self, from: MapCell, to: MapCell) -> u64 {
        (from.y..=to.y)
            .map(|y| self.insert_run(y, from.x, to.x))
            .sum()
    }

    /// How many cells are explored.
    pub fn len(&self) -> u64 {
        self.rows
            .values()
            .flatten()
            .map(|&(start, end)| run_len(start, end))
            .sum()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// True when one run of row `y` covers `start..=end`. Runs never touch,
    /// so a covered stretch always lies inside a single run.
    fn covers_run(&self, y: i32, start: i32, end: i32) -> bool {
        let Some(runs) = self.rows.get(&y) else {
            return false;
        };
        let after = runs.partition_point(|&(run_start, _)| run_start <= start);
        after > 0 && runs[after - 1].1 >= end
    }

    /// Explores `start..=end` on row `y`, merging it with the runs it
    /// overlaps or touches, and returns how many cells were new.
    fn insert_run(&mut self, y: i32, start: i32, end: i32) -> u64 {
        let runs = self.rows.entry(y).or_default();
        // Widened so a run at the edge of i32 still touches its neighbour.
        let (low, high) = (i64::from(start) - 1, i64::from(end) + 1);
        let first = runs.partition_point(|&(_, run_end)| i64::from(run_end) < low);
        let last = first
            + runs[first..]
                .iter()
                .take_while(|&&(run_start, _)| i64::from(run_start) <= high)
                .count();
        let already: u64 = runs[first..last]
            .iter()
            .map(|&(run_start, run_end)| {
                let overlap_start = run_start.max(start);
                let overlap_end = run_end.min(end);
                if overlap_start <= overlap_end {
                    run_len(overlap_start, overlap_end)
                } else {
                    0
                }
            })
            .sum();
        let merged = runs[first..last]
            .iter()
            .fold((start, end), |(s, e), &(rs, re)| (s.min(rs), e.max(re)));
        runs.splice(first..last, [merged]);
        run_len(start, end) - already
    }
}

fn run_len(start: i32, end: i32) -> u64 {
    (i64::from(end) - i64::from(start) + 1) as u64
}

/// Everything the player knows. Saved with the world; empty for a save from
/// before there was knowledge.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerKnowledge {
    /// The keys of the crossings the player has discovered.
    #[serde(default)]
    pub crossings: BTreeSet<String>,
    #[serde(default)]
    pub explored: Explored,
    /// The points marked on the map, by key.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub marks: BTreeMap<String, MapMark>,
}

impl PlayerKnowledge {
    pub fn knows_crossing(&self, key: &str) -> bool {
        self.crossings.contains(key)
    }

    pub fn is_explored(&self, cell: MapCell) -> bool {
        self.explored.contains(cell)
    }

    /// True when the player knows the crossing, has explored every cell of
    /// the area, or has a mark with that key, wherever it is.
    pub fn knows(&self, knowledge: &Knowledge) -> bool {
        match knowledge {
            Knowledge::Crossing(key) => self.knows_crossing(key),
            Knowledge::Mark(mark) => self.marks.contains_key(&mark.key),
            Knowledge::Area { .. } => {
                let (from, to) = knowledge.corners().expect("an area has corners");
                self.explored.contains_rect(from, to)
            }
        }
    }
}

impl World {
    /// Adds `knowledge` to what the player knows. Returns an event only when
    /// something new was learned. Refuses, changing nothing, what
    /// [`Knowledge::check`] refuses.
    pub(crate) fn learn(
        &mut self,
        knowledge: &Knowledge,
        source: RevealSource,
    ) -> Result<Vec<Event>, CommandError> {
        knowledge.check()?;
        let events = match knowledge {
            Knowledge::Crossing(key) => {
                if self.crossing(key).is_none() {
                    return Err(CommandError::UnknownCrossing(key.clone()));
                }
                if self.known.crossings.insert(key.clone()) {
                    vec![Event::CrossingRevealed {
                        crossing: key.clone(),
                        source,
                    }]
                } else {
                    vec![]
                }
            }
            Knowledge::Mark(mark) => {
                let before = self.known.marks.insert(mark.key.clone(), mark.clone());
                if before.as_ref() == Some(mark) {
                    vec![]
                } else {
                    vec![Event::PlaceMarked {
                        key: mark.key.clone(),
                        name: mark.name.clone(),
                        source,
                    }]
                }
            }
            Knowledge::Area { .. } => {
                let (from, to) = knowledge.corners().expect("an area has corners");
                let cells = self.known.explored.insert_rect(from, to);
                if cells > 0 {
                    vec![Event::AreaRevealed {
                        from,
                        to,
                        cells,
                        source,
                    }]
                } else {
                    vec![]
                }
            }
        };
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(explored: &Explored, y: i32) -> Vec<(i32, i32)> {
        explored.rows.get(&y).cloned().unwrap_or_default()
    }

    /// Inserting a run: separate runs stay apart in order, touching runs
    /// merge, a run bridging two others merges all three and counts the gap,
    /// a run inside another adds nothing, and runs at the edges of the
    /// number range merge without overflow. Each case gives the runs already
    /// on the row, the new run, the cells it adds and the row after.
    #[test]
    fn inserting_a_run_merges_and_counts_new_cells() {
        type Case = (
            &'static str,
            Vec<(i32, i32)>,
            (i32, i32),
            u64,
            Vec<(i32, i32)>,
        );
        let cases: Vec<Case> = vec![
            (
                "separate",
                vec![(10, 12)],
                (0, 2),
                3,
                vec![(0, 2), (10, 12)],
            ),
            ("touching", vec![(0, 2)], (3, 4), 2, vec![(0, 4)]),
            (
                "bridging",
                vec![(0, 2), (6, 8), (20, 21)],
                (1, 7),
                3,
                vec![(0, 8), (20, 21)],
            ),
            ("inside", vec![(-5, 5)], (-1, 1), 0, vec![(-5, 5)]),
            (
                "range edges",
                vec![(i32::MAX - 1, i32::MAX), (i32::MIN, i32::MIN + 1)],
                (i32::MAX - 3, i32::MAX - 2),
                2,
                vec![(i32::MIN, i32::MIN + 1), (i32::MAX - 3, i32::MAX)],
            ),
        ];
        for (name, before, (from, to), added, after) in cases {
            let mut explored = Explored::default();
            for (a, b) in before {
                explored.insert_run(4, a, b);
            }
            let cells = explored.len();
            assert_eq!(explored.insert_run(4, from, to), added, "{name}");
            assert_eq!(runs(&explored, 4), after, "{name}");
            assert_eq!(explored.len(), cells + added, "{name}");
        }
    }

    #[test]
    fn contains_checks_each_end_and_the_gaps() {
        let mut explored = Explored::default();
        explored.insert_run(1, 3, 5);
        explored.insert_run(1, 9, 9);
        let at = |x| explored.contains(MapCell::new(x, 1));
        assert_eq!(
            (2..=10).map(at).collect::<Vec<_>>(),
            vec![false, true, true, true, false, false, false, true, false]
        );
        assert!(!explored.contains(MapCell::new(4, 0)));
        assert!(explored.covers_run(1, 3, 5));
        assert!(!explored.covers_run(1, 3, 9));
    }

    #[test]
    fn an_area_note_names_its_corners_lowest_first() {
        let area = Knowledge::Area {
            from: MapCell::new(5, -1),
            to: MapCell::new(2, 3),
        };
        assert_eq!(area.note(), "the map from (2, -1) to (5, 3)");
        assert_eq!(
            Knowledge::Crossing("hollow-ford".into()).note(),
            "the crossing hollow-ford"
        );
    }
}
