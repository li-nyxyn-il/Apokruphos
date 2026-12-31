//! System parameters the 3D view's systems share, so each system names a few
//! bundles rather than a dozen resources (code review of 18 Dec).

use bevy::ecs::system::SystemParam;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::PipelineCache;
use bevy::render::renderer::RenderQueue;
use bevy::render::texture::GpuImage;

use super::ground::{Ground, GroundOrigin, TerrainMaterial, TerrainStream, ViewFocus};
use super::skirmish::FreeCamera;
use super::strategy::StrategyView;
use super::surface::SurfacePaletteGpu;
use super::tactical::TacticalView;
use super::targets::PixelVistaTargets;
use crate::render::camera::{CanvasFit, CanvasGuard, CanvasSize};

/// The 3D ground as built so far: its settings and material, the floating
/// origin, the streamed chunks, and where the party stands on it. Each is
/// `None` until the ground is built.
#[derive(SystemParam)]
pub(crate) struct GroundView<'w> {
    pub ground: Option<Res<'w, Ground>>,
    pub material: Option<Res<'w, TerrainMaterial>>,
    pub origin: Option<Res<'w, GroundOrigin>>,
    pub stream: Option<Res<'w, TerrainStream>>,
    pub focus: Option<Res<'w, ViewFocus>>,
}

/// The views that can take the screen from the walking camera: the
/// strategy map, the fight camera, and the one that comes loose in a paused
/// fight.
#[derive(SystemParam)]
pub(crate) struct ViewHolders<'w> {
    pub strategy: Option<Res<'w, StrategyView>>,
    pub tactical: Option<Res<'w, TacticalView>>,
    pub free: Option<Res<'w, FreeCamera>>,
}

/// The keyboard and mouse as this frame left them.
#[derive(SystemParam)]
pub(crate) struct MouseAndKeys<'w> {
    pub keys: Option<Res<'w, ButtonInput<KeyCode>>>,
    pub buttons: Option<Res<'w, ButtonInput<MouseButton>>>,
    pub motion: Option<Res<'w, AccumulatedMouseMotion>>,
    pub scroll: Option<Res<'w, AccumulatedMouseScroll>>,
}

/// How the pixel canvas sits in the window: its scale, size and guard band.
#[derive(SystemParam)]
pub(crate) struct CanvasLayout<'w> {
    pub fit: Res<'w, CanvasFit>,
    pub size: Res<'w, CanvasSize>,
    pub guard: Res<'w, CanvasGuard>,
}

/// What the render world's full-screen passes read every frame: the 3D
/// view's targets, the palette on the GPU, the uploaded images, the
/// pipelines and the queue to write uniforms with. The targets and the
/// palette are `None` until they are made.
#[derive(SystemParam)]
pub(crate) struct PassInputs<'w> {
    pub targets: Option<Res<'w, PixelVistaTargets>>,
    pub palette_gpu: Option<Res<'w, SurfacePaletteGpu>>,
    pub gpu_images: Res<'w, RenderAssets<GpuImage>>,
    pub pipeline_cache: Res<'w, PipelineCache>,
    pub render_queue: Res<'w, RenderQueue>,
}
