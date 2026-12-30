//! The fixed paths the capture plays (Pixel Vista spec §11.1).

use bevy::math::{IVec2, Vec2};
use varif_core::{RoadTrack, TownCell, WorldCell, WorldGen};

use super::super::rig::{CameraRig, RigMode};
use super::super::terrain::CELL_METRES;

/// The place every path is played at or near.
pub const PLACE: &str = "sthepenhall";

/// Where on the ground a path starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// On the road out of [`PLACE`], facing along it.
    Road,
    /// In [`PLACE`], one metre from a straight wall, facing along it.
    Wall,
}

/// The most a path may shimmer, as percentages of the picture in its worst
/// frame. PLACEHOLDER thresholds, from the spec's table.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Limits {
    pub changed: Option<f64>,
    pub flicker: Option<f64>,
    pub unexplained: Option<f64>,
}

/// One path: how the party stands, moves and looks for so many seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Path {
    pub id: &'static str,
    pub what: &'static str,
    pub spot: Spot,
    pub hour: u32,
    pub mode: RigMode,
    pub seconds: f32,
    /// Metres a second, ahead and to the right of the spot's heading.
    pub ahead: f32,
    pub right: f32,
    /// Where the camera looks at first, in degrees clockwise of the spot's
    /// heading, how far it turns each second, and how far down it looks.
    pub look: f32,
    pub turn: f32,
    pub pitch: f32,
    /// How many are camped there, or 0 for no camp.
    pub camp: u32,
    pub limits: Limits,
}

/// Late morning: full sun, and no chimney smokes.
const MORNING: u32 = 10;

/// The sun is low and still up on the first day of the year. PLACEHOLDER.
const GOLDEN: u32 = 16;

const STILL: Limits = Limits {
    changed: Some(0.0),
    flicker: None,
    unexplained: None,
};
const SLOW: Limits = Limits {
    changed: None,
    flicker: Some(0.3),
    unexplained: Some(1.0),
};
const BRISK: Limits = Limits {
    changed: None,
    flicker: Some(1.0),
    unexplained: Some(4.0),
};
const FAST: Limits = Limits {
    changed: None,
    flicker: Some(2.0),
    unexplained: None,
};

/// The stars are out, with no moon up on the first day of the year.
const MIDNIGHT: u32 = 0;

/// A path that stands still in third person on the road.
const STANDING: Path = Path {
    id: "",
    what: "",
    spot: Spot::Road,
    hour: MORNING,
    mode: RigMode::ThirdPerson,
    seconds: 10.0,
    ahead: 0.0,
    right: 0.0,
    look: 0.0,
    turn: 0.0,
    pitch: 12.0,
    camp: 0,
    limits: STILL,
};

/// Every path, in the order they are played. The speeds, turns and the
/// still paths' length are the spec's; the other lengths are PLACEHOLDER.
pub const PATHS: [Path; 12] = [
    Path {
        id: "S0-third",
        what: "still, third person",
        ..STANDING
    },
    Path {
        id: "S0-first",
        what: "still, first person",
        mode: RigMode::FirstPerson,
        pitch: 5.0,
        ..STANDING
    },
    Path {
        id: "T1",
        what: "strafe at 3 m/s",
        seconds: 6.0,
        right: 3.0,
        limits: SLOW,
        ..STANDING
    },
    Path {
        id: "T2-walk",
        what: "walk at 1.4 m/s",
        seconds: 6.0,
        ahead: 1.4,
        limits: BRISK,
        ..STANDING
    },
    Path {
        id: "T2-run",
        what: "run at 6 m/s",
        seconds: 6.0,
        ahead: 6.0,
        limits: BRISK,
        ..STANDING
    },
    Path {
        id: "R1",
        what: "orbit at 30 deg/s",
        seconds: 12.0,
        turn: 30.0,
        limits: BRISK,
        ..STANDING
    },
    // To set beside R1, which is the same view without the camp.
    Path {
        id: "C1",
        what: "orbit a camp of 50 at 30 deg/s",
        seconds: 12.0,
        turn: 30.0,
        camp: 50,
        limits: BRISK,
        ..STANDING
    },
    Path {
        id: "R2-slow",
        what: "look round, 90 deg in 9 s",
        mode: RigMode::FirstPerson,
        seconds: 9.0,
        turn: 10.0,
        pitch: 5.0,
        limits: BRISK,
        ..STANDING
    },
    Path {
        id: "R2-fast",
        what: "look round, 90 deg in 0.5 s",
        mode: RigMode::FirstPerson,
        seconds: 0.5,
        turn: 180.0,
        pitch: 5.0,
        limits: FAST,
        ..STANDING
    },
    Path {
        id: "F1",
        what: "walk past a wall at 1 m",
        spot: Spot::Wall,
        mode: RigMode::FirstPerson,
        seconds: 8.0,
        ahead: 1.4,
        look: 12.0,
        pitch: 5.0,
        limits: FAST,
        ..STANDING
    },
    Path {
        id: "V1",
        what: "pan the vista, golden hour",
        hour: GOLDEN,
        mode: RigMode::FirstPerson,
        seconds: 9.0,
        turn: 10.0,
        pitch: 0.0,
        limits: SLOW,
        ..STANDING
    },
    Path {
        id: "N1",
        what: "pan the night sky",
        hour: MIDNIGHT,
        mode: RigMode::FirstPerson,
        seconds: 9.0,
        turn: 10.0,
        pitch: -20.0,
        limits: Limits {
            changed: None,
            flicker: None,
            unexplained: None,
        },
        ..STANDING
    },
];

/// The paths a trial plays: both still views for a second, and two seconds of
/// the orbit where it flickered most. PLACEHOLDER.
pub fn trial_paths() -> Vec<Path> {
    PATHS
        .into_iter()
        .filter_map(|path| match path.id {
            "S0-third" | "S0-first" => Some(Path {
                seconds: 1.0,
                ..path
            }),
            "R1" => Some(Path {
                seconds: 2.0,
                look: 75.0,
                ..path
            }),
            _ => None,
        })
        .collect()
}

/// A cell to stand on and a heading, in degrees clockwise of north.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    pub cell: WorldCell,
    pub heading: f32,
}

impl Path {
    /// How many frames the path runs for.
    pub fn frames(&self) -> u32 {
        (self.seconds * super::FRAMES_PER_SECOND as f32).round() as u32
    }

    /// The party's cell and place in it, in cells from its centre, and the
    /// camera, on the path's `frame`th frame.
    pub fn at(&self, stand: Stand, frame: u32) -> (WorldCell, Vec2, CameraRig) {
        let t = frame as f32 / super::FRAMES_PER_SECOND as f32;
        let (sin, cos) = stand.heading.to_radians().sin_cos();
        // East and south.
        let (ahead, right) = (Vec2::new(sin, -cos), Vec2::new(cos, sin));
        let moved = (ahead * self.ahead + right * self.right) * t / CELL_METRES;
        let cells = moved.round();
        let mut rig = CameraRig {
            yaw: (stand.heading + self.look + self.turn * t).rem_euclid(360.0),
            pitch: self.pitch,
            ..CameraRig::default()
        };
        rig.set_mode(self.mode);
        let cells_moved = cells.as_ivec2();
        (
            stand.cell.offset(cells_moved.x, cells_moved.y),
            moved - cells,
            rig,
        )
    }
}

/// How far out of [`PLACE`] the road paths start, and how far ahead of that
/// the road's heading is taken, in half cells (metres). PLACEHOLDER.
const ROAD_OUT: i64 = 400;
const ROAD_AHEAD: i64 = 40;

/// Where `spot` is on this ground, or `None` when the ground has no such
/// place.
pub fn stand(gen: &WorldGen, spot: Spot) -> Option<Stand> {
    match spot {
        Spot::Road => {
            let line = gen
                .roads
                .lines
                .iter()
                .find(|line| line.from == PLACE || line.to == PLACE)?;
            let track = RoadTrack::of(line);
            let along = |out: i64| {
                let s = if line.from == PLACE {
                    out
                } else {
                    track.length() - out
                };
                track.cell_at(s.clamp(0, track.length()))
            };
            let (cell, ahead) = (along(ROAD_OUT), along(ROAD_OUT + ROAD_AHEAD));
            let way = IVec2::new(ahead.x - cell.x, ahead.y - cell.y).as_vec2();
            Some(Stand {
                cell,
                heading: way.x.atan2(-way.y).to_degrees(),
            })
        }
        Spot::Wall => wall_walk(gen),
    }
}

/// The longest straight row of open cells in [`PLACE`] with a wall all
/// along its right. A cell is two metres wide, so its middle is a metre
/// from the wall.
fn wall_walk(gen: &WorldGen) -> Option<Stand> {
    let stamp = gen.stamps.stamps.iter().find(|s| s.place == PLACE)?;
    let is_open = |cell| stamp.walkable_at(cell);
    let is_wall = |cell| stamp.town_cell(cell) == Some(TownCell::Blocked);
    let mut best: Option<(i32, Stand)> = None;
    // The way walked, the way to its right, and its heading.
    for (way, right, heading) in [((1, 0), (0, 1), 90.0), ((0, 1), (-1, 0), 180.0)] {
        for y in 0..stamp.depth {
            for x in 0..stamp.width {
                let cell = stamp.origin.offset(x, y);
                let length = (0..)
                    .take_while(|n| {
                        let here = cell.offset(way.0 * n, way.1 * n);
                        is_open(here) == Some(true)
                            && is_wall(here.offset(right.0, right.1))
                    })
                    .count() as i32;
                if length > best.map_or(0, |(length, _)| length) {
                    best = Some((length, Stand { cell, heading }));
                }
            }
        }
    }
    best.map(|(_, stand)| stand)
}
