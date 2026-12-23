//! Ways of drawing the same frames, to find which of them a graphics card
//! gets wrong: `--trials <folder>` captures a few short paths once for each.
//!
//! Casimir's Intel Iris Plus on DirectX 12 draws the ground and the trees
//! near the camera in shadow of themselves, lit only along the edges of
//! their triangles. No other card tried does. The trials tell whether that
//! comes of how the shadow maps' depth is clamped, of DirectX, or of too
//! small a bias, and what the shadows and the distance cost.

use super::path::{Path, PATHS};
use crate::settings::{Graphics, Shadows};

/// One way of drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trial {
    /// As the game does.
    #[default]
    AsPlayed,
    /// The shadow maps' depth is clamped by a shader, not by the card.
    ShaderDepth,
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
        Trial::ShaderDepth,
        Trial::Vulkan,
        Trial::WideBias,
        Trial::Least,
    ];

    /// What the command line and its folder call it.
    pub fn name(self) -> &'static str {
        match self {
            Trial::AsPlayed => "as-played",
            Trial::ShaderDepth => "shader-depth",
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
            shadows: Shadows::Near,
        })
    }
}

/// The paths a trial plays: both still views for a second, and two seconds of
/// the orbit where it flickered most. PLACEHOLDER.
pub fn trial_paths() -> Vec<Path> {
    PATHS
        .into_iter()
        .filter_map(|path| match path.id {
            "S0-third" | "S0-first" => Some(Path {
                seconds: 1.0,
                ..path
            }),
            "R1" => Some(Path {
                seconds: 2.0,
                look: 75.0,
                ..path
            }),
            _ => None,
        })
        .collect()
}
