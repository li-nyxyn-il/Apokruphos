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

/// Embedded path for the effects and composite shader.
pub const EFFECTS_SHADER_PATH: &str = "varif_bevy/view3d/effects.wesl";

/// The effects and composite shader source.
pub const EFFECTS_SHADER_SOURCE: &str = include_str!("effects.wesl");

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

// --- Main world ---------------------------------------------------------------

/// Sets down the placeholder effects when a new ground is built.
pub(crate) fn place_effects_scene(
    mut commands: Commands,
    ground: Option<Res<super::ground::Ground>>,
    focus: Option<Res<ViewFocus>>,
    world: Option<Res<crate::game::GameWorld>>,
    mut placed_for: Local<Option<u32>>,
) {
    let (Some(ground), Some(focus)) = (ground, focus) else {
        return;
    };
    if *placed_for == Some(ground.generation) {
        return;
    }
    *placed_for = Some(ground.generation);
    commands.insert_resource(EffectsScene {
        torches: town_torches(&ground.gen, focus.cell),
        chimneys: world.map_or_else(Vec::new, |world| {
            town_chimneys(&world.0, &ground.gen, focus.cell)
        }),
        ..placeholder_scene(focus.cell)
    });
}

/// The height of `cell`'s ground, in metres, if its chunk is loaded.
fn cell_height(stream: &TerrainStream, cell: WorldCell) -> Option<f32> {
    let chunk = stream.streamer.chunk(cell.chunk())?;
    let (x, y) = cell.in_chunk();
    Some(f32::from(chunk.height(x, y)) * STEP_HEIGHT)
}

/// What [`update_effects_frame`] sees the scene by: the light, the sky,
/// the camera and the clock.
#[derive(SystemParam)]
pub(crate) struct FrameSetting<'w> {
    lighting: Res<'w, SurfaceLighting>,
    sky: Option<Res<'w, SkyLight>>,
    rig: Res<'w, CameraRig>,
    time: Res<'w, Time>,
}

/// Builds this frame's [`EffectsFrame`]: the scene placed from the floating
/// origin on the loaded ground, the sun, and the fire's flicker step.
pub(crate) fn update_effects_frame(
    mut commands: Commands,
    scene: Option<Res<EffectsScene>>,
    ground: GroundView,
    setting: FrameSetting,
    holders: ViewHolders,
    frame: Option<ResMut<EffectsFrame>>,
    mut palette: Local<Option<Palette>>,
) {
    let GroundView { origin, stream, .. } = ground;
    let FrameSetting {
        lighting,
        sky,
        rig,
        time,
    } = setting;
    let strategy = holders.strategy;
    let palette = palette.get_or_insert_with(Palette::bundled);
    let in_strategy = strategy.is_some_and(|s| s.active);
    let (scene, origin) = match (scene, origin) {
        (Some(scene), Some(origin)) => (Some(scene), Some(*origin)),
        _ => (None, None),
    };
    let stream = stream.as_deref();
    let at = |cell: WorldCell| -> Option<Vec3> {
        let origin = origin?;
        let height = stream.and_then(|stream| cell_height(stream, cell))?;
        let mut p = cell_position(cell, 0.0, origin);
        p.y = height;
        Some(p)
    };
    let mut fires = Vec::new();
    let mut smokes = Vec::new();
    let mut fog = None;
    let torches_lit = sky.as_ref().is_some_and(|sky| sky.torches_lit);
    if !in_strategy {
        if let Some(scene) = &scene {
            let lit: &[FireSpot] = if torches_lit { &scene.torches } else { &[] };
            for fire in scene.fires.iter().chain(lit).take(MAX_FIRES) {
                if let Some(base) = at(fire.cell) {
                    fires.push((base + Vec3::Y * fire.lift, fire.radius, fire.height));
                }
            }
            if let Some(minute) = sky.as_ref().map(|sky| sky.time.minute) {
                for chimney in scene.chimneys.iter().filter(|c| c.smoking(minute)) {
                    if let Some(base) = at(chimney.cell) {
                        smokes.push(base + Vec3::Y * CHIMNEY_LIFT);
                    }
                }
            }
            if let Some(bank) = scene.fog {
                if let Some(floor) = at(bank.cell) {
                    let lo = floor - Vec3::new(bank.half.x, 1.0, bank.half.y);
                    let hi = floor + Vec3::new(bank.half.x, bank.height, bank.half.y);
                    fog = Some((lo, hi, bank.density));
                }
            }
        }
    }
    let rows = EffectRows::new(palette, lighting.mode);
    let rows = match &sky {
        Some(sky) => rows.with_sun(palette, &sky.sun_colour),
        None => rows,
    };
    let haze_bands = if in_strategy {
        [NO_SURFACE; 4]
    } else {
        sky.as_ref().map_or(HAZE_BANDS, |sky| sky.haze_bands)
    };
    let wanted = EffectsFrame {
        // The sun disc and haze follow the sun at the whole minute; the
        // surfaces' light steps (and is opposite the sun at night).
        sun_dir: sky
            .as_ref()
            .map_or(lighting.sun_dir, |sky| sky.sun_dir)
            .normalize_or(Vec3::Y),
        fog,
        fires,
        dome_cell: rig.fov_degrees().to_radians() / super::CANVAS_3D.x as f32,
        time_step: (time.elapsed_secs() * FIRE_STEPS_PER_SECOND) as u32,
        sun_pos: rows.sun_pos(palette),
        rows,
        stars: sky.as_ref().map_or_else(Vec::new, |sky| sky.stars.clone()),
        haze_bands,
        smokes,
        smoke_lean: smoke_lean(sky.as_ref().and_then(|sky| sky.weather)),
    };
    match frame {
        Some(mut frame) => {
            frame.set_if_neq(wanted);
        }
        None => commands.insert_resource(wanted),
    }
}

// --- Render world -------------------------------------------------------------

/// Registers the effects and composite passes (no-op in headless tests
/// without `RenderApp`).
pub(crate) fn build_effects_passes(app: &mut App) {
    app.world_mut()
        .resource_mut::<EmbeddedAssetRegistry>()
        .insert_asset(
            PathBuf::new(),
            Path::new(EFFECTS_SHADER_PATH),
            EFFECTS_SHADER_SOURCE.as_bytes(),
        );
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .add_systems(RenderStartup, init_effects_pipelines)
        .add_systems(
            Render,
            prepare_composite_pipelines.in_set(RenderSystems::Prepare),
        )
        .add_systems(
            Core3d,
            (effects_pass, composite_pass)
                .chain()
                .in_set(Core3dSystems::PostProcess)
                .after(SurfacePostSet)
                .before(tonemapping),
        );
}

#[derive(Resource)]
struct EffectsPipelines {
    effects_layout: BindGroupLayoutDescriptor,
    effects: CachedRenderPipelineId,
    composite_layout: BindGroupLayoutDescriptor,
    composite: Variants<RenderPipeline, CompositeSpecializer>,
}

struct CompositeSpecializer;

#[derive(Clone, Copy, PartialEq, Eq, Hash, SpecializerKey)]
struct CompositeKey {
    target_format: TextureFormat,
}

impl Specializer<RenderPipeline> for CompositeSpecializer {
    type Key = CompositeKey;

    fn specialize(
        &self,
        key: Self::Key,
        descriptor: &mut RenderPipelineDescriptor,
    ) -> Result<Canonical<Self::Key>, BevyError> {
        descriptor.fragment_mut()?.set_target(
            0,
            ColorTargetState {
                format: key.target_format,
                blend: None,
                write_mask: ColorWrites::ALL,
            },
        );
        Ok(key)
    }
}

#[derive(Component)]
struct CompositePipelineId(CachedRenderPipelineId);

fn fragment(shader: Handle<Shader>, entry: &'static str, format: TextureFormat) -> FragmentState {
    FragmentState {
        shader,
        entry_point: Some(entry.into()),
        targets: vec![Some(ColorTargetState {
            format,
            blend: None,
            write_mask: ColorWrites::ALL,
        })],
        ..default()
    }
}

fn init_effects_pipelines(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fullscreen_shader: Res<FullscreenShader>,
    pipeline_cache: Res<PipelineCache>,
) {
    let shader: Handle<Shader> = asset_server.load(format!("embedded://{EFFECTS_SHADER_PATH}"));
    let effects_layout = BindGroupLayoutDescriptor::new(
        "pixel_vista_effects_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                uniform_buffer::<EffectsUniform>(false),
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Depth),
            ),
        ),
    );
    let composite_layout = BindGroupLayoutDescriptor::new(
        "pixel_vista_composite_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                uniform_buffer::<EffectsUniform>(false),
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Depth),
                texture_2d(TextureSampleType::Uint),
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Float { filterable: false }),
            ),
        ),
    );
    let effects = pipeline_cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("pixel_vista_effects_pipeline".into()),
        layout: vec![effects_layout.clone()],
        vertex: fullscreen_shader.to_vertex_state(),
        fragment: Some(fragment(shader.clone(), "effects_fragment", EFFECTS_FORMAT)),
        ..default()
    });
    let composite = RenderPipelineDescriptor {
        label: Some("pixel_vista_composite_pipeline".into()),
        layout: vec![composite_layout.clone()],
        vertex: fullscreen_shader.to_vertex_state(),
        fragment: Some(fragment(
            shader,
            "composite_fragment",
            TextureFormat::Rgba8UnormSrgb,
        )),
        ..default()
    };
    commands.insert_resource(EffectsPipelines {
        effects_layout,
        effects,
        composite_layout,
        composite: Variants::new(CompositeSpecializer, composite),
    });
}

fn prepare_composite_pipelines(
    mut commands: Commands,
    pipeline_cache: Res<PipelineCache>,
    mut pipelines: ResMut<EffectsPipelines>,
    views: Query<(Entity, &ExtractedView), With<PixelVistaSurfacePass>>,
) -> Result<(), BevyError> {
    for (entity, view) in &views {
        let id = pipelines.composite.specialize(
            &pipeline_cache,
            CompositeKey {
                target_format: view.target_format,
            },
        )?;
        commands.entity(entity).insert(CompositePipelineId(id));
    }
    Ok(())
}

fn effects_pass(
    view: ViewQuery<(&ExtractedView, &ViewPrepassTextures), With<PixelVistaSurfacePass>>,
    pass: PassInputs,
    frame: Option<Res<EffectsFrame>>,
    pipelines: Option<Res<EffectsPipelines>>,
    mut ctx: RenderContext,
) {
    let PassInputs {
        targets,
        palette_gpu,
        gpu_images,
        pipeline_cache,
        render_queue,
    } = pass;
    let (extracted_view, prepass) = view.into_inner();
    let (Some(targets), Some(palette_gpu), Some(frame), Some(pipelines)) =
        (targets, palette_gpu, frame, pipelines)
    else {
        return;
    };
    let Some(pipeline) = pipeline_cache.get_render_pipeline(pipelines.effects) else {
        return;
    };
    let Some(depth) = prepass.depth_only_view() else {
        return;
    };
    let (Some(effects), Some(ramps)) = (
        gpu_images.get(&targets.effects),
        gpu_images.get(&palette_gpu.ramps),
    ) else {
        return;
    };
    let mut uniform = UniformBuffer::from(EffectsUniform::new(
        &frame,
        extracted_view.clip_from_view.inverse(),
        extracted_view.world_from_view.to_matrix(),
    ));
    uniform.write_buffer(ctx.render_device(), &render_queue);
    let Some(uniform) = uniform.binding() else {
        return;
    };
    let bind_group = ctx.render_device().create_bind_group(
        "pixel_vista_effects_bind_group",
        &pipeline_cache.get_bind_group_layout(&pipelines.effects_layout),
        &BindGroupEntries::sequential((uniform, &ramps.texture_view, depth)),
    );
    let mut pass = ctx
        .command_encoder()
        .begin_render_pass(&RenderPassDescriptor {
            label: Some("pixel_vista_effects_pass"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &effects.texture_view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Default::default()),
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &bind_group, &[]);
    pass.draw(0..3, 0..1);
}

fn composite_pass(
    view: ViewQuery<
        (
            &ExtractedView,
            &ViewTarget,
            &ViewPrepassTextures,
            &CompositePipelineId,
        ),
        With<PixelVistaSurfacePass>,
    >,
    pass: PassInputs,
    frame: Option<Res<EffectsFrame>>,
    pipelines: Option<Res<EffectsPipelines>>,
    mut ctx: RenderContext,
) {
    let PassInputs {
        targets,
        palette_gpu,
        gpu_images,
        pipeline_cache,
        render_queue,
    } = pass;
    let (extracted_view, view_target, prepass, pipeline_id) = view.into_inner();
    let (Some(targets), Some(palette_gpu), Some(frame), Some(pipelines)) =
        (targets, palette_gpu, frame, pipelines)
    else {
        return;
    };
    let Some(pipeline) = pipeline_cache.get_render_pipeline(pipeline_id.0) else {
        return;
    };
    let Some(depth) = prepass.depth_only_view() else {
        return;
    };
    let (Some(id), Some(effects), Some(ramps)) = (
        gpu_images.get(&targets.id),
        gpu_images.get(&targets.effects),
        gpu_images.get(&palette_gpu.ramps),
    ) else {
        return;
    };
    let mut uniform = UniformBuffer::from(EffectsUniform::new(
        &frame,
        extracted_view.clip_from_view.inverse(),
        extracted_view.world_from_view.to_matrix(),
    ));
    uniform.write_buffer(ctx.render_device(), &render_queue);
    let Some(uniform) = uniform.binding() else {
        return;
    };
    let post_process = view_target.post_process_write();
    let bind_group = ctx.render_device().create_bind_group(
        "pixel_vista_composite_bind_group",
        &pipeline_cache.get_bind_group_layout(&pipelines.composite_layout),
        &BindGroupEntries::sequential((
            uniform,
            &ramps.texture_view,
            depth,
            &id.texture_view,
            post_process.source,
            &effects.texture_view,
        )),
    );
    let mut pass = ctx
        .command_encoder()
        .begin_render_pass(&RenderPassDescriptor {
            label: Some("pixel_vista_composite_pass"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: post_process.destination,
                depth_slice: None,
                resolve_target: None,
                ops: Operations::default(),
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &bind_group, &[]);
    pass.draw(0..3, 0..1);
}

// --- CPU reference matching effects.wesl --------------------------------------

/// What an effect pixel was made from, for the hue check.
pub mod source {
    pub const SKY: u8 = 1;
    pub const HAZE: u8 = 2;
    pub const SUN: u8 = 4;
    pub const FIRE: u8 = 8;
    pub const STAR: u8 = 16;
    pub const SMOKE: u8 = 32;
}

/// A colour from 8-bit sRGB to linear.
pub fn srgb_to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A colour from linear to 8-bit sRGB.
pub fn linear_to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

fn hash_u32(mut v: u32) -> u32 {
    v ^= v >> 16;
    v = v.wrapping_mul(0x7feb_352d);
    v ^= v >> 15;
    v = v.wrapping_mul(0x846c_a68b);
    v ^= v >> 16;
    v
}

fn max3(c: Vec3) -> f32 {
    c.max_element()
}

fn fit_range(c: Vec3) -> Vec3 {
    c / max3(c).max(1.0)
}

fn posterise(a: f32) -> f32 {
    (a.clamp(0.0, 1.0) * ALPHA_STEPS).round() / ALPHA_STEPS
}

/// A ray through one pixel: from the camera, and how far along it the
/// surface is ([`NO_SURFACE`] for sky).
#[derive(Clone, Copy, Debug)]
pub struct PixelRay {
    pub origin: Vec3,
    pub dir: Vec3,
    pub surface: f32,
}

/// One frame's surface buffers after the LUT + outline pass, for the CPU
/// composite: sRGB pixels, ids and the depth (Bevy's reverse-Z NDC).
#[derive(Clone, Debug)]
pub struct CompositeInput {
    pub width: u32,
    pub height: u32,
    pub surface: Vec<[u8; 3]>,
    pub id: Vec<u16>,
    pub depth: Vec<f32>,
}

/// One composited pixel: its sRGB colour, whether any effect covered it,
/// and what it was made from ([`source`] bits).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompositePixel {
    pub rgb: [u8; 3],
    pub covered: bool,
    pub sources: u8,
}

/// `effects.wesl` on the CPU.
pub struct EffectsCpu {
    ramps: Vec<Vec<Vec3>>,
    uniform: EffectsUniform,
}

impl EffectsCpu {
    pub fn new(palette: &Palette, uniform: EffectsUniform) -> EffectsCpu {
        let ramps = palette
            .ramps
            .ramps
            .iter()
            .map(|ramp| {
                ramp.steps
                    .iter()
                    .map(|&i| {
                        let [r, g, b] = palette.swatches[usize::from(i)].rgb;
                        Vec3::new(srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b))
                    })
                    .collect()
            })
            .collect();
        EffectsCpu { ramps, uniform }
    }

    /// The colour at `pos` along ramp `row`, as `ramp_colour` in the shader.
    pub fn ramp_colour(&self, row: u32, pos: f32) -> Vec3 {
        let ramp = &self.ramps[row as usize];
        let steps = ramp.len().max(1);
        let x = pos.clamp(0.0, 1.0) * (steps - 1) as f32;
        let i = x.floor() as usize;
        let j = (i + 1).min(steps - 1);
        ramp[i].lerp(ramp[j], x - i as f32)
    }

    fn sun_colour(&self) -> Vec3 {
        self.ramp_colour(self.uniform.sun_row, self.uniform.sun_pos)
    }

    /// The place on the gold ramp of a star in dome `cell`, if there is one.
    fn star_at(&self, cell: IVec2) -> Option<f32> {
        let u = &self.uniform;
        u.stars[..(u.star_count as usize).min(MAX_STARS)]
            .iter()
            .find(|s| {
                let star = (Vec2::new(s.x.atan2(-s.z), s.y.clamp(-1.0, 1.0).asin()) / u.dome_cell)
                    .floor()
                    .as_ivec2();
                star == cell
            })
            .map(|s| s.w)
    }

    fn linear_distance(&self, ndc_depth: f32) -> f32 {
        if ndc_depth <= 1e-7 {
            return NO_SURFACE;
        }
        let v = self.uniform.view_from_clip * Vec4::new(0.0, 0.0, ndc_depth, 1.0);
        if v.w.abs() <= 1e-7 {
            return NO_SURFACE;
        }
        (-v.z / v.w).max(0.0)
    }

    /// The ray through pixel `(x, y)` of a `width × height` target.
    pub fn pixel_ray(&self, x: u32, y: u32, width: u32, height: u32, depth: f32) -> PixelRay {
        let uv = (Vec2::new(x as f32, y as f32) + 0.5) / Vec2::new(width as f32, height as f32);
        let ndc = Vec2::new(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
        let near = self.uniform.view_from_clip * Vec4::new(ndc.x, ndc.y, 1.0, 1.0);
        let view_dir = (near.truncate() / near.w).normalize();
        let dir = (self.uniform.world_from_view * view_dir.extend(0.0))
            .truncate()
            .normalize();
        let origin = self.uniform.world_from_view.w_axis.truncate();
        let z = self.linear_distance(depth);
        let surface = if z < NO_SURFACE {
            z / (-view_dir.z).max(1e-4)
        } else {
            NO_SURFACE
        };
        PixelRay {
            origin,
            dir,
            surface,
        }
    }

    fn box_span(ray: &PixelRay, lo: Vec3, hi: Vec3) -> (f32, f32) {
        let safe = Vec3::select(
            ray.dir.abs().cmplt(Vec3::splat(1e-6)),
            Vec3::splat(1e-6),
            ray.dir,
        );
        let inv = 1.0 / safe;
        let a = (lo - ray.origin) * inv;
        let b = (hi - ray.origin) * inv;
        let near = a.min(b);
        let far = a.max(b);
        (
            near.max_element().max(0.0),
            far.min_element().min(ray.surface),
        )
    }

    fn fog_over(&self, ray: &PixelRay) -> Vec4 {
        let u = &self.uniform;
        if u.fog_max.w < 0.5 {
            return Vec4::ZERO;
        }
        let (lo, hi) = (u.fog_min.truncate(), u.fog_max.truncate());
        let (t0, t1) = Self::box_span(ray, lo, hi);
        if t1 <= t0 {
            return Vec4::ZERO;
        }
        let dt = (t1 - t0) / MARCH_STEPS as f32;
        let mut depth = 0.0;
        for i in 0..MARCH_STEPS {
            let p = ray.origin + ray.dir * (t0 + (i as f32 + 0.5) * dt);
            let up = ((p.y - lo.y) / (hi.y - lo.y).max(1e-3)).clamp(0.0, 1.0);
            depth += u.fog_min.w * (1.0 - up) * dt;
        }
        let alpha = posterise(1.0 - (-depth).exp());
        let colour = self
            .ramp_colour(u.haze_row, FOG_COLOUR_POS)
            .lerp(self.sun_colour(), FOG_SUN_TINT);
        (colour * alpha).extend(alpha)
    }

    fn fire_noise(&self, cell: IVec3) -> f32 {
        let h = hash_u32(
            (cell.x as u32).wrapping_mul(73_856_093)
                ^ (cell.y as u32).wrapping_mul(19_349_663)
                ^ (cell.z as u32).wrapping_mul(83_492_791)
                ^ self.uniform.time_step.wrapping_mul(2_654_435_761),
        );
        (h & 1023) as f32 / 1023.0
    }

    fn fire_over(&self, ray: &PixelRay, k: usize) -> Vec4 {
        let u = &self.uniform;
        let base = u.fires[k].truncate();
        let radius = u.fires[k].w;
        let height = u.fire_heights[k];
        let half = Vec3::new(radius, height * 0.5, radius);
        let centre = base + Vec3::new(0.0, height * 0.5, 0.0);
        let o = (ray.origin - centre) / half;
        let d = ray.dir / half;
        let a = d.dot(d);
        let b = o.dot(d);
        let c = o.dot(o) - 1.0;
        let disc = b * b - a * c;
        if disc <= 0.0 {
            return Vec4::ZERO;
        }
        let root = disc.sqrt();
        let t0 = ((-b - root) / a).max(0.0);
        let t1 = ((-b + root) / a).min(ray.surface);
        if t1 <= t0 {
            return Vec4::ZERO;
        }
        let dt = (t1 - t0) / MARCH_STEPS as f32;
        let (mut glow, mut hottest) = (0.0_f32, 0.0_f32);
        for i in 0..MARCH_STEPS {
            let p = ray.origin + ray.dir * (t0 + (i as f32 + 0.5) * dt);
            let q = (p - centre) / half;
            let core = (1.0 - q.dot(q)).max(0.0) * (1.0 - 0.5 * (q.y * 0.5 + 0.5));
            let cell = ((p - base) * FIRE_GRID).floor().as_ivec3();
            let heat = (core * 1.6 - self.fire_noise(cell) * 0.6).max(0.0);
            glow += heat * dt;
            hottest = hottest.max(heat);
        }
        let alpha = posterise(1.0 - (-glow * FIRE_DENSITY).exp());
        if alpha <= 0.0 {
            return Vec4::ZERO;
        }
        let colour = self.ramp_colour(u.torch_row, hottest.clamp(0.0, 1.0));
        let intensity = 1.0 + FIRE_GLOW * hottest.clamp(0.0, 1.0);
        (colour * intensity * alpha).extend(alpha)
    }

    fn smoke_noise(&self, cell: IVec3, k: usize) -> f32 {
        let h = hash_u32(
            (cell.x as u32).wrapping_mul(73_856_093)
                ^ (cell.y as u32).wrapping_mul(19_349_663)
                ^ (cell.z as u32).wrapping_mul(83_492_791)
                ^ (k as u32).wrapping_mul(2_246_822_519),
        );
        (h & 1023) as f32 / 1023.0
    }

    fn smoke_over(&self, ray: &PixelRay, k: usize) -> Vec4 {
        let u = &self.uniform;
        let base = u.smokes[k].truncate();
        let lean = u.smoke_lean.truncate();
        let height = u.smoke_lean.w;
        let reach = SMOKE_RADIUS + SMOKE_SPREAD * height;
        let top = base + lean * height;
        let lo = Vec3::new(base.x.min(top.x) - reach, base.y, base.z.min(top.z) - reach);
        let hi = Vec3::new(
            base.x.max(top.x) + reach,
            base.y + height,
            base.z.max(top.z) + reach,
        );
        let (t0, t1) = Self::box_span(ray, lo, hi);
        if t1 <= t0 {
            return Vec4::ZERO;
        }
        let rise = u.time_step as f32 * SMOKE_RISE_PER_STEP;
        let dt = (t1 - t0) / MARCH_STEPS as f32;
        let mut depth = 0.0;
        for i in 0..MARCH_STEPS {
            let p = ray.origin + ray.dir * (t0 + (i as f32 + 0.5) * dt);
            let h = (p.y - base.y).clamp(0.0, height);
            let centre = base + lean * h;
            let across = Vec2::new(p.x - centre.x, p.z - centre.z);
            let r = SMOKE_RADIUS + SMOKE_SPREAD * h;
            let core = (1.0 - across.dot(across) / (r * r)).max(0.0) * (1.0 - h / height);
            let cell = (Vec3::new(across.x, h - rise, across.y) * SMOKE_GRID)
                .floor()
                .as_ivec3();
            depth += (core * 1.5 - self.smoke_noise(cell, k) * 0.7).max(0.0) * dt;
        }
        let alpha = posterise(1.0 - (-depth * SMOKE_DENSITY).exp());
        if alpha <= 0.0 {
            return Vec4::ZERO;
        }
        let colour = self
            .ramp_colour(u.haze_row, SMOKE_COLOUR_POS)
            .lerp(self.sun_colour(), FOG_SUN_TINT);
        (colour * alpha).extend(alpha)
    }

    /// One EFFECTS texel, premultiplied, with its [`source`] bits.
    pub fn effects_pixel(&self, ray: &PixelRay) -> (Vec4, u8) {
        let u = &self.uniform;
        let over = |front: Vec4, back: Vec4| front + back * (1.0 - front.w);
        let mut out = self.fog_over(ray);
        let mut sources = if out.w > 0.0 {
            source::HAZE | source::SUN
        } else {
            0
        };
        let fog_start = Self::box_span(ray, u.fog_min.truncate(), u.fog_max.truncate()).0;
        for (k, spot) in u.fires.iter().enumerate().take(u.fire_count as usize) {
            let fire = self.fire_over(ray, k);
            if fire.w <= 0.0 {
                continue;
            }
            sources |= source::FIRE;
            let to_fire = (spot.truncate() - ray.origin).dot(ray.dir);
            out = if to_fire < fog_start {
                over(fire, out)
            } else {
                over(out, fire)
            };
        }
        for (k, top) in u.smokes.iter().enumerate().take(u.smoke_count as usize) {
            let smoke = self.smoke_over(ray, k);
            if smoke.w <= 0.0 {
                continue;
            }
            sources |= source::SMOKE | source::HAZE | source::SUN;
            let to_smoke = (top.truncate() - ray.origin).dot(ray.dir);
            out = if to_smoke < fog_start {
                over(smoke, out)
            } else {
                over(out, smoke)
            };
        }
        (out, sources)
    }

    /// The sky along `dir`, with its [`source`] bits.
    pub fn sky(&self, dir: Vec3) -> (Vec3, u8) {
        let u = &self.uniform;
        let elevation = dir.y.clamp(-1.0, 1.0).asin();
        let azimuth = dir.x.atan2(-dir.z);
        let steps = self.ramps[u.sky_row as usize].len().max(1);
        let pos = 1.0 - (elevation / SKY_TOP_DEGREES.to_radians()).clamp(0.0, 1.0);
        let levels = SKY_BANDS * (steps - 1) as f32;
        let x = pos * levels;
        let cell = (Vec2::new(azimuth, elevation) / u.dome_cell)
            .floor()
            .as_ivec2();
        let bayer = [0.125, 0.625, 0.875, 0.375];
        let threshold = bayer[(cell.x & 1) as usize + 2 * (cell.y & 1) as usize];
        let level = x.floor() + if x.fract() > threshold { 1.0 } else { 0.0 };
        let mut colour = self.ramp_colour(u.sky_row, level.min(levels) / levels.max(1.0));
        let to_sun = dir.dot(u.sun_dir.truncate()).clamp(-1.0, 1.0).acos();
        if to_sun < SUN_RADIUS_DEGREES.to_radians() {
            return (self.sun_colour(), source::SUN);
        }
        if let Some(pos) = self.star_at(cell) {
            return (self.ramp_colour(u.gold_row, pos), source::STAR);
        }
        let mut sources = source::SKY;
        let glow_reach = SUN_GLOW_DEGREES.to_radians();
        if to_sun < glow_reach {
            let glow = posterise(1.0 - to_sun / glow_reach) * SUN_GLOW_STRENGTH;
            if glow > 0.0 {
                colour = colour.lerp(self.ramp_colour(u.gold_row, 0.75), glow);
                sources |= source::SUN;
            }
        }
        (colour, sources)
    }

    /// Haze over `surface` at `distance` along `dir`, with its [`source`]
    /// bits (0 when there is none).
    pub fn haze(&self, surface: Vec3, distance: f32, dir: Vec3) -> (Vec3, u8) {
        let u = &self.uniform;
        let band = u
            .haze_bands
            .to_array()
            .iter()
            .filter(|&&edge| distance >= edge)
            .count();
        if band == 0 {
            return (surface, 0);
        }
        let amount = u.haze_amounts[band - 1];
        let toward_sun = dir.dot(u.sun_dir.truncate()).max(0.0).powf(4.0) * HAZE_SUN_TINT;
        let tint = self
            .ramp_colour(u.haze_row, band as f32 / 4.0)
            .lerp(self.sun_colour(), toward_sun);
        let sources = source::HAZE | if toward_sun > 0.0 { source::SUN } else { 0 };
        (surface.lerp(tint, amount), sources)
    }

    fn bright(c: Vec4) -> Vec3 {
        let top = max3(c.truncate());
        if top <= 1.0 {
            Vec3::ZERO
        } else {
            c.truncate() * ((top - 1.0) / top)
        }
    }

    /// Both passes over a whole frame.
    pub fn composite(&self, input: &CompositeInput) -> Vec<CompositePixel> {
        let (w, h) = (input.width, input.height);
        let index = |x: i32, y: i32| {
            (y.clamp(0, h as i32 - 1) as u32 * w + x.clamp(0, w as i32 - 1) as u32) as usize
        };
        let rays: Vec<PixelRay> = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| self.pixel_ray(x, y, w, h, input.depth[(y * w + x) as usize]))
            .collect();
        let effects: Vec<(Vec4, u8)> = rays.iter().map(|ray| self.effects_pixel(ray)).collect();
        let taps: [(i32, i32, f32); 12] = [
            (1, 0, 0.16),
            (-1, 0, 0.16),
            (0, 1, 0.16),
            (0, -1, 0.16),
            (2, 2, 0.08),
            (-2, 2, 0.08),
            (2, -2, 0.08),
            (-2, -2, 0.08),
            (4, 0, 0.04),
            (-4, 0, 0.04),
            (0, 4, 0.04),
            (0, -4, 0.04),
        ];
        let mut out = Vec::with_capacity(rays.len());
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let i = index(x, y);
                let ray = &rays[i];
                let (fx, fx_sources) = effects[i];
                let mut sources = fx_sources;
                let surface_rgb = input.surface[i];
                let (base, base_sources) = if input.id[i] == 0 {
                    self.sky(ray.dir)
                } else {
                    let surface = Vec3::from_array(surface_rgb.map(srgb_to_linear));
                    self.haze(surface, ray.surface, ray.dir)
                };
                sources |= base_sources;
                let mut colour = base * (1.0 - fx.w) + fit_range(fx.truncate());
                let mut bloom = Self::bright(fx) * 0.2;
                for (dx, dy, weight) in taps {
                    let (tap, tap_sources) = effects[index(x + dx, y + dy)];
                    let b = Self::bright(tap);
                    if b != Vec3::ZERO {
                        sources |= tap_sources & source::FIRE;
                    }
                    bloom += b * weight;
                }
                colour = fit_range(colour + bloom * self.uniform.bloom_strength);
                let covered = sources != 0;
                let rgb = if covered {
                    colour.to_array().map(linear_to_srgb)
                } else {
                    surface_rgb
                };
                out.push(CompositePixel {
                    rgb,
                    covered,
                    sources,
                });
            }
        }
        out
    }
}

/// OKLab hue (radians) and chroma of an sRGB colour.
pub fn hue_chroma(rgb: [u8; 3]) -> (f64, f64) {
    let [_, a, b] = oklab(rgb);
    (b.atan2(a), a.hypot(b))
}

/// Below this OKLab chroma a colour is grey and has no hue to check.
pub const GREY_CHROMA: f64 = 0.03;

/// How far outside its endpoints' hues a blend may stray, in degrees (the
/// blend is linear in RGB, its hue is read in OKLab). PLACEHOLDER.
pub const HUE_TOLERANCE_DEGREES: f64 = 10.0;

/// The smallest arc of hues holding every hue in `hues`, as a start and a
/// width in radians, or `None` when there are none.
pub fn hue_arc(hues: &[f64]) -> Option<(f64, f64)> {
    use std::f64::consts::TAU;
    let mut sorted: Vec<f64> = hues.iter().map(|h| h.rem_euclid(TAU)).collect();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    if n == 0 {
        return None;
    }
    // The arc is everything but the widest gap between neighbouring hues.
    let (mut gap, mut after) = (sorted[0] + TAU - sorted[n - 1], 0);
    for i in 1..n {
        let g = sorted[i] - sorted[i - 1];
        if g > gap {
            gap = g;
            after = i;
        }
    }
    Some((sorted[after], TAU - gap))
}

/// The effect hue check (D19): every covered pixel's hue lies within the
/// arc of the hues it was blended from, its surface colour and the ramps
/// of the effects that touched it, give or take [`HUE_TOLERANCE_DEGREES`].
/// Greys pass. Returns the pixels that fail, by index.
pub fn hue_check(
    palette: &Palette,
    rows: EffectRows,
    input: &CompositeInput,
    output: &[CompositePixel],
) -> Vec<usize> {
    use std::f64::consts::TAU;
    let ramp_rgbs = |row: u32| -> Vec<[u8; 3]> {
        palette.ramps.ramps[row as usize]
            .steps
            .iter()
            .map(|&i| palette.swatches[usize::from(i)].rgb)
            .collect()
    };
    let tolerance = HUE_TOLERANCE_DEGREES.to_radians();
    let mut failing = Vec::new();
    for (i, pixel) in output.iter().enumerate() {
        if !pixel.covered {
            continue;
        }
        let (hue, chroma) = hue_chroma(pixel.rgb);
        if chroma < GREY_CHROMA {
            continue;
        }
        let mut endpoints: Vec<[u8; 3]> = Vec::new();
        if input.id[i] != 0 {
            endpoints.push(input.surface[i]);
        }
        for (bit, row) in [
            (source::SKY, rows.sky),
            (source::HAZE, rows.haze),
            (source::SUN, rows.gold),
            (source::SUN, rows.sun),
            (source::STAR, rows.gold),
            (source::FIRE, rows.torch),
        ] {
            if pixel.sources & bit != 0 {
                endpoints.extend(ramp_rgbs(row));
            }
        }
        let hues: Vec<f64> = endpoints
            .iter()
            .map(|&rgb| hue_chroma(rgb))
            .filter(|&(_, c)| c >= GREY_CHROMA)
            .map(|(h, _)| h)
            .collect();
        let inside = hue_arc(&hues).is_some_and(|(start, width)| {
            let from_start = (hue - start + tolerance).rem_euclid(TAU);
            from_start <= width + 2.0 * tolerance
        });
        // Endpoints that are all grey: a blend of greys is grey, so only a
        // pixel within reach of grey passes.
        if !inside && !(hues.is_empty() && chroma < GREY_CHROMA * 2.0) {
            failing.push(i);
        }
    }
    failing
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::camera::{CameraProjection, PerspectiveProjection};

    fn compile(entry: &str) -> String {
        use bevy::shader::{Shader, ShaderCache, ShaderCacheSource, ShaderImport};
        let mut cache: ShaderCache<String, ()> =
            ShaderCache::new((), |_, source, _| match source {
                ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
                ShaderCacheSource::SpirV(_) => Ok(String::new()),
            });
        let mut fullscreen = Shader::from_wesl(
            "struct FullscreenVertexOutput { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32>, }",
            "bevy_core_pipeline/fullscreen_vertex_shader.wesl",
        );
        fullscreen.import_path =
            ShaderImport::Custom("bevy_core_pipeline::fullscreen_vertex_shader".into());
        cache.set_shader(
            AssetId::from(bevy::asset::uuid::Uuid::from_u128(30)),
            fullscreen,
        );
        let id = AssetId::from(bevy::asset::uuid::Uuid::from_u128(31));
        cache.set_shader(
            id,
            Shader::from_wesl(EFFECTS_SHADER_SOURCE, EFFECTS_SHADER_PATH),
        );
        let wgsl = cache
            .get(0, id, &[])
            .expect("effects.wesl compiles through Bevy's WESL cache")
            .to_string();
        assert!(wgsl.contains(entry), "{entry} is in the shader");
        wgsl
    }

    #[test]
    fn effects_shader_compiles_with_both_entry_points() {
        compile("fn effects_fragment");
        let wgsl = compile("fn composite_fragment");
        // Validate the whole module as naga does for the GPU.
        let module = naga::front::wgsl::parse_str(&wgsl).expect("the WGSL parses");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default(),
        )
        .validate(&module)
        .expect("the shader module validates");
    }

    const W: u32 = 160;
    const H: u32 = 90;

    /// A camera 2 m up on flat ground at height 0, looking north and a
    /// little down, at 60° across `W` pixels, `yaw` degrees east of north.
    fn camera(yaw: f32) -> (Mat4, Mat4, PerspectiveProjection) {
        let projection = PerspectiveProjection {
            fov: 2.0 * ((30f32.to_radians().tan() * (H as f32 / W as f32)).atan()),
            aspect_ratio: W as f32 / H as f32,
            ..default()
        };
        let clip_from_view = projection.get_clip_from_view();
        let world_from_view = Transform::from_xyz(0.0, 2.0, 0.0)
            .with_rotation(Quat::from_euler(
                EulerRot::YXZ,
                -yaw.to_radians(),
                -4f32.to_radians(),
                0.0,
            ))
            .to_matrix();
        (clip_from_view, world_from_view, projection)
    }

    /// The test scene: flat "Grass Mid" ground (id 1) under the sky, a fire
    /// 6 m ahead, a fog bank 30 m ahead, and the sun low in front.
    fn scene(palette: &Palette, yaw: f32, far_ground: bool) -> (EffectsCpu, CompositeInput) {
        scene_with(palette, yaw, far_ground, |_| {})
    }

    /// [`scene`] with its frame changed by `edit` first.
    fn scene_with(
        palette: &Palette,
        yaw: f32,
        far_ground: bool,
        edit: impl FnOnce(&mut EffectsFrame),
    ) -> (EffectsCpu, CompositeInput) {
        let (clip_from_view, world_from_view, _) = camera(yaw);
        let mut frame = EffectsFrame {
            sun_dir: Vec3::new(0.2, 0.12, -1.0).normalize(),
            fog: Some((
                Vec3::new(-15.0, -1.0, -50.0),
                Vec3::new(15.0, 4.0, -25.0),
                0.15,
            )),
            fires: vec![(Vec3::new(0.5, 0.0, -6.0), 0.5, 1.4)],
            dome_cell: 60f32.to_radians() / W as f32,
            time_step: 7,
            rows: EffectRows::new(palette, LightMode::Day),
            sun_pos: 1.0,
            stars: Vec::new(),
            haze_bands: HAZE_BANDS,
            smokes: Vec::new(),
            smoke_lean: Vec3::ZERO,
        };
        edit(&mut frame);
        let fx = EffectsCpu::new(
            palette,
            EffectsUniform::new(&frame, clip_from_view.inverse(), world_from_view),
        );
        let grass = palette
            .swatches
            .iter()
            .find(|s| s.name == "Grass Mid")
            .unwrap()
            .rgb;
        let mut input = CompositeInput {
            width: W,
            height: H,
            surface: vec![[0, 0, 0]; (W * H) as usize],
            id: vec![0; (W * H) as usize],
            depth: vec![0.0; (W * H) as usize],
        };
        for y in 0..H {
            for x in 0..W {
                let i = (y * W + x) as usize;
                let ray = fx.pixel_ray(x, y, W, H, 0.0);
                if ray.dir.y >= -1e-4 {
                    continue;
                }
                let t = ray.origin.y / -ray.dir.y;
                // The far ground stands 10 km out when asked, else the plain.
                let t = if far_ground { t.max(10_000.0) } else { t };
                let hit = ray.origin + ray.dir * t;
                let view = world_from_view.inverse() * hit.extend(1.0);
                let clip = clip_from_view * view;
                input.surface[i] = grass;
                input.id[i] = 1;
                input.depth[i] = clip.z / clip.w;
            }
        }
        (fx, input)
    }

    /// Done when (Pixel Vista roadmap step 48): the effect hue check
    /// passes, and surfaces stay 100% in palette. Over a frame with sky,
    /// sun, a fire and a fog bank on grass: every pixel an effect touched
    /// keeps to the hues of what it was blended from (no stray hue), and
    /// every pixel no effect touched is its surface's exact palette colour.
    /// A stray hue put in by hand fails the check.
    #[test]
    fn the_effect_hue_check_passes_and_surfaces_stay_in_palette() {
        let palette = Palette::bundled();
        for far_ground in [false, true] {
            let (fx, input) = scene(&palette, 0.0, far_ground);
            let output = fx.composite(&input);
            let rows = fx_rows(&palette);
            let failing = hue_check(&palette, rows, &input, &output);
            assert!(
                failing.is_empty(),
                "{} pixels stray in hue, first at {:?}: {:?}",
                failing.len(),
                failing.first().map(|&i| (i as u32 % W, i as u32 / W)),
                failing.first().map(|&i| output[i])
            );
            let mut clear = 0;
            for (i, pixel) in output.iter().enumerate() {
                if pixel.covered {
                    continue;
                }
                assert_ne!(input.id[i], 0, "the sky is always an effect");
                assert_eq!(pixel.rgb, input.surface[i], "untouched surface");
                assert!(palette.swatches.iter().any(|s| s.rgb == pixel.rgb));
                clear += 1;
            }
            let count = |bit: u8| output.iter().filter(|p| p.sources & bit != 0).count();
            assert!(count(source::SKY) > 0, "the sky is drawn");
            assert!(count(source::SUN) > 0, "the sun is drawn");
            assert!(count(source::FIRE) > 0, "the fire is drawn");
            assert!(count(source::HAZE) > 0, "fog or haze is drawn");
            if !far_ground {
                assert!(clear > 0, "some ground is clear of every effect");
            }
        }

        // And the check does catch a stray hue: a saturated green where
        // the fire is.
        let (fx, input) = scene(&palette, 0.0, false);
        let mut output = fx.composite(&input);
        let fire = output
            .iter()
            .position(|p| p.covered && p.sources & source::FIRE != 0)
            .expect("a fire pixel");
        output[fire].rgb = [40, 200, 40];
        let failing = hue_check(&palette, fx_rows(&palette), &input, &output);
        assert_eq!(failing, vec![fire]);
    }

    fn fx_rows(palette: &Palette) -> EffectRows {
        EffectRows::new(palette, LightMode::Day)
    }

    /// Step 59: a golden-hour frame with the region's sun colour and the
    /// stars out keeps the hue check, with the sun disc in the region's
    /// colour and each star one dome cell of a gold step.
    #[test]
    fn a_golden_hour_with_stars_keeps_the_hue_check() {
        let palette = Palette::bundled();
        let rows = EffectRows::new(&palette, LightMode::Golden).with_sun(&palette, "Sunset Gold");
        let sun_pos = rows.sun_pos(&palette);
        let up = |az: f32, el: f32| {
            let (az, el) = (az.to_radians(), el.to_radians());
            Vec3::new(az.sin() * el.cos(), el.sin(), -az.cos() * el.cos())
        };
        let stars = vec![
            Star {
                dir: up(5.0, 12.0),
                major: true,
            },
            Star {
                dir: up(-8.0, 20.0),
                major: false,
            },
        ];
        let sun = up(10.0, 3.0);
        let (fx, input) = scene_with(&palette, 0.0, true, |frame| {
            frame.rows = rows;
            frame.sun_pos = sun_pos;
            frame.sun_dir = sun;
            frame.stars = stars.clone();
        });
        let output = fx.composite(&input);
        let failing = hue_check(&palette, rows, &input, &output);
        assert!(failing.is_empty(), "{} pixels stray in hue", failing.len());
        // The disc is the region's colour.
        let sunset_gold = palette
            .swatches
            .iter()
            .find(|s| s.name == "Sunset Gold")
            .unwrap()
            .rgb;
        let disc = fx.sky(sun).0;
        let want = Vec3::from_array(sunset_gold.map(srgb_to_linear));
        assert!((disc - want).length() < 1e-5, "{disc} vs {want}");
        // The stars: Star Gold for an Akstada, Ornament Gold for a minor.
        assert_eq!(
            fx.sky(stars[0].dir),
            (fx.ramp_colour(rows.gold, MAJOR_STAR_POS), source::STAR)
        );
        assert_eq!(
            fx.sky(stars[1].dir),
            (fx.ramp_colour(rows.gold, MINOR_STAR_POS), source::STAR)
        );
        // Two dome cells away the sky is plain sky.
        let cell = 60f32.to_radians() / W as f32;
        let beside = up(5.0 + 2.0 * cell.to_degrees(), 12.0);
        assert_eq!(fx.sky(beside).1 & source::STAR, 0);
        // An unknown sun colour keeps the default.
        let plain = EffectRows::new(&palette, LightMode::Golden);
        assert_eq!(plain.with_sun(&palette, "No Such Colour"), plain);
        assert_eq!(plain.sun_pos(&palette), 1.0);
    }

    /// Torches stand at the town sites nearest the start, never more than
    /// the fire slots left, and only within reach.
    #[test]
    fn torches_stand_at_the_nearest_town_sites() {
        let gen = super::super::ground::tests::slice_ground();
        let stamp = &gen.stamps.stamps[0];
        let (x, y) = *stamp.sites.values().next().unwrap();
        let start = WorldCell::new(stamp.origin.x + x as i32, stamp.origin.y + y as i32);
        let torches = town_torches(&gen, start);
        assert!(!torches.is_empty() && torches.len() <= MAX_TORCHES);
        assert_eq!(torches[0].cell, start);
        assert!(torches.iter().all(|t| t.lift > 0.0));
        let far = WorldCell::new(start.x + 10 * TORCH_REACH, start.y);
        assert!(town_torches(&gen, far).iter().all(|t| {
            let (dx, dy) = (t.cell.x - far.x, t.cell.y - far.y);
            dx * dx + dy * dy <= TORCH_REACH * TORCH_REACH
        }));
    }

    /// Step 61: a chimney 30 m ahead, its top 1 m up, smoking.
    fn chimney_scene(palette: &Palette, lean: Vec3) -> (EffectsCpu, CompositeInput) {
        scene_with(palette, 0.0, false, |frame| {
            frame.fires.clear();
            frame.fog = None;
            frame.smokes = vec![Vec3::new(-1.5, 1.0, -30.0)];
            frame.smoke_lean = lean;
        })
    }

    /// The canvas pixel `p` lands on.
    fn pixel_of(fx: &EffectsCpu, p: Vec3) -> (u32, u32) {
        let u = &fx.uniform;
        let view = u.world_from_view.inverse() * p.extend(1.0);
        let clip = u.view_from_clip.inverse() * view;
        let ndc = clip.truncate() / clip.w;
        (
            ((ndc.x * 0.5 + 0.5) * W as f32) as u32,
            ((0.5 - ndc.y * 0.5) * H as f32) as u32,
        )
    }

    /// Chimney smoke (step 61) keeps the hue check: it is the haze ramp
    /// tinted toward the sun colour, never blooms, and covers some sky
    /// above the chimney.
    #[test]
    fn chimney_smoke_keeps_the_hue_check_and_never_blooms() {
        let palette = Palette::bundled();
        let (fx, input) = chimney_scene(&palette, Vec3::ZERO);
        let output = fx.composite(&input);
        let failing = hue_check(&palette, fx_rows(&palette), &input, &output);
        assert!(failing.is_empty(), "{} pixels stray in hue", failing.len());
        let smoky: Vec<usize> = (0..output.len())
            .filter(|&i| output[i].sources & source::SMOKE != 0)
            .collect();
        assert!(smoky.len() > 10, "the smoke is drawn: {}", smoky.len());
        assert!(output.iter().all(|p| p.sources & source::FIRE == 0));
        for y in 0..H {
            for x in 0..W {
                let ray = fx.pixel_ray(x, y, W, H, input.depth[(y * W + x) as usize]);
                let (smoke, _) = fx.effects_pixel(&ray);
                assert!(smoke.truncate().max_element() <= 1.0, "no HDR, so no bloom");
            }
        }
    }

    /// The smoke rises from the chimney's top and, in a wind, drifts the
    /// way the wind blows; in a calm it stands straight.
    #[test]
    fn smoke_rises_and_leans_downwind() {
        let palette = Palette::bundled();
        let top = Vec3::new(-1.5, 1.0, -30.0);
        let coverage = |fx: &EffectsCpu, input: &CompositeInput| -> (f32, usize) {
            let (mut sum_x, mut n) = (0.0, 0);
            for y in 0..H {
                for x in 0..W {
                    let i = (y * W + x) as usize;
                    let ray = fx.pixel_ray(x, y, W, H, input.depth[i]);
                    if fx.effects_pixel(&ray).0.w > 0.0 {
                        sum_x += x as f32;
                        n += 1;
                    }
                }
            }
            (sum_x / n.max(1) as f32, n)
        };
        let (calm_fx, calm_input) = chimney_scene(&palette, Vec3::ZERO);
        let (calm_x, calm_n) = coverage(&calm_fx, &calm_input);
        assert!(calm_n > 0);
        let (base_x, base_y) = pixel_of(&calm_fx, top);
        assert!(
            (calm_x - base_x as f32).abs() < 3.0,
            "{calm_x} over {base_x}"
        );
        // Nothing below the chimney's top.
        for y in (base_y + 2)..H {
            for x in 0..W {
                let i = (y * W + x) as usize;
                let ray = calm_fx.pixel_ray(x, y, W, H, calm_input.depth[i]);
                assert_eq!(calm_fx.effects_pixel(&ray).0.w, 0.0, "at ({x}, {y})");
            }
        }
        // A wind from the west blows it east, to the right.
        let east = smoke_lean(Some(varif_core::Weather {
            sky: varif_core::SkyState::Clear,
            wind_from_deg: 270,
            wind_force: 5,
            visibility: varif_core::Visibility::Clear,
        }));
        assert!(east.x > 0.5 && east.z.abs() < 1e-5, "{east}");
        let (windy_fx, windy_input) = chimney_scene(&palette, east);
        let (windy_x, _) = coverage(&windy_fx, &windy_input);
        assert!(windy_x > calm_x + 5.0, "{windy_x} east of {calm_x}");
    }

    /// The puffs move up a cell each 12 fps step, and stand still between.
    #[test]
    fn the_smoke_moves_in_steps() {
        let palette = Palette::bundled();
        let draw = |step: u32| {
            let (fx, input) = scene_with(&palette, 0.0, false, |frame| {
                frame.fires.clear();
                frame.fog = None;
                frame.smokes = vec![Vec3::new(-1.5, 1.0, -30.0)];
                frame.time_step = step;
            });
            let output = fx.composite(&input);
            output.iter().map(|p| p.rgb).collect::<Vec<_>>()
        };
        assert_eq!(draw(40), draw(40));
        assert_ne!(draw(40), draw(43));
    }

    /// The shader's star and smoke arrays are as long as the CPU's, and
    /// its smoke constants are the CPU's.
    #[test]
    fn the_shader_holds_every_star_and_smoke() {
        assert!(EFFECTS_SHADER_SOURCE.contains(&format!("array<vec4<f32>, {MAX_STARS}>")));
        assert!(EFFECTS_SHADER_SOURCE.contains(&format!("min(fx.star_count, {MAX_STARS}u)")));
        assert!(EFFECTS_SHADER_SOURCE.contains(&format!("smokes: array<vec4<f32>, {MAX_SMOKES}>")));
        assert!(EFFECTS_SHADER_SOURCE.contains(&format!("min(fx.smoke_count, {MAX_SMOKES}u)")));
        for (name, value) in [
            ("SMOKE_RADIUS", SMOKE_RADIUS),
            ("SMOKE_SPREAD", SMOKE_SPREAD),
            ("SMOKE_GRID", SMOKE_GRID),
            ("SMOKE_RISE_PER_STEP", SMOKE_RISE_PER_STEP),
            ("SMOKE_DENSITY", SMOKE_DENSITY),
            ("SMOKE_COLOUR_POS", SMOKE_COLOUR_POS),
        ] {
            let line = format!("const {name}: f32 = ");
            let at = EFFECTS_SHADER_SOURCE.find(&line).expect(name) + line.len();
            let text = &EFFECTS_SHADER_SOURCE[at..];
            let shader: f32 = text[..text.find(';').unwrap()].parse().unwrap();
            assert_eq!(shader, value, "{name}");
        }
    }

    #[test]
    fn effect_colours_are_blends_of_adjacent_ramp_steps() {
        let palette = Palette::bundled();
        let (fx, _) = scene(&palette, 0.0, false);
        let rows = fx_rows(&palette);
        for row in [rows.sky, rows.haze, rows.gold, rows.torch] {
            let steps = &fx.ramps[row as usize];
            for k in 0..=40 {
                let pos = k as f32 / 40.0;
                let c = fx.ramp_colour(row, pos);
                let x = pos * (steps.len() - 1) as f32;
                let i = (x.floor() as usize).min(steps.len() - 1);
                let j = (i + 1).min(steps.len() - 1);
                // On the segment from step i to step j.
                let along = (c - steps[i]).length() + (steps[j] - c).length();
                assert!((along - (steps[j] - steps[i]).length()).abs() < 1e-4);
            }
            // The ends are exact palette colours.
            for (pos, step) in [(0.0, 0), (1.0, steps.len() - 1)] {
                assert_eq!(fx.ramp_colour(row, pos), steps[step]);
            }
        }
    }

    #[test]
    fn the_sky_is_banded_and_dithered_on_the_dome_not_the_screen() {
        let palette = Palette::bundled();
        let (ahead, _) = scene(&palette, 0.0, false);
        let (turned, _) = scene(&palette, 37.0, false);
        // A dome direction has one colour whichever way the camera turns.
        for (az, el) in [(10.0f32, 3.0f32), (-50.0, 20.0), (120.0, 45.0), (0.0, 80.0)] {
            let (az, el) = (az.to_radians(), el.to_radians());
            let dir = Vec3::new(az.sin() * el.cos(), el.sin(), -az.cos() * el.cos());
            assert_eq!(ahead.sky(dir), turned.sky(dir));
        }
        // Going up the dome, the sky takes only its band colours: 4 a
        // ramp step, the dither choosing between neighbouring bands.
        let mut colours = Vec::new();
        for k in 0..400 {
            let el = (k as f32 / 400.0) * 70f32.to_radians();
            let dir = Vec3::new(-0.7 * el.cos(), el.sin(), -0.7 * el.cos()).normalize();
            colours.push(ahead.sky(dir).0);
        }
        let mut distinct: Vec<[u32; 3]> = colours
            .iter()
            .map(|c| c.to_array().map(f32::to_bits))
            .collect();
        distinct.sort_unstable();
        distinct.dedup();
        let steps = ahead.ramps[fx_rows(&palette).sky as usize].len();
        let levels = SKY_BANDS as usize * (steps - 1) + 1;
        assert!(distinct.len() <= levels, "{} colours", distinct.len());
        assert!(distinct.len() > steps, "banded finer than the ramp");
    }

    #[test]
    fn haze_comes_in_bands_and_only_far_off() {
        let palette = Palette::bundled();
        let (fx, _) = scene(&palette, 0.0, false);
        let grass = Vec3::splat(0.1);
        let dir = Vec3::new(1.0, 0.0, 0.0);
        assert_eq!(fx.haze(grass, 7_999.0, dir), (grass, 0));
        let amounts: Vec<Vec3> = [8_000.0, 20_000.0, 30_000.0, 100_000.0, 300_000.0]
            .iter()
            .map(|&d| fx.haze(grass, d, dir).0)
            .collect();
        assert_eq!(amounts[0], amounts[1], "one band from 8 to 25 km");
        assert_ne!(amounts[1], amounts[2]);
        assert_ne!(amounts[3], amounts[4]);
    }

    #[test]
    fn only_the_fire_blooms_and_the_fog_is_depth_tested() {
        let palette = Palette::bundled();
        let (fx, input) = scene(&palette, 0.0, false);
        let mut hdr = 0;
        for y in 0..H {
            for x in 0..W {
                let i = (y * W + x) as usize;
                let ray = fx.pixel_ray(x, y, W, H, input.depth[i]);
                let (texel, sources) = fx.effects_pixel(&ray);
                if texel.truncate().max_element() > 1.0 {
                    assert_ne!(sources & source::FIRE, 0, "only fire is HDR");
                    hdr += 1;
                }
                // Ground nearer than the fog bank's front hides it.
                if input.id[i] != 0 && ray.surface < 25.0 && sources & source::FIRE == 0 {
                    assert_eq!(texel, Vec4::ZERO, "({x}, {y})");
                }
            }
        }
        assert!(hdr > 0, "the fire's core is bright enough to bloom");
        // Without the fire, nothing blooms.
        let mut frame_fx = fx.uniform;
        frame_fx.fire_count = 0;
        let quiet = EffectsCpu::new(&palette, frame_fx);
        let output = quiet.composite(&input);
        assert!(output.iter().all(|p| p.sources & source::FIRE == 0));
    }

    #[test]
    fn hue_arcs_wrap_round() {
        use std::f64::consts::PI;
        let (start, width) = hue_arc(&[3.0, -3.0]).unwrap();
        assert!((width - (2.0 * PI - 6.0)).abs() < 1e-9);
        assert!((start - 3.0).abs() < 1e-9);
        let (start, width) = hue_arc(&[0.1, 0.5, 0.3]).unwrap();
        assert!((start - 0.1).abs() < 1e-9 && (width - 0.4).abs() < 1e-9);
        assert_eq!(hue_arc(&[]), None);
    }
}
