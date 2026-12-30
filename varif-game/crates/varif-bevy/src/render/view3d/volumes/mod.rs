//! Fog, clouds and rain as air with depth (Casimir, 30 Dec 2026).
//!
//! Drawn from the bottom up:
//!
//! 1. **The air.** [`air`] keeps how deep the fog lies and how the wind blows,
//!    over the real ground, and moves both on by their own physics. The
//!    weather's cloud cover is [`super::clouds`]'s.
//! 2. **The volume.** `volumes.wesl` marches a ray through it for every fourth
//!    pixel of the canvas ([`passes`]), and keeps in the VEIL target how much
//!    air is in the way, how much light reaches it, and how far off it is. It
//!    stops at the ground, so fog lies among hills and trees, and clouds are
//!    before one summit and behind the next.
//! 3. **The pixels.** The composite ([`super::effects`]) lays the VEIL target
//!    on the canvas's pixels, taking care of the edges of what stands in it.
//! 4. **The shading.** Only then is it given light and colour, in a few steps,
//!    like everything else on the canvas.
//!
//! The air moves by real time, whatever the clock does, and works on another
//! thread ([`AirWorks`]). In a capture it is waited for, so that every machine
//! draws the same.

use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::ShaderType;
use bevy::render::RenderApp;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{block_on, AsyncComputeTaskPool, Task};
use std::sync::Arc;
use varif_core::{SkyState, Weather, WorldCell, WorldGen};

use self::air::{ground_of, Air, Breath, SIDE};
use super::clouds::{cloud_noise, wind_metres, Clouds, Deck};
use super::ground::{Ground, GroundOrigin};
use super::lighting::LightingState;
use super::sky_light::SkyLight;
use super::strategy::StrategyView;
use super::surface::TERRAIN_TEXELS_PER_METRE;
use super::terrain::CELL_METRES;
use crate::game::clock::ClockHeld;
use crate::game::Mode;
use crate::render::camera::WorldCamera;

pub mod air;
pub mod noise;
mod passes;

/// Embedded path for the volumes shader.
pub const VOLUMES_SHADER_PATH: &str = "varif_bevy/view3d/volumes.wesl";

/// The volumes shader source.
pub const VOLUMES_SHADER_SOURCE: &str = include_str!("../volumes.wesl");

/// Seconds between two states of the air: about the canvas's 12 frames a
/// second.
const AIR_STEP: f32 = 1.0 / 12.0;
/// The most seconds made up for at once, after the air was slow to work out.
const AIR_AT_MOST: f32 = 0.5;

/// Layers of the air's maps: a grid's fog each, then the cloud and wind of the
/// two wide ones.
pub const MAP_LAYERS: usize = 5;

/// Texels along a side of the clouds' cover, and metres to one.
pub const COVER_SIDE: usize = 512;
pub const COVER_METRES: f32 = 128.0;
/// How far the view gets from the middle of the cover before it is worked out
/// afresh, in metres.
const COVER_REACH: f32 = 8_000.0;

/// How deep fog lies on level ground in foggy weather, in metres, and how
/// thick it is, by the metre. PLACEHOLDER.
pub const FOG_DEEP: f32 = 24.0;
pub const FOG_THICK: f32 = 0.022;

/// The slowest and the fastest wind the air has, in metres a second: even in a
/// calm there is some up there. PLACEHOLDER.
const WIND: [f64; 2] = [5.0, 14.0];

/// How far over the lowlands cloud begins on a mountain when the sky has none
/// of its own, in metres. PLACEHOLDER.
const SUMMIT_CLOUD_BASE: f32 = 1_500.0;

/// How deep the thickest cloud on a mountain is, up and down from its middle, in
/// each of the two wide grids, in metres. PLACEHOLDER.
pub const SUMMITS_DEEP: [f32; 2] = [320.0, 1_200.0];

/// The noise repeats after so many metres at most: what its shift is told in.
const NOISE_REPEATS: f64 = 8_192.0;

/// How ready the air is to leave cloud on a mountain. PLACEHOLDER.
fn damp(sky: SkyState) -> f32 {
    match sky {
        // Fog is still air, lying low: the summits stand clear over it.
        SkyState::Fog => 0.15,
        SkyState::Clear => 0.7,
        SkyState::Haze => 0.85,
        SkyState::Overcast | SkyState::Rain | SkyState::Storm | SkyState::Snow => 1.0,
    }
}

/// What `weather` gives the air.
pub fn breath(weather: Option<Weather>, deck: Option<Deck>) -> Breath {
    let Some(weather) = weather else {
        return Breath::default();
    };
    let [east, south] = wind_metres(Some(weather));
    let speed = east.hypot(south);
    let hurry = speed.clamp(WIND[0], WIND[1]) / speed;
    Breath {
        wind: [(east * hurry) as f32, (south * hurry) as f32],
        fog: if weather.sky == SkyState::Fog {
            FOG_DEEP
        } else {
            0.0
        },
        damp: damp(weather.sky),
        cloud_base: deck.map_or(SUMMIT_CLOUD_BASE, |deck| deck.base),
    }
}

/// Bytes on their way to a texture, and how often they have been filled: 0 is
/// not yet.
#[derive(Clone, Debug, Default)]
pub struct Sheet {
    pub filling: u32,
    pub bytes: Arc<Vec<u8>>,
}

impl Sheet {
    fn fill(&mut self, bytes: Vec<u8>) {
        self.filling += 1;
        self.bytes = Arc::new(bytes);
    }
}

/// The uniform `volumes.wesl` reads, whose fields are explained there.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct AirUniform {
    pub view_from_clip: Mat4,
    pub world_from_view: Mat4,
    pub grids: [Vec4; 3],
    pub grid_levels: Vec4,
    pub light: Vec4,
    pub fog: Vec4,
    pub cover_at: Vec4,
    pub cover: Vec4,
    pub deck: Vec4,
    pub rain: Vec4,
}

/// The air as it is drawn this frame, sent to the render world.
#[derive(Resource, ExtractResource, Clone, Debug, Default)]
#[extract_app(bevy::render::RenderApp)]
pub struct AirFrame {
    /// `None` when there is nothing in the air, or no world to look at. The
    /// camera's two matrices are the render world's to fill in.
    pub look: Option<AirUniform>,
    pub maps: Sheet,
    pub cover: Sheet,
    pub noise: Sheet,
}

/// Where a grid of the air lies, and what its heights are measured from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Lies {
    /// Its low corner, in world cells.
    corner: [i32; 2],
    /// How wide it is, in metres.
    wide: f32,
    rate: f32,
    level: f32,
}

/// The state of the air that is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Shown {
    grids: [Lies; 3],
    lowland: f32,
    /// The highest a mountain's cloud reaches, in metres above the sea.
    ceiling: f32,
    is_foggy: bool,
}

/// A state of the air just worked out, as the texture has it.
struct Worked {
    air: Box<Air>,
    shown: Shown,
    bytes: Vec<u8>,
}

/// The air, which is worked on in the background.
#[derive(Resource, Default)]
pub struct AirWorks {
    /// False where nothing is drawn, as in a test: there is no air to work out.
    pub is_drawn: bool,
    air: Option<Box<Air>>,
    job: Option<Task<Worked>>,
    shown: Option<Shown>,
    /// Seconds that have gone by for the view and not yet for the air.
    owed: f32,
    /// The billows' own time, in seconds.
    seconds: f64,
    /// The ground it is over: another world has other air.
    generation: u32,
    noise: Option<Task<Vec<u8>>>,
    /// The pattern of clouds the cover is of, and its middle on it, in metres.
    cover_for: Option<(u32, [f64; 2])>,
    cover: Option<Task<Vec<u8>>>,
    /// The middle of the cover that is drawn.
    cover_shown: [f64; 2],
}

impl AirWorks {
    /// How high the lowlands round here are, in metres above the sea: what the
    /// clouds' height is measured from.
    pub fn lowland(&self) -> Option<f32> {
        self.shown.map(|shown| shown.lowland)
    }

    /// How far the ground about the party is over that, in metres.
    pub fn party_above_lowland(&self) -> f32 {
        self.shown
            .map_or(0.0, |shown| (shown.grids[0].level - shown.lowland).max(0.0))
    }
}

/// `value` as a half-width float, as textures have them.
fn half(value: f32) -> [u8; 2] {
    let bits = value.to_bits();
    let sign = (bits >> 16 & 0x8000) as u16;
    let size = (bits >> 23 & 0xff) as i32 - 112;
    let half = match size {
        ..=0 => sign,
        31.. => sign | 0x7bff,
        _ => {
            let whole = ((size as u32) << 10) + (((bits & 0x7f_ffff) + 0x1000) >> 13);
            sign | whole.min(0x7bff) as u16
        }
    };
    half.to_le_bytes()
}

/// The air's maps as their texture has them.
fn sheet_of(air: &Air) -> (Shown, Vec<u8>) {
    let mut bytes = Vec::with_capacity(SIDE * SIDE * MAP_LAYERS * 8);
    let mut shown = Shown {
        lowland: air.lowland,
        ..default()
    };
    for (lies, grid) in shown.grids.iter_mut().zip(&air.grids) {
        // Heights are kept from the middle's, where they must be finest.
        let level = grid.ground[(SIDE / 2) * SIDE + SIDE / 2].round();
        *lies = Lies {
            corner: grid.corner.map(|c| c << grid.lod),
            wide: grid.metres() * SIDE as f32,
            rate: grid.rate(),
            level,
        };
        for i in 0..SIDE * SIDE {
            let [run_x, run_z] = grid.run_at(i);
            for value in [grid.ground[i] - level, grid.fog[i], run_x, run_z] {
                bytes.extend(half(value));
            }
            shown.is_foggy |= grid.fog[i] > 0.0;
        }
    }
    for ((lies, grid), deep) in shown.grids.iter().zip(&air.grids).skip(1).zip(SUMMITS_DEEP) {
        for i in 0..SIDE * SIDE {
            let [cloud, height] = grid.cloud_at(i);
            if cloud > 0.01 {
                shown.ceiling = shown.ceiling.max(height + deep * (0.2 + 0.8 * cloud));
            }
            let [east, south] = grid.cloud_wind(i);
            for value in [cloud, height - lies.level, east, south] {
                bytes.extend(half(value));
            }
        }
    }
    (shown, bytes)
}

/// The cover of clouds of pattern `seed` about `middle`, in metres on it.
fn cover_of(seed: u32, middle: [f64; 2]) -> Vec<u8> {
    let texel = |metres: f64| (metres * f64::from(TERRAIN_TEXELS_PER_METRE)).round() as i32;
    let step = (COVER_METRES * TERRAIN_TEXELS_PER_METRE) as i32;
    let corner = middle.map(|m| texel(m) - step * COVER_SIDE as i32 / 2 + step / 2);
    (0..COVER_SIDE * COVER_SIDE)
        .flat_map(|i| {
            let (x, z) = ((i % COVER_SIDE) as i32, (i / COVER_SIDE) as i32);
            half(cloud_noise(
                IVec2::new(corner[0] + x * step, corner[1] + z * step),
                seed,
            ))
        })
        .collect()
}

/// Registers the air, and the pass that draws it.
pub(crate) fn build_volumes(app: &mut App) {
    app.insert_resource(AirWorks {
        is_drawn: app.get_sub_app(RenderApp).is_some(),
        ..default()
    })
    .init_resource::<AirFrame>()
    .add_plugins(ExtractResourcePlugin::<AirFrame>::default());
    passes::build_passes(app);
}

/// A finished job's work; with `wait`, once it is finished.
fn finished<T>(job: &mut Option<Task<T>>, wait: bool) -> Option<T> {
    let done = match job.as_mut() {
        Some(task) if wait => Some(block_on(task)),
        Some(task) => check_ready(task),
        None => None,
    };
    if done.is_some() {
        *job = None;
    }
    done
}

/// What the air is over and seen from.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct AirSetting<'w, 's> {
    ground: Option<Res<'w, Ground>>,
    origin: Option<Res<'w, GroundOrigin>>,
    sky: Option<Res<'w, SkyLight>>,
    clouds: Res<'w, Clouds>,
    light: Res<'w, LightingState>,
    mode: Option<Res<'w, State<Mode>>>,
    strategy: Option<Res<'w, StrategyView>>,
    cameras: Query<'w, 's, &'static Transform, With<WorldCamera>>,
    held: Option<Res<'w, ClockHeld>>,
}

/// Moves the air on, and fills [`AirFrame`]. The strategy map, the title
/// screen and the editor show none.
pub(crate) fn move_the_air(
    time: Res<Time>,
    setting: AirSetting,
    mut works: ResMut<AirWorks>,
    mut frame: ResMut<AirFrame>,
) {
    let hidden = !works.is_drawn
        || setting.strategy.is_some_and(|s| s.active)
        || (setting.mode).is_some_and(|m| matches!(m.get(), Mode::Title | Mode::Editor));
    let (Some(ground), Some(origin), Some(sky), Ok(camera), false) = (
        setting.ground,
        setting.origin,
        setting.sky,
        setting.cameras.single(),
        hidden,
    ) else {
        if frame.look.is_some() {
            frame.look = None;
        }
        return;
    };
    let works = &mut *works;
    let pool = AsyncComputeTaskPool::get();
    let wait = setting.held.is_some();
    let corner = origin.0.origin();
    let eye = camera.translation;
    let cells = |metres: f32| (metres / CELL_METRES).floor() as i32;
    let here = WorldCell::new(corner.x + cells(eye.x), corner.y + cells(eye.z));
    let breath = breath(sky.weather, setting.clouds.deck);

    if works.generation != ground.generation || works.noise.is_none() && frame.noise.filling == 0 {
        if frame.noise.filling == 0 {
            works.noise = Some(pool.spawn(async { noise::block() }));
        }
        (works.air, works.job, works.shown) = (None, None, None);
        works.generation = ground.generation;
    }
    if let Some(bytes) = finished(&mut works.noise, wait) {
        frame.noise.fill(bytes);
    }

    // The air itself.
    works.owed = (works.owed + time.delta_secs()).min(AIR_AT_MOST);
    works.seconds += time.delta_secs_f64();
    if let Some(worked) = finished(&mut works.job, wait) {
        frame.maps.fill(worked.bytes);
        works.shown = Some(worked.shown);
        works.air = Some(worked.air);
    }
    if works.job.is_none() && (works.owed >= AIR_STEP || works.air.is_none()) {
        let gen: Arc<WorldGen> = ground.gen.clone();
        let air = works.air.take();
        let seconds = std::mem::take(&mut works.owed);
        works.job = Some(pool.spawn(async move {
            let height = ground_of(&gen);
            let air = match air {
                Some(mut air) => {
                    air.advance(seconds, here, &breath, &height);
                    air
                }
                None => Box::new(Air::new(here, &breath, &height)),
            };
            let (shown, bytes) = sheet_of(&air);
            Worked { air, shown, bytes }
        }));
    }

    // The clouds' cover, over the place on their pattern that is overhead.
    let clouds = &setting.clouds;
    let over = |at: f32, corner: i32, drift: f64| {
        f64::from(corner) * f64::from(CELL_METRES) + f64::from(at) - drift
    };
    let overhead = [
        over(eye.x, corner.x, clouds.drift[0]),
        over(eye.z, corner.y, clouds.drift[1]),
    ];
    if let Some(bytes) = finished(&mut works.cover, wait) {
        frame.cover.fill(bytes);
        works.cover_shown = works.cover_for.map_or([0.0; 2], |(_, middle)| middle);
    }
    let is_far = works.cover_for.is_none_or(|(seed, middle)| {
        let off = (middle[0] - overhead[0]).hypot(middle[1] - overhead[1]);
        seed != clouds.seed && clouds.deck.is_some() || off > f64::from(COVER_REACH)
    });
    if works.cover.is_none() && is_far {
        // The billows are shifted along with it, so by whole blocks of them.
        let whole = |metres: f64| (metres / NOISE_REPEATS).round() * NOISE_REPEATS;
        let (seed, middle) = (clouds.seed, overhead.map(whole));
        works.cover_for = Some((seed, middle));
        works.cover = Some(pool.spawn(async move { cover_of(seed, middle) }));
    }
    frame.look = works.shown.map(|shown| {
        let metres = |cells: i32| cells as f32 * CELL_METRES;
        let around = |lies: Lies| {
            Vec4::new(
                metres(lies.corner[0] - corner.x),
                metres(lies.corner[1] - corner.y),
                1.0 / lies.wide,
                lies.rate,
            )
        };
        let [a, b, c] = shown.grids;
        let repeats =
            |cells: i32| (f64::from(cells) * f64::from(CELL_METRES)).rem_euclid(NOISE_REPEATS);
        let middle = works.cover_shown;
        let under = |cells: i32, drift: f64, middle: f64| {
            (f64::from(cells) * f64::from(CELL_METRES) - drift - middle) as f32
        };
        let deck = clouds.deck;
        let base = shown.lowland + breath.cloud_base;
        AirUniform {
            grids: [a, b, c].map(around),
            grid_levels: Vec4::new(a.level, b.level, c.level, 0.0),
            light: setting
                .light
                .toward
                .extend((works.seconds % 3_600.0) as f32),
            fog: Vec4::new(
                repeats(corner.x) as f32,
                0.0,
                repeats(corner.y) as f32,
                if shown.is_foggy { FOG_THICK } else { 0.0 },
            ),
            cover_at: Vec4::new(
                under(corner.x, clouds.drift[0], middle[0]),
                under(corner.y, clouds.drift[1], middle[1]),
                1.0 / (COVER_METRES * COVER_SIDE as f32),
                if deck.is_some() { 1.0 } else { 0.0 },
            ),
            cover: deck.map_or(Vec4::new(0.0, 1.0, 0.0, 0.006), |d| {
                Vec3::from_array(d.cover).extend(d.thick)
            }),
            deck: Vec4::new(
                base,
                deck.map_or(1_000.0, |d| d.depth),
                deck.map_or(0.0, |d| d.rains),
                breath.damp,
            ),
            rain: Vec4::new(
                breath.wind[0] / 11.0,
                breath.wind[1] / 11.0,
                ((works.seconds * 60.0) % (NOISE_REPEATS * 100.0)) as f32,
                shown.ceiling,
            ),
            ..default()
        }
    });
}

#[cfg(test)]
mod tests;
