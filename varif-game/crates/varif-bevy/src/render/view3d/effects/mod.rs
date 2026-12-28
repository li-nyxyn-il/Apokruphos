//! Effects and composite (Pixel Vista roadmap step 48, spec §1.2 steps 3
//! and 4, §3.1, §4.2, D12, D13 and D19).
//!
//! - **EFFECTS pass.** Low fog, up to four fires and up to three
//!   chimney smokes (step 61), each a world-space
//!   volume marched along the pixel's ray and cut off at the surface depth,
//!   drawn premultiplied and HDR into the EFFECTS target. The fires are the
//!   campfire and the nearest torches ([`super::local_lights`]). The fog
//!   lies round the party, in foggy weather alone ([`low_fog`]).
//! - **Composite.** After the outline pass: the sky dome where
//!   ID is 0 (the lighting key's two sky colours in bands, 2 × 2 ordered
//!   dither anchored to the dome (D13), then the moon by its phase, the stars
//!   ([`super::star_pass`] draws them), or the sun and its corona, then the
//!   cloud deck ([`super::clouds`]) in front of them all), 4 undithered haze
//!   bands on surfaces, and the EFFECTS target over that. The result stays
//!   HDR: Bevy's bloom and tone curve run after it ([`super::lighting`]).
//! - **Colours.** The sky, the air, the moon and the stars take the lighting
//!   file's ([`super::lighting::LightingState`]), which may be off the
//!   palette (D19 as revised on 15 Dec). Fire is the "Torchlight" ramp and
//!   the sun's corona the region's sun colour, both off the ramp table; the
//!   sun's disc is that colour turned most of the way to white.
//!
//! [`EffectsCpu`] runs both passes on the CPU, line for line with
//! `effects.wesl`, so they can be tested headless.

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::schedule::{Core3d, Core3dSystems};
use bevy::core_pipeline::FullscreenShader;
use bevy::ecs::system::SystemParam;
use bevy::post_process::bloom::bloom;
use bevy::prelude::*;
use bevy::render::extract_resource::ExtractResource;
use bevy::render::render_resource::binding_types::{texture_2d, uniform_buffer};
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, CachedRenderPipelineId,
    Canonical, ColorTargetState, ColorWrites, FragmentState, LoadOp, Operations, PipelineCache,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor,
    ShaderStages, ShaderType, Specializer, SpecializerKey, StoreOp, TextureFormat,
    TextureSampleType, UniformBuffer, Variants,
};
use bevy::render::renderer::{RenderContext, ViewQuery};
use bevy::render::view::{ExtractedView, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use std::path::{Path, PathBuf};
use varif_core::{MoonFace, SkyState, Weather, WorldCell};

use super::clouds::{cloud_level, cloud_reach, cloud_tones, Clouds, CLOUD_FADE, CLOUD_THIN};
use super::far::{level_reach, FAR_LEVELS};
use super::ground::{cell_position, GroundOrigin, TerrainStream, ViewFocus};
use super::id_pass::PixelVistaSurfacePass;
use super::lighting::{linear, LightingDebug, LightingKeys, LightingState, MoonShown};
use super::local_lights::{light_tick, LocalLights};
use super::params::{GroundView, PassInputs, ViewHolders};
use super::post::SurfacePostSet;
use super::rig::{feet_height, feet_position};
use super::sky_light::SkyLight;
use super::small_life::{smoke_lean, town_chimneys, Chimney, CHIMNEY_LIFT, MAX_SMOKES};
use super::surface::{SurfaceLighting, TERRAIN_TEXELS_PER_METRE};
use super::talk::Looking;
use super::targets::EFFECTS_FORMAT;
use super::terrain::STEP_HEIGHT;
use crate::render::palette::Palette;
use crate::settings::Settings;

mod cpu;
mod passes;
mod scene;
pub use cpu::*;
pub(crate) use passes::*;
pub(crate) use scene::*;

/// Embedded path for the effects and composite shader.
pub const EFFECTS_SHADER_PATH: &str = "varif_bevy/view3d/effects.wesl";

/// The effects and composite shader source.
pub const EFFECTS_SHADER_SOURCE: &str = include_str!("../effects.wesl");

/// Where the zenith colour is reached, in degrees of elevation. PLACEHOLDER.
pub const SKY_TOP_DEGREES: f32 = 60.0;
/// Bands from the zenith's colour to the horizon's, dithered 2 × 2 between
/// neighbours. PLACEHOLDER.
pub const SKY_LEVELS: f32 = 16.0;
/// The sun disc's angular radius, in degrees. PLACEHOLDER (larger than the
/// real sun's, so it reads at 640 px).
pub const SUN_RADIUS_DEGREES: f32 = 0.9;
/// How far each side of that its edge softens, in degrees: a pixel and a half,
/// so that it doesn't crawl as the view turns.
pub const SUN_LIMB_DEGREES: f32 = 0.15;
/// The disc's brightness, where 1 is a white surface's: the tone curve takes
/// it to white, and it blooms. Only the picture of the sun has it, not the
/// light the sun gives. PLACEHOLDER.
pub const SUN_BRIGHTNESS: f32 = 16.0;
/// How far the disc turns from the region's sun colour to white. PLACEHOLDER.
pub const SUN_WHITE: f32 = 0.7;
/// How far the corona reaches from the sun's middle, in degrees, how bright it
/// is at the disc's edge, and how fast it falls off in each of the disc's radii
/// out from there. It is smooth, not posterised, and off the palette (Casimir,
/// 28 Dec 2026). PLACEHOLDERs.
pub const SUN_GLOW_DEGREES: f32 = 20.0;
pub const SUN_GLOW_STRENGTH: f32 = 2.0;
pub const SUN_GLOW_FALL: f32 = 0.35;
/// How far haze turns toward the sun colour looking into the sun.
pub const HAZE_SUN_TINT: f32 = 0.3;
/// How far fog turns toward the sun colour.
pub const FOG_SUN_TINT: f32 = 0.2;
/// The moon disc's angular radius, in degrees: about 34 pixels across, as in
/// Iyve's proof. PLACEHOLDER.
pub const MOON_RADIUS_DEGREES: f32 = 1.75;
/// How far the moon's halo reaches from its middle, in degrees. PLACEHOLDER.
pub const MOON_GLOW_DEGREES: f32 = 4.0;
/// How softly the halo follows the shape of the moon's lit part, in the disc's
/// radii, and how many chords that part is summed over. PLACEHOLDER.
pub const MOON_GLOW_SOFTNESS: f32 = 0.35;
pub const MOON_GLOW_CHORDS: u32 = 8;
/// Where each of the moon's lit colours gives way to the next, by how much
/// the sun lights it: 0 at the edge of the dark to 1 facing the sun. Taken
/// from Iyve's proof. PLACEHOLDERs.
pub const MOON_STEPS: [f32; 3] = [0.55, 0.3, 0.1];
/// Effect alpha, but for the fog's, is posterised to this many steps (spec §1.2, Proposed).
pub const ALPHA_STEPS: f32 = 6.0;
/// Samples along a ray through each volume.
pub const MARCH_STEPS: u32 = 8;
/// Fire noise cells per metre, anchored to the fire.
pub const FIRE_GRID: f32 = 10.0;
/// How much brighter than its ramp colour the hottest fire glows (HDR).
pub const FIRE_GLOW: f32 = 2.0;
pub const FIRE_DENSITY: f32 = 6.0;
/// The haze bands' near edges, in metres, in clear weather (spec §4.2:
/// 8, 25, 80 and 200 km, PLACEHOLDER); other weather takes
/// [`super::sky_light::haze_bands`].
pub const HAZE_BANDS: [f32; 4] = [8_000.0, 25_000.0, 80_000.0, 200_000.0];
/// How much each haze band veils a surface. PLACEHOLDER.
pub const HAZE_AMOUNTS: [f32; 4] = [0.2, 0.4, 0.6, 0.8];
/// Where the haze bands begin when the render distance is set short, as
/// shares of it, unless the weather's begin nearer. PLACEHOLDER.
pub const SHORT_HAZE_BANDS: [f32; 4] = [0.45, 0.6, 0.75, 0.9];
/// How much each then veils: the last all of it, in the colour of the sky at
/// the horizon, so the ground's cut edge does not show. PLACEHOLDER.
pub const SHORT_HAZE_AMOUNTS: [f32; 4] = [0.25, 0.5, 0.75, 1.0];
/// The most flames drawn at once: the campfire's, then the nearest torches'.
pub const MAX_FIRES: usize = 4;

/// How high chimney smoke rises before it is gone, in metres. PLACEHOLDER.
pub const SMOKE_HEIGHT: f32 = 12.0;
/// The plume's radius at the chimney, in metres. PLACEHOLDER.
pub const SMOKE_RADIUS: f32 = 0.3;
/// How much wider it grows for each metre it rises. PLACEHOLDER.
pub const SMOKE_SPREAD: f32 = 0.12;
/// Puff cells a metre. PLACEHOLDER.
pub const SMOKE_GRID: f32 = 3.0;
/// How far the puffs rise each 12 fps step, in metres (1.2 m/s). PLACEHOLDER.
pub const SMOKE_RISE_PER_STEP: f32 = 0.1;
pub const SMOKE_DENSITY: f32 = 1.5;
/// Smoke's colour as a share of the fog's. PLACEHOLDER.
pub const SMOKE_SHADE: f32 = 0.6;

/// The haze's edges and amounts with `far_levels` of far terrain drawn: the
/// weather's own `bands` when that is all of them, or else drawn in to hide
/// where the ground ends.
pub fn haze_to(bands: [f32; 4], far_levels: u32) -> ([f32; 4], [f32; 4]) {
    if far_levels >= FAR_LEVELS {
        return (bands, HAZE_AMOUNTS);
    }
    let reach = level_reach(far_levels);
    let drawn_in = std::array::from_fn(|i| bands[i].min(reach * SHORT_HAZE_BANDS[i]));
    (drawn_in, SHORT_HAZE_AMOUNTS)
}

const NO_SURFACE: f32 = 1e9;

/// The effects set down in the 3D view. The flames come from the lights
/// ([`super::local_lights`]).
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct EffectsScene {
    /// Chimneys, smoking at meal hours (step 61). PLACEHOLDER:
    /// [`town_chimneys`](super::small_life::town_chimneys).
    pub chimneys: Vec<Chimney>,
}

/// Low fog, lying round the party while the hour's weather is fog: how far it
/// reaches each way, how far below and above their feet, in metres, and its
/// density per metre at the bottom, thinning to nothing at the top. It reaches
/// far enough that its own edge is lost in it. PLACEHOLDER numbers.
pub const LOW_FOG_REACH: f32 = 160.0;
pub const LOW_FOG_BELOW: f32 = 4.0;
pub const LOW_FOG_ABOVE: f32 = 6.0;
pub const LOW_FOG_DENSITY: f32 = 0.03;

/// The low fog round a party whose feet are at `feet`: its low corner, high
/// corner and floor density. `None` in any weather but fog.
pub fn low_fog(weather: Option<Weather>, feet: Vec3) -> Option<(Vec3, Vec3, f32)> {
    let reach = |up: f32| Vec3::new(LOW_FOG_REACH, up, LOW_FOG_REACH);
    weather.filter(|w| w.sky == SkyState::Fog).map(|_| {
        let (lo, hi) = (feet - reach(LOW_FOG_BELOW), feet + reach(LOW_FOG_ABOVE));
        (lo, hi, LOW_FOG_DENSITY)
    })
}

/// The ramp table rows effects read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectRows {
    pub torch: u32,
    /// The region's sun colour: its ramp row and its step on that ramp.
    pub sun: u32,
    pub sun_step: u32,
}

/// The ramp of the sun's colour where the region names none.
pub const SUN_RAMP: &str = "Gold / bronze";
pub const FIRE_RAMP: &str = "Torchlight";

impl EffectRows {
    pub fn new(palette: &Palette) -> EffectRows {
        let row = |name: &str| {
            palette
                .ramps
                .ramps
                .iter()
                .position(|ramp| ramp.name == name)
                .unwrap_or_else(|| panic!("the palette has the {name} ramp")) as u32
        };
        let gold = row(SUN_RAMP);
        EffectRows {
            torch: row(FIRE_RAMP),
            sun: gold,
            sun_step: palette.ramps.ramps[gold as usize]
                .steps
                .len()
                .saturating_sub(1) as u32,
        }
    }

    /// These rows with the sun colour `name`, a palette colour, or as they
    /// are if the palette has no colour of that name.
    pub fn with_sun(self, palette: &Palette, name: &str) -> EffectRows {
        match super::sky_light::colour_on_ramp(palette, name) {
            Some((sun, sun_step)) => EffectRows {
                sun,
                sun_step,
                ..self
            },
            None => self,
        }
    }

    /// The sun colour's place along its ramp, 0 to 1.
    pub fn sun_pos(&self, palette: &Palette) -> f32 {
        let steps = palette.ramps.ramps[self.sun as usize].steps.len();
        if steps <= 1 {
            0.0
        } else {
            self.sun_step as f32 / (steps - 1) as f32
        }
    }
}

/// Everything the effects passes need but the camera, in the view's
/// floating-origin metres. Rebuilt every frame and sent to the render world.
#[derive(Resource, ExtractResource, Clone, Debug, PartialEq)]
#[extract_app(bevy::render::RenderApp)]
pub struct EffectsFrame {
    pub sun_dir: Vec3,
    /// The fog bank's low corner, high corner and floor density.
    pub fog: Option<(Vec3, Vec3, f32)>,
    /// Each fire's base, radius and height.
    pub fires: Vec<(Vec3, f32, f32)>,
    /// Radians a dome dither cell spans: one canvas pixel.
    pub dome_cell: f32,
    pub time_step: u32,
    pub rows: EffectRows,
    /// The sun colour's place along its ramp ([`EffectRows::sun_pos`]).
    pub sun_pos: f32,
    /// The haze band edges in metres, by the weather's visibility (step 60)
    /// and the render distance ([`haze_to`]).
    pub haze_bands: [f32; 4],
    pub haze_amounts: [f32; 4],
    /// The tops of the chimneys smoking now (step 61).
    pub smokes: Vec<Vec3>,
    /// The colours of the sky and the air, and what shows in the sky.
    pub light: LightingState,
    /// The colours of the moon that is up.
    pub moon: MoonFace,
    /// How far the smoke drifts across for each metre up (step 61).
    pub smoke_lean: Vec3,
    /// The cloud deck, if the sky shows one (step H1).
    pub clouds: Option<CloudDeck>,
}

/// The cloud deck as the sky is drawn with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudDeck {
    /// Added to a texel from the view's origin, the deck's texel over it.
    pub overhead: IVec2,
    pub seed: u32,
    pub edges: Vec4,
    /// Its thin edge, lit body and dark middle, linear.
    pub tones: [Vec3; 3],
}

impl CloudDeck {
    /// `clouds` over a view placed from `origin`, in `light`.
    pub fn of(clouds: &Clouds, origin: GroundOrigin, light: &LightingState) -> Option<CloudDeck> {
        let deck = clouds.deck?;
        Some(CloudDeck {
            overhead: clouds.overhead(origin),
            seed: clouds.seed,
            edges: Clouds::edges(Some(deck)),
            tones: cloud_tones(&light.look, deck),
        })
    }
}

/// The uniform `effects.wesl` reads.
#[derive(Clone, Copy, Debug, ShaderType)]
pub struct EffectsUniform {
    pub view_from_clip: Mat4,
    pub world_from_view: Mat4,
    pub sun_dir: Vec4,
    pub fog_min: Vec4,
    pub fog_max: Vec4,
    pub fires: [Vec4; MAX_FIRES],
    pub fire_heights: Vec4,
    pub haze_bands: Vec4,
    pub haze_amounts: Vec4,
    pub dome_cell: f32,
    pub fire_count: u32,
    pub time_step: u32,
    pub torch_row: u32,
    pub sun_row: u32,
    pub sun_pos: f32,
    /// How much of the stars shows, 0 to 1.
    pub star_show: f32,
    /// xyz: a smoking chimney's top; w unused.
    pub smokes: [Vec4; MAX_SMOKES],
    /// xyz: the smoke's drift across a metre up; w: how high it rises.
    pub smoke_lean: Vec4,
    pub sky_zenith: Vec4,
    pub sky_horizon: Vec4,
    /// w: how much of the sun shows.
    pub fog_colour: Vec4,
    /// xyz: toward the moon; w: how much of its disc shows.
    pub moon_dir: Vec4,
    /// Its lit colours, from the brightest to the edge of the dark.
    pub moon_face: [Vec4; 4],
    pub moon_shadow: Vec4,
    /// w: the halo's strength at the edge of a full moon.
    pub moon_halo: Vec4,
    /// w: 1 when the moon has a rim.
    pub moon_rim: Vec4,
    /// xy: added to a texel from the view's origin, the cloud deck's texel
    /// over it; z: the deck's seed.
    pub cloud_at: IVec4,
    /// xyz: where the deck's tones begin; w: 1 when there is one.
    pub cloud_edges: Vec4,
    pub cloud_tones: [Vec4; 3],
    pub smoke_count: u32,
}

impl EffectsUniform {
    pub fn new(frame: &EffectsFrame, view_from_clip: Mat4, world_from_view: Mat4) -> Self {
        let (fog_min, fog_max) = match frame.fog {
            Some((lo, hi, density)) => (lo.extend(density), hi.extend(1.0)),
            None => (Vec4::ZERO, Vec4::ZERO),
        };
        let mut smokes = [Vec4::ZERO; MAX_SMOKES];
        for (slot, top) in smokes.iter_mut().zip(&frame.smokes) {
            *slot = top.extend(1.0);
        }
        let mut fires = [Vec4::ZERO; MAX_FIRES];
        let mut heights = [0.0; MAX_FIRES];
        for (i, (base, radius, height)) in frame.fires.iter().take(MAX_FIRES).enumerate() {
            fires[i] = base.extend(*radius);
            heights[i] = *height;
        }
        let light = &frame.light;
        Self {
            view_from_clip,
            world_from_view,
            sun_dir: frame.sun_dir.extend(0.0),
            fog_min,
            fog_max,
            fires,
            fire_heights: Vec4::from_array(heights),
            haze_bands: Vec4::from_array(frame.haze_bands),
            haze_amounts: Vec4::from_array(frame.haze_amounts),
            dome_cell: frame.dome_cell,
            fire_count: frame.fires.len().min(MAX_FIRES) as u32,
            time_step: frame.time_step,
            torch_row: frame.rows.torch,
            sun_row: frame.rows.sun,
            sun_pos: frame.sun_pos,
            star_show: light.star_show,
            smokes,
            smoke_lean: frame.smoke_lean.extend(SMOKE_HEIGHT),
            sky_zenith: light.look.sky_zenith.extend(1.0),
            sky_horizon: light.look.sky_horizon.extend(1.0),
            fog_colour: light.look.fog.extend(light.sun_show),
            moon_dir: light.moon_dir.extend(light.moon_show),
            moon_face: frame.moon.face.map(|rgb| linear(rgb).extend(1.0)),
            moon_shadow: linear(frame.moon.shadow).extend(1.0),
            moon_halo: linear(frame.moon.halo).extend(frame.moon.halo_strength),
            moon_rim: frame
                .moon
                .rim
                .map_or(Vec4::ZERO, |rgb| linear(rgb).extend(1.0)),
            cloud_at: frame
                .clouds
                .map_or(IVec4::ZERO, |c| c.overhead.extend(c.seed as i32).extend(0)),
            cloud_edges: frame.clouds.map_or(Vec4::ZERO, |c| c.edges),
            cloud_tones: frame
                .clouds
                .map_or([Vec4::ZERO; 3], |c| c.tones.map(|tone| tone.extend(1.0))),
            smoke_count: frame.smokes.len().min(MAX_SMOKES) as u32,
        }
    }
}

#[cfg(test)]
mod tests;
