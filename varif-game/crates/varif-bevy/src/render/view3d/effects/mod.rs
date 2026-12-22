//! Effects and composite (Pixel Vista roadmap step 48, spec §1.2 steps 3
//! and 4, §3.1, §4.2, D12, D13 and D19).
//!
//! - **EFFECTS pass.** One fog bank, up to four fires and up to three
//!   chimney smokes (step 61), each a world-space
//!   volume marched along the pixel's ray and cut off at the surface depth,
//!   drawn premultiplied and HDR into the EFFECTS target. Their places are a
//!   PLACEHOLDER ([`EffectsScene`]): a campfire and a fog bank set down near
//!   where the view starts, until camps, inns and weather put them there
//!   (steps 60 and 71).
//! - **Composite.** After the surface LUT + outline pass: the sky dome where
//!   ID is 0 (the mode's sky ramp in bands, 2 × 2 ordered dither anchored to
//!   the dome (D13), the sun disc and glow), 4 undithered distance-haze
//!   bands on surfaces, the EFFECTS target over that, and bloom from the HDR
//!   part of EFFECTS only, never from surfaces.
//! - **Ramp-bound colours (D19).** Every colour an effect adds is a ramp and
//!   a position, blended between two adjacent steps of the ramp table: the
//!   mode's sky ramp, "Atmospheric haze / distance" for haze and fog, "Gold /
//!   bronze" for the sun (PLACEHOLDER for the region's sun colour, step 59)
//!   and "Torchlight" for fire. HDR colours come back into range by their
//!   largest channel, so no blend ever makes a hue its endpoints lack.
//!
//! [`EffectsCpu`] runs both passes on the CPU, line for line with
//! `effects.wesl`, so the effect hue check ([`hue_check`]) and the
//! surfaces-in-palette check run headless.

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::schedule::{Core3d, Core3dSystems};
use bevy::core_pipeline::tonemapping::tonemapping;
use bevy::core_pipeline::FullscreenShader;
use bevy::ecs::system::SystemParam;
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
use varif_core::WorldCell;

use super::ground::{cell_position, TerrainStream, ViewFocus};
use super::id_pass::PixelVistaSurfacePass;
use super::params::{GroundView, PassInputs, ViewHolders};
use super::post::SurfacePostSet;
use super::rig::CameraRig;
use super::sky_light::{SkyLight, Star, MAX_STARS};
use super::small_life::{smoke_lean, town_chimneys, Chimney, CHIMNEY_LIFT, MAX_SMOKES};
use super::surface::SurfaceLighting;
use super::targets::EFFECTS_FORMAT;
use super::terrain::STEP_HEIGHT;
use crate::render::palette::{oklab, LightMode, Palette};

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
/// Bands between two sky-ramp steps, dithered 2 × 2 between neighbours.
pub const SKY_BANDS: f32 = 4.0;
/// The sun disc's angular radius, in degrees. PLACEHOLDER (larger than the
/// real sun's, so it reads at 640 px).
pub const SUN_RADIUS_DEGREES: f32 = 0.6;
/// How far the sun's glow reaches, in degrees. PLACEHOLDER.
pub const SUN_GLOW_DEGREES: f32 = 8.0;
pub const SUN_GLOW_STRENGTH: f32 = 0.6;
/// How far haze turns toward the sun colour looking into the sun.
pub const HAZE_SUN_TINT: f32 = 0.3;
/// How far fog turns toward the sun colour.
pub const FOG_SUN_TINT: f32 = 0.2;
/// Where along the haze ramp fog takes its colour.
pub const FOG_COLOUR_POS: f32 = 1.0;
/// Effect alpha is posterised to this many steps (spec §1.2, Proposed).
pub const ALPHA_STEPS: f32 = 6.0;
/// Samples along a ray through each volume.
pub const MARCH_STEPS: u32 = 8;
/// Fire noise cells per metre, anchored to the fire.
pub const FIRE_GRID: f32 = 10.0;
/// How much brighter than its ramp colour the hottest fire glows (HDR).
pub const FIRE_GLOW: f32 = 2.0;
pub const FIRE_DENSITY: f32 = 6.0;
/// Fire flicker steps a second, like stepped animation (spec §5.3).
pub const FIRE_STEPS_PER_SECOND: f32 = 12.0;
/// The haze bands' near edges, in metres, in clear weather (spec §4.2:
/// 8, 25, 80 and 200 km, PLACEHOLDER); other weather takes
/// [`super::sky_light::haze_bands`].
pub const HAZE_BANDS: [f32; 4] = [8_000.0, 25_000.0, 80_000.0, 200_000.0];
/// How much each haze band veils a surface. PLACEHOLDER.
pub const HAZE_AMOUNTS: [f32; 4] = [0.2, 0.4, 0.6, 0.8];
/// How strongly the HDR part of EFFECTS blooms. PLACEHOLDER.
pub const BLOOM_STRENGTH: f32 = 1.0;
/// The most fires drawn at once.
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
/// Where smoke sits on the haze ramp, between "Mid Ridge" and "Distance
/// Blue". PLACEHOLDER.
pub const SMOKE_COLOUR_POS: f32 = 0.4;

/// Where an Akstada's star sits on the gold ramp: "Star Gold".
pub const MAJOR_STAR_POS: f32 = 0.75;
/// Where a minor constellation's star sits on it: "Ornament Gold".
pub const MINOR_STAR_POS: f32 = 0.5;

/// A star's place on the gold ramp.
pub fn star_pos(star: &Star) -> f32 {
    if star.major {
        MAJOR_STAR_POS
    } else {
        MINOR_STAR_POS
    }
}

const NO_SURFACE: f32 = 1e9;

/// A fire on the ground, by its cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FireSpot {
    pub cell: WorldCell,
    pub radius: f32,
    pub height: f32,
    /// How far above the ground its base is, in metres.
    pub lift: f32,
}

/// A fog bank lying on the ground around a cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogBank {
    pub cell: WorldCell,
    /// Half its size east-west and north-south, in metres.
    pub half: Vec2,
    /// How high it reaches above the ground at its cell, in metres.
    pub height: f32,
    /// Density per metre at its floor, thinning to nothing at its top.
    pub density: f32,
}

/// The effects in the 3D view. PLACEHOLDER: [`placeholder_scene`] near the
/// view's start, until camps, inns and weather place them.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct EffectsScene {
    pub fires: Vec<FireSpot>,
    pub fog: Option<FogBank>,
    /// Torches, lit from dusk to dawn (step 59). PLACEHOLDER: [`town_torches`].
    pub torches: Vec<FireSpot>,
    /// Chimneys, smoking at meal hours (step 61). PLACEHOLDER:
    /// [`town_chimneys`](super::small_life::town_chimneys).
    pub chimneys: Vec<Chimney>,
}

/// Torches lit at once, at most: the fires' slots left by the campfire.
pub const MAX_TORCHES: usize = MAX_FIRES - 1;

/// How far from the view's start a torch is set, at most, in cells (600 m).
pub const TORCH_REACH: i32 = 300;

/// The torches near `start`: one 2 m up at each town site, the
/// [`MAX_TORCHES`] nearest within [`TORCH_REACH`]. PLACEHOLDER until the
/// town kit (step 63) gives doors and windows to light.
pub fn town_torches(gen: &varif_core::WorldGen, start: WorldCell) -> Vec<FireSpot> {
    let mut sites: Vec<(i64, WorldCell)> = gen
        .stamps
        .stamps
        .iter()
        .flat_map(|stamp| {
            stamp.sites.values().map(move |&(x, y)| {
                WorldCell::new(stamp.origin.x + x as i32, stamp.origin.y + y as i32)
            })
        })
        .map(|cell| {
            let (dx, dy) = (i64::from(cell.x - start.x), i64::from(cell.y - start.y));
            (dx * dx + dy * dy, cell)
        })
        .filter(|&(d2, _)| d2 <= i64::from(TORCH_REACH).pow(2))
        .collect();
    sites.sort_by_key(|&(d2, cell)| (d2, cell.x, cell.y));
    sites
        .into_iter()
        .take(MAX_TORCHES)
        .map(|(_, cell)| FireSpot {
            cell,
            radius: 0.15,
            height: 0.5,
            lift: 2.0,
        })
        .collect()
}

/// The placeholder campfire and fog bank for a view starting at `start`:
/// the fire 6 m east and 8 m north, the fog 48 m north, 40 m across and 4 m
/// deep.
pub fn placeholder_scene(start: WorldCell) -> EffectsScene {
    EffectsScene {
        fires: vec![FireSpot {
            cell: WorldCell::new(start.x + 3, start.y - 4),
            radius: 0.5,
            height: 1.4,
            lift: 0.0,
        }],
        fog: Some(FogBank {
            cell: WorldCell::new(start.x, start.y - 24),
            half: Vec2::new(20.0, 20.0),
            height: 4.0,
            density: 0.15,
        }),
        torches: Vec::new(),
        chimneys: Vec::new(),
    }
}

/// The ramp table rows effects read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectRows {
    pub sky: u32,
    pub haze: u32,
    pub gold: u32,
    pub torch: u32,
    /// The region's sun colour: its ramp row and its step on that ramp.
    pub sun: u32,
    pub sun_step: u32,
}

/// The sky ramp of a palette mode (spec §4.2).
pub fn sky_ramp_name(mode: LightMode) -> &'static str {
    match mode {
        LightMode::Day => "Day sky blue",
        LightMode::Golden => "Autumn / sunset oranges",
        LightMode::Overcast => "Atmospheric haze / distance",
        LightMode::Night => "Night black / void",
    }
}

pub const HAZE_RAMP: &str = "Atmospheric haze / distance";
/// The sun glow's and the stars' ramp. The sun disc and the haze and fog
/// tint take the region's sun colour (step 59, [`EffectRows::with_sun`]).
pub const SUN_RAMP: &str = "Gold / bronze";
pub const FIRE_RAMP: &str = "Torchlight";

impl EffectRows {
    pub fn new(palette: &Palette, mode: LightMode) -> EffectRows {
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
            sky: row(sky_ramp_name(mode)),
            haze: row(HAZE_RAMP),
            gold,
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
    /// The night's stars (step 59); none by day.
    pub stars: Vec<Star>,
    /// The haze band edges in metres, by the weather's visibility (step 60).
    pub haze_bands: [f32; 4],
    /// The tops of the chimneys smoking now (step 61).
    pub smokes: Vec<Vec3>,
    /// How far the smoke drifts across for each metre up (step 61).
    pub smoke_lean: Vec3,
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
    pub sky_row: u32,
    pub haze_row: u32,
    pub gold_row: u32,
    pub torch_row: u32,
    pub bloom_strength: f32,
    pub sun_row: u32,
    pub sun_pos: f32,
    pub star_count: u32,
    /// xyz: a star's direction; w: its place on the gold ramp.
    pub stars: [Vec4; MAX_STARS],
    /// xyz: a smoking chimney's top; w unused.
    pub smokes: [Vec4; MAX_SMOKES],
    /// xyz: the smoke's drift across a metre up; w: how high it rises.
    pub smoke_lean: Vec4,
    pub smoke_count: u32,
}

impl EffectsUniform {
    pub fn new(frame: &EffectsFrame, view_from_clip: Mat4, world_from_view: Mat4) -> Self {
        let (fog_min, fog_max) = match frame.fog {
            Some((lo, hi, density)) => (lo.extend(density), hi.extend(1.0)),
            None => (Vec4::ZERO, Vec4::ZERO),
        };
        let mut stars = [Vec4::ZERO; MAX_STARS];
        for (slot, star) in stars.iter_mut().zip(&frame.stars) {
            *slot = star.dir.extend(star_pos(star));
        }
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
        Self {
            view_from_clip,
            world_from_view,
            sun_dir: frame.sun_dir.extend(0.0),
            fog_min,
            fog_max,
            fires,
            fire_heights: Vec4::from_array(heights),
            haze_bands: Vec4::from_array(frame.haze_bands),
            haze_amounts: Vec4::from_array(HAZE_AMOUNTS),
            dome_cell: frame.dome_cell,
            fire_count: frame.fires.len().min(MAX_FIRES) as u32,
            time_step: frame.time_step,
            sky_row: frame.rows.sky,
            haze_row: frame.rows.haze,
            gold_row: frame.rows.gold,
            torch_row: frame.rows.torch,
            bloom_strength: BLOOM_STRENGTH,
            sun_row: frame.rows.sun,
            sun_pos: frame.sun_pos,
            star_count: frame.stars.len().min(MAX_STARS) as u32,
            stars,
            smokes,
            smoke_lean: frame.smoke_lean.extend(SMOKE_HEIGHT),
            smoke_count: frame.smokes.len().min(MAX_SMOKES) as u32,
        }
    }
}

#[cfg(test)]
mod tests;
