//! Bevy 0.20 draws a camera's meshes, and each shadow map's, with one
//! indirect call for many of them. Where the graphics card says it can read
//! the number of draws from a buffer (`MULTI_DRAW_INDIRECT_COUNT`), Bevy's
//! shader packs the draws that are in view to the front and leaves what was
//! in the places after them. On DX12 Bevy then does not use that number
//! (https://github.com/gfx-rs/wgpu/issues/7974) and draws every place, the
//! old ones too, which can flash as the camera moves.
//!
//! This is a guard. It needs a mesh that Bevy finds in view on the processor
//! and out of view on the graphics card, and none was found in the capture's
//! paths.
//!
//! Without the feature the shader gives each draw a place of its own and
//! empties those out of view, which is right on every backend. The backend is
//! not known when the feature is asked for, so all of Windows goes without.
//! Take this out once Bevy's shader and its draws agree.

use bevy::prelude::*;
use bevy::render::settings::{Backends, RenderCreation, WgpuFeatures, WgpuSettings};
use bevy::render::RenderPlugin;

use super::view3d::capture::trial::Trial;

/// Bevy's renderer, set up so that DX12 draws only what is in view.
///
/// `trial` is how a capture is to be drawn ([`Trial`]).
pub fn render_plugin(trial: Trial) -> RenderPlugin {
    RenderPlugin {
        render_creation: RenderCreation::Automatic(Box::new(settings(cfg!(windows), trial))),
        ..default()
    }
}

fn settings(on_windows: bool, trial: Trial) -> WgpuSettings {
    let mut without = WgpuFeatures::empty();
    without.set(WgpuFeatures::MULTI_DRAW_INDIRECT_COUNT, on_windows);
    // Bevy clamps the depth in a shader when the card cannot.
    without.set(
        WgpuFeatures::DEPTH_CLIP_CONTROL,
        trial == Trial::ShaderDepth,
    );
    let mut settings = WgpuSettings {
        disabled_features: (!without.is_empty()).then_some(without),
        ..default()
    };
    if trial == Trial::Vulkan {
        settings.backends = Some(Backends::VULKAN);
    }
    settings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_goes_without_counted_draws() {
        let counted = WgpuFeatures::MULTI_DRAW_INDIRECT_COUNT;
        assert_eq!(
            settings(true, Trial::AsPlayed).disabled_features,
            Some(counted)
        );
        assert_eq!(settings(false, Trial::AsPlayed).disabled_features, None);
    }

    /// Each trial changes only what it is there to try.
    #[test]
    fn the_trials_change_how_the_card_is_asked() {
        let clip = WgpuFeatures::DEPTH_CLIP_CONTROL;
        for trial in Trial::ALL {
            let settings = settings(false, trial);
            let wanted = (trial == Trial::ShaderDepth).then_some(clip);
            assert_eq!(settings.disabled_features, wanted, "{trial:?}");
            let is_vulkan = settings.backends == Some(Backends::VULKAN);
            assert_eq!(is_vulkan, trial == Trial::Vulkan, "{trial:?}");
            assert_eq!(Trial::from_name(trial.name()), Some(trial));
        }
    }
}
