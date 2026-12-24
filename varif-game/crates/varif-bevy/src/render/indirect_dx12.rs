//! Bevy's renderer, set up without two things that go wrong on DirectX 12.
//! The backend is not known when a feature is asked for, so all of Windows
//! goes without them.
//!
//! **Counted draws** (`MULTI_DRAW_INDIRECT_COUNT`). Bevy 0.20 draws a
//! camera's meshes, and each shadow map's, with one indirect call for many of
//! them. Where the graphics card says it can read the number of draws from a
//! buffer, Bevy's shader packs the draws that are in view to the front and
//! leaves what was in the places after them. On DX12 Bevy then does not use
//! that number (https://github.com/gfx-rs/wgpu/issues/7974) and draws every
//! place, the old ones too, which can flash as the camera moves.
//!
//! This is a guard. It needs a mesh that Bevy finds in view on the processor
//! and out of view on the graphics card, and none was found in the capture's
//! paths.
//!
//! Without the feature the shader gives each draw a place of its own and
//! empties those out of view, which is right on every backend. Take this out
//! once Bevy's shader and its draws agree.
//!
//! **The card's own depth clamp** (`DEPTH_CLIP_CONTROL`). Bevy draws a
//! directional light's shadow maps with it. An Intel Iris Plus then gets the
//! ground, trees and rocks near the camera in shadow of themselves, but for
//! strips along their triangles' edges, and the pattern jumps as the view
//! turns. Without it Bevy clamps the depth in a fragment shader, which that
//! card draws right and as quickly. [`Trial::CardDepth`] draws the old way,
//! to see whether a newer Bevy or driver has put it right.

use bevy::prelude::*;
use bevy::render::settings::{Backends, RenderCreation, WgpuFeatures, WgpuSettings};
use bevy::render::RenderPlugin;

use super::trial::Trial;

/// Bevy's renderer, set up so that DX12 draws only what is in view, and its
/// shadows right.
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
    without.set(
        WgpuFeatures::DEPTH_CLIP_CONTROL,
        on_windows && trial != Trial::CardDepth,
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

    /// Windows goes without both, and other systems without neither.
    #[test]
    fn windows_goes_without_what_dx12_gets_wrong() {
        let counted = WgpuFeatures::MULTI_DRAW_INDIRECT_COUNT;
        let clamp = WgpuFeatures::DEPTH_CLIP_CONTROL;
        let without = |on_windows, trial| settings(on_windows, trial).disabled_features;
        assert_eq!(without(true, Trial::AsPlayed), Some(counted | clamp));
        assert_eq!(without(false, Trial::AsPlayed), None);
        assert_eq!(without(true, Trial::CardDepth), Some(counted));
    }

    #[test]
    fn only_the_vulkan_trial_asks_for_vulkan() {
        for trial in Trial::ALL {
            let is_vulkan = settings(true, trial).backends == Some(Backends::VULKAN);
            assert_eq!(is_vulkan, trial == Trial::Vulkan, "{trial:?}");
            assert_eq!(Trial::from_name(trial.name()), Some(trial));
        }
    }
}
