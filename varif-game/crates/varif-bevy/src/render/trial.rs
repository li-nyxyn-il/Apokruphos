//! Ways of drawing the same frames, to find which of them a graphics card
//! gets wrong: `--trials <folder>` captures a few short paths once for each.
//!
//! They were made to find why Casimir's Intel Iris Plus drew broken shadows
//! on DirectX 12: with the depth clamped in a shader it drew them right, which
//! is now how Windows draws ([`super::indirect_dx12`]). Vulkan crashed there,
//! and a wide bias was only a little better.

use crate::settings::{Graphics, Shadows};

/// One way of drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trial {
    /// As the game does.
    #[default]
    AsPlayed,
    /// The shadow maps' depth is clamped by the card, not by a shader.
    CardDepth,
    /// Drawn by Vulkan.
    Vulkan,
    /// Shadows start [`WIDE_BIAS`] metres off what casts them.
    WideBias,
    /// With the least the settings page can choose.
    Least,
}

/// The depth bias of [`Trial::WideBias`], in metres. PLACEHOLDER.
pub const WIDE_BIAS: f32 = 0.5;

impl Trial {
    pub const ALL: [Trial; 5] = [
        Trial::AsPlayed,
        Trial::CardDepth,
        Trial::Vulkan,
        Trial::WideBias,
        Trial::Least,
    ];

    /// What the command line and its folder call it.
    pub fn name(self) -> &'static str {
        match self {
            Trial::AsPlayed => "as-played",
            Trial::CardDepth => "card-depth",
            Trial::Vulkan => "vulkan",
            Trial::WideBias => "wide-bias",
            Trial::Least => "least",
        }
    }

    pub fn from_name(name: &str) -> Option<Trial> {
        Trial::ALL.into_iter().find(|trial| trial.name() == name)
    }

    /// The graphics settings it is drawn with, if not the folder's.
    pub fn graphics(self) -> Option<Graphics> {
        (self == Trial::Least).then_some(Graphics {
            far_levels: 1,
            near_radius: 1,
            far_trees: 0,
            grass: 0,
            shadows: Shadows::Near,
        })
    }
}
