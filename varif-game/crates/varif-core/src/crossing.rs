//! Crossings: bridges, fords, ferries and the other ways over a river or a
//! barrier.
//!
//! A crossing has a kind, the modes it takes, extra time, an optional toll,
//! a controller and a state from intact to destroyed (design, "Water and
//! other barriers"). Its state is core world state, changed only by
//! [`crate::Command::SetCrossingState`], and every change is logged with
//! its minute ([`CrossingChange`]) so that NPC trips can replan lazily
//! ([`crate::trip`]).
//!
//! Until the world has rivers and a world-scale grid, a crossing sits on a
//! road, some distance along it. It may also name the grid edge it opens,
//! for the pathfinder ([`World::crossing_edges`]).

use serde::{Deserialize, Serialize};

use crate::command::{CommandError, Event};
use crate::faction::FactionId;
use crate::ids::PlaceId;
use crate::knowledge::MapCell;
use crate::nav::CrossingEdge;
use crate::units::{Distance, GameMinutes, TravelMode};
use crate::world::World;

/// What sort of crossing it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CrossingKind {
    Bridge,
    Ford,
    Ferry,
    RopeBridge,
    SteppingStones,
    Tunnel,
    Pass,
    Gate,
}

impl CrossingKind {
    pub const ALL: [CrossingKind; 8] = [
        CrossingKind::Bridge,
        CrossingKind::Ford,
        CrossingKind::Ferry,
        CrossingKind::RopeBridge,
        CrossingKind::SteppingStones,
        CrossingKind::Tunnel,
        CrossingKind::Pass,
        CrossingKind::Gate,
    ];

    pub fn name(self) -> &'static str {
        match self {
            CrossingKind::Bridge => "bridge",
            CrossingKind::Ford => "ford",
            CrossingKind::Ferry => "ferry",
            CrossingKind::RopeBridge => "rope bridge",
            CrossingKind::SteppingStones => "stepping stones",
            CrossingKind::Tunnel => "tunnel",
            CrossingKind::Pass => "pass",
            CrossingKind::Gate => "gate",
        }
    }

    /// The modes a crossing of this kind takes unless its data says
    /// otherwise: a ford takes walkers and riders, a rope bridge and
    /// stepping stones only walkers, and the rest every mode.
    pub fn default_modes(self) -> Vec<TravelMode> {
        match self {
            CrossingKind::Ford => vec![TravelMode::OnFoot, TravelMode::Horse],
            CrossingKind::RopeBridge | CrossingKind::SteppingStones => vec![TravelMode::OnFoot],
            CrossingKind::Bridge
            | CrossingKind::Ferry
            | CrossingKind::Tunnel
            | CrossingKind::Pass
            | CrossingKind::Gate => TravelMode::ALL.to_vec(),
        }
    }
}

/// What shape a crossing is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CrossingState {
    #[default]
    Intact,
    /// ASSUMPTION: still takes walkers, if it took them, and nothing else.
    Damaged,
    Destroyed,
    /// Shut by whoever controls it.
    Closed,
}

impl CrossingState {
    pub const ALL: [CrossingState; 4] = [
        CrossingState::Intact,
        CrossingState::Damaged,
        CrossingState::Destroyed,
        CrossingState::Closed,
    ];

    pub fn name(self) -> &'static str {
        match self {
            CrossingState::Intact => "intact",
            CrossingState::Damaged => "damaged",
            CrossingState::Destroyed => "destroyed",
            CrossingState::Closed => "closed",
        }
    }

    /// Whether a crossing in this state that takes `modes` lets `mode` over.
    pub fn lets(self, mode: TravelMode, modes: &[TravelMode]) -> bool {
        match self {
            CrossingState::Intact => modes.contains(&mode),
            CrossingState::Damaged => {
                mode == TravelMode::OnFoot && modes.contains(&TravelMode::OnFoot)
            }
            CrossingState::Destroyed | CrossingState::Closed => false,
        }
    }
}

/// One crossing in the world.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crossing {
    /// Unique across the world. Knowledge and commands name it by this.
    pub key: String,
    pub name: String,
    pub kind: CrossingKind,
    /// The modes it takes when intact.
    pub modes: Vec<TravelMode>,
    /// The ends of the road it is on, in the road's own order (`a`, `b`).
    pub road: (PlaceId, PlaceId),
    /// How far along the road from `road.0`.
    pub at: Distance,
    /// Extra time to cross. Stored, not yet added to travel.
    pub extra: GameMinutes,
    /// Copper to cross. Stored, not yet charged.
    pub toll: u32,
    /// The faction that holds it, if any.
    pub controller: Option<FactionId>,
    pub state: CrossingState,
    /// The two side-by-side map cells it joins, for the grid pathfinder.
    pub edge: Option<(MapCell, MapCell)>,
}

impl Crossing {
    /// An intact crossing of `kind` with the modes of its kind, no extra
    /// time, toll, controller or edge.
    pub fn new(
        key: impl Into<String>,
        name: impl Into<String>,
        kind: CrossingKind,
        road: (PlaceId, PlaceId),
        at: Distance,
    ) -> Crossing {
        Crossing {
            key: key.into(),
            name: name.into(),
            kind,
            modes: kind.default_modes(),
            road,
            at,
            extra: GameMinutes::ZERO,
            toll: 0,
            controller: None,
            state: CrossingState::Intact,
            edge: None,
        }
    }

    /// Whether `mode` can cross it now.
    pub fn open_to(&self, mode: TravelMode) -> bool {
        self.state.lets(mode, &self.modes)
    }

    /// True when it is on the road between `x` and `y`, either way round.
    pub fn on_road(&self, x: PlaceId, y: PlaceId) -> bool {
        self.road == (x, y) || self.road == (y, x)
    }

    /// How far along its road it is from the end `from`, for a road of
    /// `length`.
    pub fn along_from(&self, from: PlaceId, length: Distance) -> Distance {
        if from == self.road.0 {
            self.at
        } else {
            length - self.at
        }
    }
}

/// One change of a crossing's state, as [`World::crossing_log`] keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrossingChange {
    pub crossing: String,
    pub before: CrossingState,
    pub after: CrossingState,
    /// Minutes from minute 0 of year 0 ([`World::absolute_minute`]).
    pub minute: u64,
}

/// One crossing as the world file writes it, inside the road it is on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrossingData {
    pub key: String,
    pub name: String,
    pub kind: CrossingKind,
    /// Leagues along the road from its `from` end: a whole number or a
    /// decimal.
    #[serde(with = "crate::units::leagues_text")]
    pub at: Distance,
    /// The modes it takes when intact. Left out, the kind decides
    /// ([`CrossingKind::default_modes`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modes: Option<Vec<TravelMode>>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub extra_minutes: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub toll: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controller: Option<FactionId>,
    #[serde(default, skip_serializing_if = "is_intact")]
    pub state: CrossingState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<(MapCell, MapCell)>,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

fn is_intact(state: &CrossingState) -> bool {
    *state == CrossingState::Intact
}

impl World {
    /// The crossing with this key, if the world has one.
    pub fn crossing(&self, key: &str) -> Option<&Crossing> {
        self.crossings.iter().find(|crossing| crossing.key == key)
    }

    /// The crossings on the road between `x` and `y`.
    pub fn crossings_on(&self, x: PlaceId, y: PlaceId) -> impl Iterator<Item = &Crossing> {
        self.crossings
            .iter()
            .filter(move |crossing| crossing.on_road(x, y))
    }

    /// Each crossing that names a grid edge, as the pathfinder opens it:
    /// for the modes its state lets over now, at its extra minutes.
    pub fn crossing_edges(&self) -> Vec<CrossingEdge> {
        self.crossings
            .iter()
            .filter_map(|crossing| {
                let (a, b) = crossing.edge?;
                Some(CrossingEdge {
                    a,
                    b,
                    modes: TravelMode::ALL
                        .into_iter()
                        .filter(|&mode| crossing.open_to(mode))
                        .collect(),
                    extra: crossing.extra.minutes(),
                })
            })
            .collect()
    }

    /// The state of the crossing `key` once the first `entries` changes of
    /// the log had happened.
    pub(crate) fn crossing_state_after(&self, key: &str, entries: usize) -> CrossingState {
        let (done, later) = self
            .crossing_log
            .split_at(entries.min(self.crossing_log.len()));
        if let Some(change) = done.iter().rev().find(|change| change.crossing == key) {
            return change.after;
        }
        if let Some(change) = later.iter().find(|change| change.crossing == key) {
            return change.before;
        }
        self.crossing(key)
            .map_or(CrossingState::Intact, |crossing| crossing.state)
    }

    pub(crate) fn set_crossing_state(
        &mut self,
        key: String,
        state: CrossingState,
    ) -> Result<Vec<Event>, CommandError> {
        let minute = self.absolute_minute();
        let crossing = self
            .crossings
            .iter_mut()
            .find(|crossing| crossing.key == key)
            .ok_or_else(|| CommandError::UnknownCrossing(key.clone()))?;
        if crossing.state == state {
            return Ok(vec![]);
        }
        let before = crossing.state;
        crossing.state = state;
        self.crossing_log.push(CrossingChange {
            crossing: key.clone(),
            before,
            after: state,
            minute,
        });
        Ok(vec![Event::CrossingStateChanged {
            crossing: key,
            state,
        }])
    }
}
