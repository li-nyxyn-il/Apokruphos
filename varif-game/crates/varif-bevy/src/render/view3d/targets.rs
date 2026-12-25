//! The 3D view's render targets (Pixel Vista spec §1.2).
//!
//! - SURFACE is the pixel canvas itself
//!   ([`PixelCanvas`](crate::render::camera::PixelCanvas), `Rgba8UnormSrgb`):
//!   terrain, props, buildings and characters, lit in HDR and brought down
//!   to it by the tone curve.
//! - ID ([`ID_FORMAT`]): an object and material id per pixel, 0 for sky or
//!   no surface. The outlines read it (step 46).
//! - EFFECTS ([`EFFECTS_FORMAT`]): sky, glow, fire, fog and particles,
//!   premultiplied and HDR, composited over the surface (step 48).
//! - STARS ([`STARS_FORMAT`]): the night's stars, a whole pixel or a few
//!   each, laid over the sky as it is composited ([`super::star_pass`]).
//!
//! All four are the canvas image's size, guard band included, so a pixel
//! is at the same place in each. Step 43 only makes ID and EFFECTS; nothing
//! draws into them until steps 46 and 48.

use bevy::asset::{Assets, Handle};
use bevy::image::{Image, ImageSampler};
use bevy::prelude::{Commands, Res, ResMut, Resource};
use bevy::render::extract_resource::ExtractResource;
use bevy::render::render_resource::TextureFormat;

use crate::render::camera::{CanvasGuard, CanvasSize};

/// The ID target's format: one unsigned 16-bit id per pixel.
pub const ID_FORMAT: TextureFormat = TextureFormat::R16Uint;

/// The EFFECTS target's format: HDR colour with headroom for glow and
/// bloom, clamped when it is composited (spec §1.2).
pub const EFFECTS_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

/// The STARS target's format: a colour, and 1 where there is a star.
pub const STARS_FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

/// The ID, EFFECTS and STARS targets beside the canvas.
#[derive(Resource, ExtractResource, Clone, Debug)]
#[extract_app(bevy::render::RenderApp)]
pub struct PixelVistaTargets {
    pub id: Handle<Image>,
    pub effects: Handle<Image>,
    pub stars: Handle<Image>,
}

/// Makes the ID, EFFECTS and STARS targets at the canvas image's size. The 3D
/// canvas keeps one size, so they are made once.
pub(crate) fn spawn_targets(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    size: Res<CanvasSize>,
    guard: Res<CanvasGuard>,
) {
    let size = guard.image_size(size.0);
    let mut target = |format| {
        let mut image = Image::new_target_texture(size.x, size.y, format, None);
        image.sampler = ImageSampler::nearest();
        images.add(image)
    };
    let targets = PixelVistaTargets {
        id: target(ID_FORMAT),
        effects: target(EFFECTS_FORMAT),
        stars: target(STARS_FORMAT),
    };
    commands.insert_resource(targets);
}
