//! Marks on the player's map: points of the world the party can make for,
//! with a road there or not (Casimir, 29 Dec 2026).
//!
//! The player marks a point on the map or in the world, and anything that
//! can tell the player of a crossing can mark one for them: a quest's stage,
//! a line of dialogue, a follower, an item read. All of them go through
//! [`crate::Knowledge::Mark`], so a mark is learned like any other knowledge.
//!
//! Marks are temporary: any of them can be taken off again with
//! [`crate::Command::Unmark`] or [`crate::Action::Unmark`]. So a quest does
//! not wait for its mark: [`crate::Trigger::ReachedSpot`] names the spot
//! itself, and still fires for a player who rubbed the mark out.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::command::{CommandError, Event};
use crate::knowledge::MapCell;
use crate::space::{map_cell_centre, WorldCell};
use crate::world::World;

/// Where a mark is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarkedSpot {
    /// One cell of the world, 2 m across.
    Cell(WorldCell),
    /// The middle of a pixel of the strategic map, as `map_layout.ron` counts
    /// them: near enough for what somebody says.
    Map(MapCell),
}

impl MarkedSpot {
    pub fn cell(self) -> WorldCell {
        match self {
            MarkedSpot::Cell(cell) => cell,
            MarkedSpot::Map(cell) => map_cell_centre(cell),
        }
    }
}

/// A point on the player's map.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapMark {
    /// Marking the same key again moves the mark.
    pub key: String,
    /// What the map calls it.
    pub name: String,
    pub at: MarkedSpot,
}

impl MapMark {
    /// Refuses a mark with a blank key or name.
    pub fn check(&self) -> Result<(), CommandError> {
        if self.key.trim().is_empty() || self.name.trim().is_empty() {
            return Err(CommandError::BlankMark);
        }
        Ok(())
    }
}

/// What the keys of the player's own marks begin with.
const OWN: &str = "own-mark-";

/// A key no mark on `marks` has, for a mark the player makes.
pub fn new_mark_key(marks: &BTreeMap<String, MapMark>) -> String {
    let last = marks
        .keys()
        .filter_map(|key| key.strip_prefix(OWN)?.parse::<u32>().ok())
        .max();
    format!("{OWN}{}", last.map_or(1, |last| last.saturating_add(1)))
}

impl World {
    /// Takes the mark with this key off the player's map.
    pub(crate) fn unmark(&mut self, key: &str) -> Result<Vec<Event>, CommandError> {
        let gone = self
            .known
            .marks
            .remove(key)
            .ok_or_else(|| CommandError::UnknownMark(key.to_string()))?;
        Ok(vec![Event::MarkRemoved {
            key: gone.key,
            name: gone.name,
        }])
    }

    /// Whether the party stands in open country within `cells` of `spot`.
    /// `ASSUMPTION`: a party in a place or on a road is nowhere near, since
    /// the core knows its cell only off the road. Travel to a mark always
    /// ends off the road.
    pub fn near_spot(&self, spot: MarkedSpot, cells: u32) -> bool {
        self.off_road.is_some_and(|off| {
            let (at, to) = (off.cell, spot.cell());
            let way = |a: i32, b: i32| (i64::from(a) - i64::from(b)).pow(2);
            way(at.x, to.x) + way(at.y, to.y) <= i64::from(cells).pow(2)
        })
    }
}
