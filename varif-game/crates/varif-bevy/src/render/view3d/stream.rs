//! Which chunks the near terrain holds, and in what order it builds them
//! (Pixel Vista roadmap step 44, spec §2.3). Plain bookkeeping with no
//! Bevy in it, so the order can be tested; [`super::ground`] runs the jobs
//! on background tasks.
//!
//! Around the chunk the view is centred on:
//!
//! - the 7 × 7 chunks within [`VIEW_RADIUS`] are the near terrain the spec
//!   draws (±224 m), or fewer if the player has set so
//!   ([`crate::settings::Graphics::near_radius`]);
//! - one ring more is meshed ahead ([`mesh_radius`]), so that stepping into
//!   the next chunk finds the new edge of the 7 × 7 already built: nothing
//!   pops in where it can be seen;
//! - one ring beyond that is generated ([`data_radius`]), because a mesh
//!   reads the chunks all round it for its edges.
//!
//! At most [`IN_FLIGHT`] jobs run at once (the spec's 8 chunks in flight),
//! nearest first. A chunk is let go one ring past where it is needed, so
//! walking back and forth over a chunk border does not rebuild it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use varif_core::{Chunk, ChunkCoord};

use super::terrain::Neighbourhood;

/// The chunks drawn round the view's chunk, at most: 7 × 7 (spec §2.1).
pub const VIEW_RADIUS: i32 = 3;
/// Jobs running at once (spec §2.3: up to 8 chunks in flight).
pub const IN_FLIGHT: usize = 8;

/// The chunks meshed for a view of `radius`: one ring ahead of the drawn ones.
pub const fn mesh_radius(radius: i32) -> i32 {
    radius + 1
}

/// The chunks generated: one ring more, for the meshes' edges.
pub const fn data_radius(radius: i32) -> i32 {
    mesh_radius(radius) + 1
}

/// How many chunks apart two chunks are, the larger of the two ways.
pub fn reach(a: ChunkCoord, b: ChunkCoord) -> i32 {
    (a.x - b.x).abs().max((a.y - b.y).abs())
}

/// The chunks within `radius` of `centre`, nearest first.
pub fn ring(centre: ChunkCoord, radius: i32) -> Vec<ChunkCoord> {
    let mut coords: Vec<ChunkCoord> = (-radius..=radius)
        .flat_map(|dy| (-radius..=radius).map(move |dx| (dx, dy)))
        .map(|(dx, dy)| ChunkCoord::new(centre.x + dx, centre.y + dy))
        .collect();
    coords.sort_by_key(|&c| {
        let (dx, dy) = (c.x - centre.x, c.y - centre.y);
        (reach(c, centre), dx.abs() + dy.abs(), dy, dx)
    });
    coords
}

/// A job for a background task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    /// Generate a chunk.
    Generate(ChunkCoord),
    /// Mesh a chunk whose neighbours are all generated.
    Mesh(ChunkCoord),
}

/// What to do this frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub jobs: Vec<Job>,
    /// Meshed chunks now too far away to keep.
    pub unmesh: Vec<ChunkCoord>,
}

/// The near terrain's chunks: generated, meshed, and being worked on.
#[derive(Default)]
pub struct Streamer {
    /// The view's chunk, and the radius drawn round it.
    view: Option<(ChunkCoord, i32)>,
    data: BTreeMap<ChunkCoord, Arc<Chunk>>,
    generating: BTreeSet<ChunkCoord>,
    meshed: BTreeSet<ChunkCoord>,
    meshing: BTreeSet<ChunkCoord>,
}

impl Streamer {
    /// The jobs to start with the view on `centre`, drawn to `radius`, and
    /// the meshes to drop.
    pub fn plan(&mut self, centre: ChunkCoord, radius: i32) -> Plan {
        // A view drawn less far lets go at once of what it no longer draws.
        let spare = i32::from(self.view.is_none_or(|(_, was)| was <= radius));
        self.view = Some((centre, radius));
        let (mesh_radius, data_radius) = (mesh_radius(radius), data_radius(radius));
        self.data
            .retain(|&coord, _| reach(coord, centre) <= data_radius + 1);
        let unmesh: Vec<ChunkCoord> = self
            .meshed
            .iter()
            .copied()
            .filter(|&coord| reach(coord, centre) > mesh_radius + spare)
            .collect();
        for coord in &unmesh {
            self.meshed.remove(coord);
        }
        let mut jobs = Vec::new();
        let mut free = IN_FLIGHT.saturating_sub(self.generating.len() + self.meshing.len());
        for coord in ring(centre, data_radius) {
            if free == 0 {
                break;
            }
            if !self.data.contains_key(&coord) {
                if self.generating.insert(coord) {
                    jobs.push(Job::Generate(coord));
                    free -= 1;
                }
                continue;
            }
            if reach(coord, centre) <= mesh_radius
                && !self.meshed.contains(&coord)
                && !self.meshing.contains(&coord)
                && self.neighbourhood(coord).is_some()
            {
                self.meshing.insert(coord);
                jobs.push(Job::Mesh(coord));
                free -= 1;
            }
        }
        Plan { jobs, unmesh }
    }

    /// A chunk has been generated.
    pub fn generated(&mut self, chunk: Arc<Chunk>) {
        self.generating.remove(&chunk.coord);
        self.data.insert(chunk.coord, chunk);
    }

    /// A chunk has been meshed. False if it is no longer wanted, and its
    /// mesh should be dropped.
    pub fn meshed(&mut self, coord: ChunkCoord) -> bool {
        self.meshing.remove(&coord);
        let wanted = self
            .view
            .is_none_or(|(centre, radius)| reach(coord, centre) <= mesh_radius(radius) + 1);
        if wanted {
            self.meshed.insert(coord);
        }
        wanted
    }

    /// The chunk and its eight neighbours, when all are generated.
    pub fn neighbourhood(&self, coord: ChunkCoord) -> Option<Neighbourhood> {
        Neighbourhood::gather(coord, |c| self.data.get(&c).cloned())
    }

    /// The generated chunk `coord`, if it is held.
    pub fn chunk(&self, coord: ChunkCoord) -> Option<&Arc<Chunk>> {
        self.data.get(&coord)
    }

    /// True when the chunk is meshed.
    pub fn is_meshed(&self, coord: ChunkCoord) -> bool {
        self.meshed.contains(&coord)
    }

    /// True when every chunk within `radius` of `centre` is meshed.
    pub fn is_ringed(&self, centre: ChunkCoord, radius: i32) -> bool {
        ring(centre, radius)
            .into_iter()
            .all(|coord| self.is_meshed(coord))
    }

    /// Jobs running.
    pub fn in_flight(&self) -> usize {
        self.generating.len() + self.meshing.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::view3d::ground::tests::slice_ground;

    #[test]
    fn the_ring_runs_nearest_first() {
        let centre = ChunkCoord::new(10, -4);
        let ring = ring(centre, 2);
        assert_eq!(ring.len(), 25);
        assert_eq!(ring[0], centre);
        let reaches: Vec<i32> = ring.iter().map(|&c| reach(c, centre)).collect();
        assert!(reaches.windows(2).all(|w| w[0] <= w[1]));
    }

    /// Done when (Pixel Vista roadmap step 44), for the streaming half:
    /// walking shows no pops. Running east along a row of chunks at four
    /// times running pace (24 m/s, 12 cells a second) at 60 frames a
    /// second, with each job taking a whole frame, every chunk of the
    /// drawn 7 × 7 is meshed on every frame once the first ring is built.
    #[test]
    fn running_never_shows_a_chunk_still_being_built() {
        let ground = slice_ground();
        let mut streamer = Streamer::default();
        // Fill the first ring, at the start of the first shaped road.
        let start = ground.roads.lines[0].start().chunk();
        let mut frames = 0;
        while !streamer.is_ringed(start, VIEW_RADIUS) {
            run_frame(&mut streamer, start, &ground);
            frames += 1;
            assert!(frames < 200, "the first ring is built");
        }
        // Then run three chunks east, 0.2 cells a frame.
        let cells = 3 * varif_core::CHUNK_SIZE * 5;
        for step in 0..cells {
            let x = start.origin().x + step / 5;
            let centre = varif_core::WorldCell::new(x, start.origin().y).chunk();
            run_frame(&mut streamer, centre, &ground);
            for coord in ring(centre, VIEW_RADIUS) {
                assert!(
                    streamer.is_meshed(coord),
                    "chunk ({}, {}) is drawn when the view is on ({}, {})",
                    coord.x,
                    coord.y,
                    centre.x,
                    centre.y
                );
            }
            assert!(streamer.in_flight() <= IN_FLIGHT);
        }
    }

    /// Drawn less far, the view lets go at once of the chunks past its new
    /// ring, and drawn far again it builds them again.
    #[test]
    fn a_shorter_view_drops_the_outer_chunks_at_once() {
        let ground = slice_ground();
        let centre = ground.roads.lines[0].start().chunk();
        let mut streamer = Streamer::default();
        let far_corner = ChunkCoord::new(centre.x + VIEW_RADIUS, centre.y);
        let settle = |streamer: &mut Streamer, radius| {
            for _ in 0..200 {
                run_frame_at(streamer, centre, radius, &ground);
            }
        };
        settle(&mut streamer, VIEW_RADIUS);
        assert!(streamer.is_ringed(centre, VIEW_RADIUS));
        let dropped = streamer.plan(centre, 1).unmesh;
        let side = |radius: i32| (2 * mesh_radius(radius) + 1).pow(2) as usize;
        assert_eq!(dropped.len(), side(VIEW_RADIUS) - side(1));
        assert!(!streamer.is_meshed(far_corner) && streamer.is_ringed(centre, 1));
        settle(&mut streamer, VIEW_RADIUS);
        assert!(streamer.is_ringed(centre, VIEW_RADIUS));
    }

    /// One frame: plan, then every job started finishes.
    fn run_frame(streamer: &mut Streamer, centre: ChunkCoord, ground: &varif_core::WorldGen) {
        run_frame_at(streamer, centre, VIEW_RADIUS, ground);
    }

    fn run_frame_at(
        streamer: &mut Streamer,
        centre: ChunkCoord,
        radius: i32,
        ground: &varif_core::WorldGen,
    ) {
        let plan = streamer.plan(centre, radius);
        for job in plan.jobs {
            match job {
                Job::Generate(coord) => streamer.generated(Arc::new(ground.chunk(coord))),
                Job::Mesh(coord) => {
                    assert!(streamer.neighbourhood(coord).is_some());
                    streamer.meshed(coord);
                }
            }
        }
    }
}
