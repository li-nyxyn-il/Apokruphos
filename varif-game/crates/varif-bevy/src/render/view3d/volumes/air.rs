//! The air over the ground: fog that lies, pools and runs, and the wind that
//! goes round the mountains with the cloud they raise.
//!
//! Three square grids lie round the camera, each eight times coarser than the
//! one inside it ([`GRIDS`]), and each time runs faster on the coarser ones
//! ([`Grid::rate`]): what crosses a pixel of the picture in a second is metres
//! wide close by and a kilometre wide at the horizon.
//!
//! - **Fog** is a layer of cold air, heavier than the air over it. How deep it
//!   is is kept for each cell, and how fast it runs for each side between two.
//!   It runs down the slope of its own top ([`Grid::run_the_fog`]), so it
//!   pours off a hill, fills a hollow, and spills over the lowest side. It
//!   forms in patches that come and go, more of it on slopes, and it thins
//!   everywhere, so there is always some on its way down.
//! - **Wind** follows the lie of the land, and what stands out over it is in
//!   its way ([`Grid::blow`]): it parts round a summit and curls up behind it.
//!   High up, where it climbs, it leaves cloud, which it carries off the summit
//!   and turns in its eddies.
//!
//! All of it is for the eye alone. Nothing here reads or writes the world's
//! own state but its ground (D4).

use varif_core::{ground_height_coarse, WorldCell, WorldGen, STEP_METRES, SUB_STEPS};

/// Cells along a side of each grid.
pub const SIDE: usize = 128;
const CELLS: usize = SIDE * SIDE;

/// The grids, finest first: the level of far terrain ([`super::super::far`])
/// whose spacing is a cell of it. 32 m, 256 m and 2 km, out to 2, 16 and
/// 131 km.
pub const GRIDS: [u32; 3] = [4, 7, 10];

/// A grid's corner is a multiple of this many of its cells, so it seldom moves.
const SNAP: i32 = 16;

/// How hard the fog's weight drives it down a slope, in metres a second each
/// second, how soon the ground slows it, and the fastest it runs. PLACEHOLDER.
const FOG_WEIGHT: f32 = 0.9;
const FOG_DRAG: f32 = 0.035;
const FOG_FASTEST: f32 = 9.0;
/// How much of the wind's speed the fog on open ground has. PLACEHOLDER.
const FOG_WIND: f32 = 0.35;
/// Seconds in which fog forms and thins, and in which it burns off once the
/// weather has turned. PLACEHOLDER.
const FOG_SECONDS: f32 = 140.0;
const FOG_BURNS_OFF: f32 = 25.0;
/// The deepest fog, in metres, that all runs: under that it lies still.
const FOG_RUNS: f32 = 70.0;

/// The longest step of the wind, in seconds of the finest grid's time.
const WIND_STEP: f32 = 0.5;
/// How far over the land about it a summit stands that stops the wind, in cells'
/// widths, and how many cells off that land reaches. PLACEHOLDER.
const IN_THE_WAY: f32 = 0.5;
const LAND_ABOUT: usize = 9;
/// How much of what each cell of the wind has beyond its neighbours it gives
/// up in a step: enough that no two go back and forth.
const EVENED: f32 = 0.12;
/// Rounds of evening out the pressure. More part the wind more cleanly.
const PRESSURE_ROUNDS: usize = 14;
/// How strongly eddies are kept turning. PLACEHOLDER.
const EDDIES: f32 = 0.35;
/// How far cloud is carried before two thirds of it is gone, in cells.
/// PLACEHOLDER.
const CLOUD_CARRIED: f32 = 12.0;
/// How much of the weather's own wind, which goes over the summits, carries
/// their cloud; the rest is the wind that goes round them. PLACEHOLDER.
const OVER_THE_TOP: f32 = 0.4;
/// How far over the slope that raised it a cloud's middle is: so many metres,
/// and so much of a cell's width.
const CLOUD_OVER_SLOPE: [f32; 2] = [60.0, 0.12];

/// What the weather gives the air.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Breath {
    /// Metres a second, east and south.
    pub wind: [f32; 2],
    /// How deep fog lies on level ground, in metres; 0 in all weather but fog.
    pub fog: f32,
    /// How ready the air is to turn to cloud where it rises, 0 to 1.
    pub damp: f32,
    /// How far over the lowlands it does, in metres.
    pub cloud_base: f32,
}

/// One square of air.
#[derive(Clone, Debug)]
pub struct Grid {
    /// The far terrain's level its cells are as wide as.
    pub lod: u32,
    /// Its low corner, in its own cells.
    pub corner: [i32; 2],
    /// Metres above the sea.
    pub ground: Vec<f32>,
    /// How far each cell stands out over the land about it, as a share of what
    /// stops the wind, 0 to 1.
    stands: Vec<f32>,
    /// How deep the fog is, in metres.
    pub fog: Vec<f32>,
    /// How deep it would come to be if it lay where it forms, and the second
    /// of the grid's time that is for.
    forms: Vec<f32>,
    forms_at: Option<i64>,
    /// How fast it runs over each cell's east side and its south side, in
    /// metres a second.
    runs: [Vec<f32>; 2],
    /// The wind over each cell, east and south, in metres a second.
    pub wind: [Vec<f32>; 2],
    /// The weather's own wind, over it all.
    aloft: [f32; 2],
    pressure: Vec<f32>,
    /// How much cloud the mountains have raised, 0 to 1, and how high its
    /// middle is, in metres above the sea.
    pub cloud: Vec<f32>,
    pub cloud_height: Vec<f32>,
    /// The cloud as it was a step of the wind ago: what is drawn is between.
    before: [Vec<f32>; 2],
    /// How far into the wind's next step it is, in the grid's own seconds.
    waited: f32,
    /// The grid's own time, in seconds.
    time: f32,
}

fn at(x: usize, z: usize) -> usize {
    z * SIDE + x
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `field` between its cells' middles, held at the grid's edge.
fn between(field: &[f32], x: f32, z: f32) -> f32 {
    let last = (SIDE - 1) as f32;
    let (x, z) = (x.clamp(0.0, last), z.clamp(0.0, last));
    let (i, k) = ((x as usize).min(SIDE - 2), (z as usize).min(SIDE - 2));
    let (a, b) = (x - i as f32, z - k as f32);
    let row = |k: usize| field[at(i, k)] * (1.0 - a) + field[at(i + 1, k)] * a;
    row(k) * (1.0 - b) + row(k + 1) * b
}

/// Smooth noise about 0 to 1 over the plane, one bump to a unit.
fn bumps(x: f32, z: f32, salt: u32) -> f32 {
    let (i, k) = (x.floor(), z.floor());
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (a, b) = (ease(x - i), ease(z - k));
    let corner = |dx: i32, dz: i32| {
        let h = super::super::surface::hash_u32(
            ((i as i32 + dx) as u32).wrapping_mul(0x9e37_79b1)
                ^ ((k as i32 + dz) as u32).wrapping_mul(0xc2b2_ae3d)
                ^ salt,
        );
        (h & 0xffff) as f32 / 65_535.0
    };
    let row = |dz| corner(0, dz) * (1.0 - a) + corner(1, dz) * a;
    row(0) * (1.0 - b) + row(1) * b
}

impl Grid {
    /// The still air of grid `lod` round `centre`, over ground of `height`.
    pub fn new(lod: u32, centre: WorldCell, height: &impl Fn(WorldCell, u32) -> f32) -> Grid {
        let mut grid = Grid {
            lod,
            corner: Grid::corner_for(lod, centre),
            ground: vec![0.0; CELLS],
            stands: vec![0.0; CELLS],
            fog: vec![0.0; CELLS],
            forms: vec![0.0; CELLS],
            forms_at: None,
            runs: [vec![0.0; CELLS], vec![0.0; CELLS]],
            wind: [vec![0.0; CELLS], vec![0.0; CELLS]],
            aloft: [0.0; 2],
            pressure: vec![0.0; CELLS],
            cloud: vec![0.0; CELLS],
            cloud_height: vec![0.0; CELLS],
            before: [vec![0.0; CELLS], vec![0.0; CELLS]],
            waited: 0.0,
            time: 0.0,
        };
        for i in 0..CELLS {
            grid.ground[i] = height(grid.cell(i % SIDE, i / SIDE), lod);
        }
        grid.cloud_height.copy_from_slice(&grid.ground);
        grid.before[1].copy_from_slice(&grid.ground);
        grid.weigh_the_land();
        grid
    }

    /// How wide a cell is, in metres.
    pub fn metres(&self) -> f32 {
        ((1u32 << self.lod) * 2) as f32
    }

    /// How many of its own seconds pass in one of the finest grid's.
    pub fn rate(&self) -> f32 {
        (1u32 << (self.lod - GRIDS[0])) as f32
    }

    /// The world cell at the middle of its cell `(x, z)`.
    fn cell(&self, x: usize, z: usize) -> WorldCell {
        let wide = 1 << self.lod;
        WorldCell::new(
            (self.corner[0] + x as i32) * wide + wide / 2,
            (self.corner[1] + z as i32) * wide + wide / 2,
        )
    }

    fn corner_for(lod: u32, centre: WorldCell) -> [i32; 2] {
        [centre.x, centre.y]
            .map(|c| ((c >> lod) + SNAP / 2).div_euclid(SNAP) * SNAP - SIDE as i32 / 2)
    }

    /// Moves the grid to stand round `centre`, and what is in it stays where
    /// it is in the world. What comes in over the edge has the fog and the
    /// wind of the old edge, and no cloud. False if it has gone so far that
    /// nothing is left, and its air is new and still.
    fn follow(&mut self, centre: WorldCell, height: &impl Fn(WorldCell, u32) -> f32) -> bool {
        let corner = Grid::corner_for(self.lod, centre);
        let by = [corner[0] - self.corner[0], corner[1] - self.corner[1]];
        if by == [0, 0] {
            return true;
        }
        if by.iter().any(|by| by.unsigned_abs() as usize >= SIDE) {
            let time = self.time;
            *self = Grid::new(self.lod, centre, height);
            self.time = time;
            return false;
        }
        self.corner = corner;
        let from = |i: usize| {
            let x = (i % SIDE) as i32 + by[0];
            let z = (i / SIDE) as i32 + by[1];
            let last = SIDE as i32 - 1;
            let held = at(x.clamp(0, last) as usize, z.clamp(0, last) as usize);
            (held, x == x.clamp(0, last) && z == z.clamp(0, last))
        };
        let shift = |field: &mut Vec<f32>, outside: Option<f32>| {
            *field = (0..CELLS)
                .map(|i| match (from(i), outside) {
                    ((_, false), Some(value)) => value,
                    ((held, _), _) => field[held],
                })
                .collect();
        };
        let [run_x, run_z] = &mut self.runs;
        let [wind_x, wind_z] = &mut self.wind;
        for field in [&mut self.fog, run_x, run_z, wind_x, wind_z] {
            shift(field, None);
        }
        let [cloud_before, height_before] = &mut self.before;
        for field in [&mut self.pressure, &mut self.cloud, cloud_before] {
            shift(field, Some(0.0));
        }
        for field in [&mut self.ground, &mut self.cloud_height, height_before] {
            shift(field, None);
        }
        for i in (0..CELLS).filter(|&i| !from(i).1) {
            self.ground[i] = height(self.cell(i % SIDE, i / SIDE), self.lod);
            self.cloud_height[i] = self.ground[i];
            self.before[1][i] = self.ground[i];
        }
        self.weigh_the_land();
        self.forms_at = None;
        true
    }

    /// Makes new air as it is in weather that has lasted a while.
    fn settle(&mut self, breath: &Breath, base: f32) {
        let rate = self.rate();
        self.fog.fill(breath.fog);
        for (wind, blows) in self.wind.iter_mut().zip(breath.wind) {
            wind.fill(blows);
        }
        if breath.fog > 0.0 {
            for _ in 0..120 {
                self.run_the_fog(FOG_SECONDS / 120.0 * rate.min(8.0), breath);
            }
        }
        if self.lod > GRIDS[0] {
            for _ in 0..60 {
                self.time += WIND_STEP * 2.0 * rate;
                self.blow(WIND_STEP * 2.0 * rate, breath, base);
            }
        }
    }

    /// Works out what stands out over the land about it.
    fn weigh_the_land(&mut self) {
        let mut about = self.ground.clone();
        for _ in 0..2 {
            for step in [1, SIDE] {
                let from = about.clone();
                for line in 0..SIDE {
                    let start = if step == 1 { line * SIDE } else { line };
                    let value = |k: i32| from[start + k.clamp(0, SIDE as i32 - 1) as usize * step];
                    let wide = LAND_ABOUT as i32;
                    let mut sum: f32 = (-wide..=wide).map(value).sum();
                    for k in 0..SIDE as i32 {
                        about[start + k as usize * step] = sum / (2 * wide + 1) as f32;
                        sum += value(k + wide + 1) - value(k - wide);
                    }
                }
            }
        }
        let stops = IN_THE_WAY * self.metres();
        for i in 0..CELLS {
            self.stands[i] = smooth(0.0, stops, self.ground[i] - about[i]);
        }
    }

    /// Works out where fog forms: in patches that drift and come and go, and
    /// more of it on a slope.
    fn form_the_fog(&mut self, breath: &Breath) {
        let wide = self.metres();
        let turn = self.time / 90.0;
        let drift = breath.wind.map(|w| w * FOG_WIND * self.time / wide);
        for i in 0..CELLS {
            let (x, z) = (i % SIDE, i / SIDE);
            let place = [
                (self.corner[0] + x as i32) as f32 - drift[0],
                (self.corner[1] + z as i32) as f32 - drift[1],
            ];
            let bump = |scale: f32, salt: u32| {
                let now = |later| {
                    let salt = salt + turn as u32 + later;
                    bumps(place[0] / scale, place[1] / scale, salt)
                };
                now(0) + (now(1) - now(0)) * turn.fract()
            };
            let patch = smooth(
                0.25,
                0.75,
                bump(11.0, 0x0f06) * 0.65 + bump(4.0, 0x5a17) * 0.35,
            );
            let (left, right) = (at(x.max(1) - 1, z), at((x + 1).min(SIDE - 1), z));
            let (up, down) = (at(x, z.max(1) - 1), at(x, (z + 1).min(SIDE - 1)));
            let steep = (self.ground[left] - self.ground[right])
                .hypot(self.ground[up] - self.ground[down])
                / (2.0 * wide);
            self.forms[i] = breath.fog * (0.12 + 1.6 * patch) * (1.0 + (steep * 4.0).min(1.5));
        }
    }

    /// Lets `seconds` of the grid's own time go by for the fog.
    pub fn run_the_fog(&mut self, seconds: f32, breath: &Breath) {
        self.time += seconds;
        let wide = self.metres();
        if breath.fog <= 0.0 && self.fog.iter().all(|&deep| deep <= 0.0) {
            return;
        }
        // It runs from the higher top to the lower.
        let slowed = 1.0 / (1.0 + FOG_DRAG * seconds);
        let mut leaves = vec![0.0f32; CELLS];
        for (axis, step) in [(0, 1), (1, SIDE)] {
            for z in 0..SIDE - axis {
                for x in 0..SIDE - (1 - axis) {
                    let (i, j) = (at(x, z), at(x, z) + step);
                    let top = |i: usize| self.ground[i] + self.fog[i];
                    let fall = (top(i) - top(j)) / wide;
                    let push = FOG_WEIGHT * fall + FOG_DRAG * FOG_WIND * breath.wind[axis];
                    let run = (self.runs[axis][i] + push * seconds) * slowed;
                    let run = run.clamp(-FOG_FASTEST, FOG_FASTEST);
                    self.runs[axis][i] = run;
                    leaves[if run > 0.0 { i } else { j }] += run.abs();
                }
            }
        }
        // No cell gives more than it has.
        let share = seconds / wide;
        let mut change = vec![0.0f32; CELLS];
        for (axis, step) in [(0, 1), (1, SIDE)] {
            for z in 0..SIDE - axis {
                for x in 0..SIDE - (1 - axis) {
                    let (i, j) = (at(x, z), at(x, z) + step);
                    let run = self.runs[axis][i];
                    let (from, to) = if run > 0.0 { (i, j) } else { (j, i) };
                    let most = 0.5 / (leaves[from] * share).max(0.5);
                    let goes = self.fog[from].min(FOG_RUNS) * run.abs() * share * most;
                    change[from] -= goes;
                    change[to] += goes;
                }
            }
        }
        // It forms, and thins.
        let forms = breath.fog > 0.0;
        let now = (self.time / self.rate()) as i64;
        if forms && self.forms_at != Some(now) {
            self.forms_at = Some(now);
            self.form_the_fog(breath);
        }
        let ends = if forms { FOG_SECONDS } else { FOG_BURNS_OFF };
        let kept = (-seconds / ends).exp();
        for i in 0..CELLS {
            let forms = if forms { self.forms[i] } else { 0.0 };
            let deep = (self.fog[i] + change[i]).max(0.0);
            let deep = forms + (deep - forms) * kept;
            self.fog[i] = if deep < 0.05 { 0.0 } else { deep };
        }
    }

    /// Lets `seconds` of the grid's own time go by for the wind and the cloud
    /// it raises, which begins `base` metres above the sea.
    pub fn blow(&mut self, seconds: f32, breath: &Breath, base: f32) {
        self.waited += seconds;
        let step = WIND_STEP * self.rate();
        while self.waited >= step {
            self.waited -= step;
            self.wind_step(step, breath, base);
        }
    }

    fn wind_step(&mut self, seconds: f32, breath: &Breath, base: f32) {
        self.before[0].copy_from_slice(&self.cloud);
        self.before[1].copy_from_slice(&self.cloud_height);
        self.aloft = breath.wind;
        let wide = self.metres();
        let blows = breath.wind[0].hypot(breath.wind[1]).max(0.1);
        let across = blows / wide * seconds;

        // The wind carries itself on, sharply: a plain step would smear every
        // eddy away in a few cells.
        let far = seconds / wide;
        let carried = |field: &[f32], [wx, wz]: [&[f32]; 2]| -> Vec<f32> {
            let back = |field: &[f32], sign: f32| -> Vec<f32> {
                (0..CELLS)
                    .map(|i| {
                        let (x, z) = ((i % SIDE) as f32, (i / SIDE) as f32);
                        between(field, x - sign * wx[i] * far, z - sign * wz[i] * far)
                    })
                    .collect()
            };
            let ahead = back(field, 1.0);
            let again = back(&ahead, -1.0);
            (0..CELLS)
                .map(|i| {
                    let (x, z) = (i % SIDE, i / SIDE);
                    let sharper = ahead[i] + (field[i] - again[i]) * 0.5;
                    // Never past what was there to be carried.
                    let from =
                        |v: f32, w: f32| (v - w * far).clamp(0.0, (SIDE - 2) as f32) as usize;
                    let (a, b) = (from(x as f32, wx[i]), from(z as f32, wz[i]));
                    let near = [at(a, b), at(a + 1, b), at(a, b + 1), at(a + 1, b + 1)];
                    let low = near.iter().fold(f32::MAX, |low, &n| low.min(field[n]));
                    let high = near.iter().fold(f32::MIN, |high, &n| high.max(field[n]));
                    sharper.clamp(low, high)
                })
                .collect()
        };
        let [wx, wz] = &self.wind;
        let mut wind = [carried(wx, [wx, wz]), carried(wz, [wx, wz])];
        // The cloud's height is carried by how much of it there is.
        let heavy: Vec<f32> = (self.cloud.iter().zip(&self.cloud_height))
            .map(|(cloud, height)| cloud * height)
            .collect();
        let drift: Vec<[f32; 2]> = (0..CELLS).map(|i| self.cloud_wind(i)).collect();
        let [east, south] = [0, 1].map(|k| drift.iter().map(|d| d[k]).collect::<Vec<f32>>());
        let (cloud, heavy) = (
            carried(&self.cloud, [&east, &south]),
            carried(&heavy, [&east, &south]),
        );

        // Eddies are kept turning, against what the grid wears away.
        let inside = |i: usize| {
            let (x, z) = (i % SIDE, i / SIDE);
            x > 0 && z > 0 && x < SIDE - 1 && z < SIDE - 1
        };
        let turns: Vec<f32> = (0..CELLS)
            .map(|i| match inside(i) {
                true => {
                    (wind[1][i + 1] - wind[1][i - 1] - wind[0][i + SIDE] + wind[0][i - SIDE]) * 0.5
                }
                false => 0.0,
            })
            .collect();
        for i in (0..CELLS).filter(|&i| inside(i)) {
            let dx = turns[i + 1].abs() - turns[i - 1].abs();
            let dz = turns[i + SIDE].abs() - turns[i - SIDE].abs();
            let long = dx.hypot(dz);
            if long > 1e-4 {
                let force = EDDIES * turns[i] * across.min(1.0);
                wind[0][i] += dz / long * force;
                wind[1][i] -= dx / long * force;
            }
        }
        // The weather's own wind comes in again, and the mountains hold it.
        let comes = (across * 0.05).min(1.0);
        for (axis, wind) in wind.iter_mut().enumerate() {
            for i in 0..CELLS {
                let open = if inside(i) {
                    comes * (1.0 - self.stands[i])
                } else {
                    1.0
                };
                wind[i] += (breath.wind[axis] - wind[i]) * open;
                wind[i] *= 1.0 - self.stands[i];
            }
        }
        // What piles up is pushed aside: round the mountain.
        let spreads: Vec<f32> = (0..CELLS)
            .map(|i| match inside(i) {
                true => {
                    (wind[0][i + 1] - wind[0][i - 1] + wind[1][i + SIDE] - wind[1][i - SIDE]) * 0.5
                }
                false => 0.0,
            })
            .collect();
        for round in 0..PRESSURE_ROUNDS * 2 {
            for i in (0..CELLS).filter(|&i| inside(i) && (i % SIDE + i / SIDE) % 2 == round % 2) {
                let p = &self.pressure;
                let around = p[i - 1] + p[i + 1] + p[i - SIDE] + p[i + SIDE];
                self.pressure[i] = (around - spreads[i]) * 0.25;
            }
        }
        for i in (0..CELLS).filter(|&i| inside(i)) {
            let p = &self.pressure;
            wind[0][i] -= (p[i + 1] - p[i - 1]) * 0.5;
            wind[1][i] -= (p[i + SIDE] - p[i - SIDE]) * 0.5;
        }
        let fastest = blows * 2.5;
        for i in 0..CELLS {
            let speed = wind[0][i].hypot(wind[1][i]);
            if speed > fastest {
                wind[0][i] *= fastest / speed;
                wind[1][i] *= fastest / speed;
            }
        }
        for (kept, wind) in self.wind.iter_mut().zip(&wind) {
            for i in 0..CELLS {
                kept[i] = if inside(i) {
                    let around = wind[i - 1] + wind[i + 1] + wind[i - SIDE] + wind[i + SIDE];
                    wind[i] + (around * 0.25 - wind[i]) * EVENED
                } else {
                    wind[i]
                };
            }
        }

        // Air that climbs a slope leaves cloud, in puffs. It thins as it goes.
        let kept = (-across / CLOUD_CARRIED).exp();
        let puff = self.time / (wide / blows * 9.0);
        for i in 0..CELLS {
            let (x, z) = (i % SIDE, i / SIDE);
            let slope = if inside(i) {
                (self.ground[i + 1] - self.ground[i - 1]) * breath.wind[0]
                    + (self.ground[i + SIDE] - self.ground[i - SIDE]) * breath.wind[1]
            } else {
                0.0
            };
            let climbs = (slope / (2.0 * wide * blows) * 5.0).clamp(0.0, 1.0);
            let high = smooth(base - 300.0, base + 700.0, self.ground[i]);
            let place = [
                (self.corner[0] + x as i32) as f32 / 5.0,
                (self.corner[1] + z as i32) as f32 / 5.0,
            ];
            let a = bumps(place[0], place[1], 0x3c0d + puff as u32);
            let b = bumps(place[0], place[1], 0x3c0e + puff as u32);
            let puffs = smooth(0.48, 0.78, a + (b - a) * puff.fract());
            let climbs = (0.7 * self.stands[i] + 0.5 * climbs).min(1.0);
            let raised = breath.damp * high * climbs * puffs * 0.7 * across.min(1.0);
            let old = cloud[i] * kept;
            let new = raised * (1.0 - old).max(0.0);
            let whole = old + new;
            let over = self.ground[i] + CLOUD_OVER_SLOPE[0] + CLOUD_OVER_SLOPE[1] * wide;
            self.cloud_height[i] = if whole > 1e-3 {
                let was = heavy[i] / cloud[i].max(1e-4);
                (was * old + over * new) / whole
            } else {
                over
            };
            self.cloud[i] = if whole > 1e-3 { whole.min(1.0) } else { 0.0 };
        }
    }

    /// How much cloud there is over cell `i` and how high, as it is drawn.
    pub fn cloud_at(&self, i: usize) -> [f32; 2] {
        let t = (self.waited / (WIND_STEP * self.rate())).clamp(0.0, 1.0);
        let mix = |a: f32, b: f32| a + (b - a) * t;
        [
            mix(self.before[0][i], self.cloud[i]),
            mix(self.before[1][i], self.cloud_height[i]),
        ]
    }

    /// The wind that carries the cloud over cell `i`, in metres a second.
    pub fn cloud_wind(&self, i: usize) -> [f32; 2] {
        [0, 1].map(|k| self.wind[k][i] + (self.aloft[k] - self.wind[k][i]) * OVER_THE_TOP)
    }

    /// How fast the fog runs over cell `i`, in metres a second.
    pub fn run_at(&self, i: usize) -> [f32; 2] {
        let (x, z) = (i % SIDE, i / SIDE);
        [
            (self.runs[0][i] + self.runs[0][at(x.max(1) - 1, z)]) * 0.5,
            (self.runs[1][i] + self.runs[1][at(x, z.max(1) - 1)]) * 0.5,
        ]
    }
}

/// The drawn height of the coarse ground, in metres above the sea.
pub fn ground_of(gen: &WorldGen) -> impl Fn(WorldCell, u32) -> f32 + '_ {
    |cell, lod| {
        let sub = ground_height_coarse(gen.seed, &gen.maps, cell, lod);
        (sub as f32 / SUB_STEPS as f32 * STEP_METRES as f32).max(0.0)
    }
}

/// All the air round the camera.
#[derive(Clone, Debug)]
pub struct Air {
    pub grids: Vec<Grid>,
    /// How high the lowlands of the widest grid are, in metres above the sea.
    pub lowland: f32,
}

impl Air {
    /// The air round `centre` in weather that has lasted a while.
    pub fn new(centre: WorldCell, breath: &Breath, height: &impl Fn(WorldCell, u32) -> f32) -> Air {
        let grids = GRIDS.map(|lod| Grid::new(lod, centre, height)).to_vec();
        let mut air = Air {
            lowland: 0.0,
            grids,
        };
        air.lowland = air.lowest();
        let base = air.lowland + breath.cloud_base;
        for grid in &mut air.grids {
            grid.settle(breath, base);
        }
        air
    }

    /// Lets `seconds` go by round `centre`.
    pub fn advance(
        &mut self,
        seconds: f32,
        centre: WorldCell,
        breath: &Breath,
        height: &impl Fn(WorldCell, u32) -> f32,
    ) {
        let kept: Vec<bool> = (self.grids.iter_mut())
            .map(|grid| grid.follow(centre, height))
            .collect();
        self.lowland = self.lowest();
        let base = self.lowland + breath.cloud_base;
        for (grid, kept) in self.grids.iter_mut().zip(kept) {
            if !kept {
                grid.settle(breath, base);
                continue;
            }
            let rate = grid.rate();
            // Fog runs no more than a quarter of a cell at a time.
            let steps = (seconds / 0.25).ceil().max(1.0);
            for _ in 0..steps as u32 {
                grid.run_the_fog(seconds / steps * rate, breath);
            }
            if grid.lod > GRIDS[0] {
                grid.blow(seconds * rate, breath, base);
            }
        }
    }

    /// The height a fifth of the widest grid is lower than, leaving out the
    /// sea.
    fn lowest(&self) -> f32 {
        let mut land: Vec<f32> = (self.grids.last().into_iter().flat_map(|grid| &grid.ground))
            .copied()
            .filter(|&ground| ground > 0.0)
            .collect();
        if land.is_empty() {
            return 0.0;
        }
        let fifth = land.len() / 5;
        *land.select_nth_unstable_by(fifth, f32::total_cmp).1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: WorldCell = WorldCell { x: 0, y: 0 };

    fn foggy(wind: f32) -> Breath {
        Breath {
            wind: [wind, 0.0],
            fog: 20.0,
            damp: 0.0,
            cloud_base: 1_500.0,
        }
    }

    fn metres(cell: WorldCell) -> [f32; 2] {
        [cell.x as f32 * 2.0, cell.y as f32 * 2.0]
    }

    /// The mean of `field` over the cells of `grid` within `far` metres of
    /// `(x, z)`.
    fn mean(grid: &Grid, field: &[f32], [x, z]: [f32; 2], far: f32) -> f32 {
        let near = (0..CELLS).filter(|&i| {
            let [a, b] = metres(grid.cell(i % SIDE, i / SIDE));
            (a - x).hypot(b - z) < far
        });
        let (sum, count) = near.fold((0.0, 0), |(sum, n), i| (sum + field[i], n + 1));
        sum / count as f32
    }

    /// Fog runs down a hill, away from its top on every side, and lies deepest
    /// at its foot.
    #[test]
    fn fog_runs_off_a_hill_and_pools_below_it() {
        let hill = |cell: WorldCell, _| {
            let [x, z] = metres(cell);
            200.0 * (1.0 - smooth(100.0, 900.0, x.hypot(z)))
        };
        let mut grid = Grid::new(GRIDS[0], HERE, &hill);
        grid.fog.fill(20.0);
        for _ in 0..240 {
            grid.run_the_fog(0.5, &foggy(0.0));
        }
        let top = mean(&grid, &grid.fog, [0.0, 0.0], 200.0);
        let foot = mean(&grid, &grid.fog, [1_000.0, 0.0], 150.0);
        assert!(foot > 1.5 * top, "{foot} at the foot, {top} on top");
        for side in [-1.0, 1.0] {
            let run: Vec<f32> = (0..CELLS).map(|i| grid.run_at(i)[0]).collect();
            let run = mean(&grid, &run, [side * 500.0, 0.0], 100.0) * side;
            assert!(run > 0.5, "{run} m/s down the slope");
        }
    }

    /// What runs out of one cell is in the next: only forming and thinning
    /// change how much there is.
    #[test]
    fn running_fog_is_neither_made_nor_lost() {
        let slope = |cell: WorldCell, _| (metres(cell)[0] * 0.01).sin() * 30.0 + 100.0;
        let mut grid = Grid::new(GRIDS[0], HERE, &slope);
        for (i, fog) in grid.fog.iter_mut().enumerate() {
            *fog = 10.0 + (i % 7) as f32;
        }
        let whole = |grid: &Grid| grid.fog.iter().map(|&deep| f64::from(deep)).sum::<f64>();
        let before = whole(&grid);
        let still = Breath {
            fog: 0.0,
            ..foggy(0.0)
        };
        for _ in 0..40 {
            grid.run_the_fog(0.25, &still);
        }
        // Ten seconds of burning off, and no more.
        let left = whole(&grid) / before;
        assert!(
            (left - f64::from((-10.0 / FOG_BURNS_OFF).exp())).abs() < 0.01,
            "{left}"
        );
        for _ in 0..400 {
            grid.run_the_fog(0.5, &still);
        }
        assert_eq!(whole(&grid), 0.0, "it burns off");
    }

    /// The wind parts round a mountain, is still behind it, and turns there;
    /// the mountain has cloud on it, and more of it downwind than up.
    #[test]
    fn the_wind_parts_round_a_mountain_and_carries_its_cloud() {
        let peak = |cell: WorldCell, _| {
            let [x, z] = metres(cell);
            3_500.0 * (1.0 - smooth(0.0, 2_500.0, x.hypot(z))) + 100.0
        };
        let breath = Breath {
            damp: 1.0,
            ..foggy(8.0)
        };
        let mut grid = Grid::new(GRIDS[1], HERE, &peak);
        for (wind, blows) in grid.wind.iter_mut().zip(breath.wind) {
            wind.fill(blows);
        }
        for _ in 0..200 {
            grid.time += 8.0;
            grid.blow(8.0, &breath, 1_500.0);
        }
        let at = |field: &[f32], x: f32, z: f32| mean(&grid, field, [x, z], 700.0);
        let ahead = at(&grid.wind[0], -10_000.0, 0.0);
        assert!((ahead - 8.0).abs() < 1.5, "{ahead}");
        let on = at(&grid.wind[0], 0.0, 0.0);
        assert!(on < 0.4 * ahead, "{on} on the mountain");
        let beside = at(&grid.wind[0], 0.0, 3_500.0);
        assert!(beside > ahead, "{beside} beside it");
        let turning = (0..CELLS)
            .filter(|&i| i % SIDE > SIDE / 2)
            .map(|i| grid.wind[1][i].abs())
            .fold(0.0, f32::max);
        assert!(turning > 1.0, "{turning}");
        assert!(at(&grid.cloud, 0.0, 0.0) > 0.1);
        let (up, down) = (
            at(&grid.cloud, -5_000.0, 0.0),
            at(&grid.cloud, 4_000.0, 0.0),
        );
        assert!(up < 0.01 && down > 0.02, "{up} upwind, {down} downwind");
    }

    /// The same air does the same, and what is in it stays where it is as the
    /// grid goes along with the party.
    #[test]
    fn the_grids_follow_the_party_and_keep_their_air() {
        let ground = |cell: WorldCell, _| (metres(cell)[1] * 0.004).cos() * 40.0 + 300.0;
        let breath = foggy(4.0);
        let start = || {
            let mut grid = Grid::new(GRIDS[0], HERE, &ground);
            grid.fog.fill(20.0);
            for _ in 0..60 {
                grid.run_the_fog(0.5, &breath);
            }
            grid
        };
        let (still, mut moved) = (start(), start());
        assert_eq!(still.fog, moved.fog);
        assert!(moved.follow(WorldCell::new(600, -300), &ground));
        assert_ne!(still.corner, moved.corner);
        let by = [0, 1].map(|i| (moved.corner[i] - still.corner[i]) as isize);
        let mut same = 0;
        for i in 0..CELLS {
            let (x, z) = ((i % SIDE) as isize + by[0], (i / SIDE) as isize + by[1]);
            let inside = |v: isize| (0..SIDE as isize).contains(&v);
            if inside(x) && inside(z) {
                let was = at(x as usize, z as usize);
                assert_eq!(moved.fog[i], still.fog[was]);
                assert_eq!(moved.ground[i], still.ground[was]);
                same += 1;
            }
        }
        assert!(same > CELLS / 2);
        // Farther than it is wide, it begins again.
        assert!(!moved.follow(WorldCell::new(900_000, 0), &ground));
    }

    /// Fog lies on the grids at once, and the lowlands are the land's low
    /// part, whatever stands on it.
    #[test]
    fn new_air_is_settled() {
        let ground = |cell: WorldCell, _| if cell.x > 0 { 4_000.0 } else { 600.0 };
        let mut air = Air::new(HERE, &foggy(5.0), &ground);
        assert_eq!(air.lowland, 600.0);
        for grid in &air.grids {
            assert!(mean(grid, &grid.fog, [0.0, 0.0], 1e9) > 8.0);
        }
        air.advance(0.1, WorldCell::new(40, 0), &foggy(5.0), &ground);
        assert!(air
            .grids
            .iter()
            .all(|grid| grid.fog.iter().all(|deep| deep.is_finite())));
    }
}
